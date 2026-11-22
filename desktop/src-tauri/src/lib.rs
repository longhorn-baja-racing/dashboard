//! Tauri shell: holds the current session and exposes it to the UI. All
//! decoding lives in lbr-core; this file only moves data across.

mod central;
mod live;

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock};

use lbr_core::query;
use lbr_core::session::{ChannelMeta, Integrity, SessionMeta};
use lbr_core::stream::LinkStats;
use lbr_core::Session;
use serde::Serialize;
use tauri::ipc::Response;
use tauri::{AppHandle, Emitter, Manager, State};

#[derive(Default)]
struct AppState {
    session: Arc<RwLock<Option<Session>>>,
    live: Mutex<Option<live::Live>>,
    cancel: Arc<AtomicBool>,
    /// The file the current session was read from, for CSV export.
    log_path: Mutex<Option<PathBuf>>,
}

#[derive(Serialize)]
struct ChannelSummary {
    #[serde(flatten)]
    meta: ChannelMeta,
    count: usize,
}

#[derive(Serialize)]
struct SessionSummary {
    source: String,
    live: bool,
    channels: Vec<ChannelSummary>,
    time_range: Option<(i64, i64)>,
    meta: Option<SessionMeta>,
    integrity: Integrity,
    link: Option<LinkStats>,
    revision: u64,
    catalog_hash: u32,
    protocol_version: u32,
    sample_count: usize,
}

fn summarize(s: &Session, live: bool) -> SessionSummary {
    SessionSummary {
        source: s.source.clone(),
        live,
        channels: s.channels.iter().map(|c| ChannelSummary { meta: c.meta.clone(), count: c.len() }).collect(),
        time_range: s.time_range(),
        meta: s.meta.clone(),
        integrity: s.integrity.clone(),
        link: s.link.clone(),
        revision: s.revision,
        catalog_hash: s.catalog.catalog_hash,
        protocol_version: s.catalog.protocol_version,
        sample_count: s.sample_count(),
    }
}

fn stop_live(state: &AppState) {
    // Take it out first so the lock is not held while the thread joins.
    let live = state.live.lock().unwrap().take();
    if let Some(l) = live {
        l.stop();
    }
}

fn install(state: &AppState, session: Session, path: Option<PathBuf>) -> SessionSummary {
    // A live link connected while this session loaded would otherwise keep
    // appending to it.
    stop_live(state);
    let summary = summarize(&session, false);
    *state.session.write().unwrap() = Some(session);
    *state.log_path.lock().unwrap() = path;
    summary
}

#[derive(Clone, Serialize)]
struct Progress {
    fraction: f64,
    label: String,
}

#[tauri::command]
async fn open_log(app: AppHandle, state: State<'_, AppState>, path: String) -> Result<SessionSummary, String> {
    stop_live(&state);
    state.cancel.store(false, Ordering::Relaxed);
    let cancel = state.cancel.clone();
    let p = PathBuf::from(&path);
    let label = p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    let p2 = p.clone();
    let session = tauri::async_runtime::spawn_blocking(move || {
        lbr_core::load_log_file(
            &p2,
            |f| {
                let _ = app.emit("load-progress", Progress { fraction: f, label: label.clone() });
            },
            &cancel,
        )
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| e.to_string())?;
    Ok(install(&state, session, Some(p)))
}

#[tauri::command]
fn cancel_load(state: State<'_, AppState>) {
    state.cancel.store(true, Ordering::Relaxed);
}

#[tauri::command]
async fn open_demo(state: State<'_, AppState>, seconds: Option<f64>) -> Result<SessionSummary, String> {
    stop_live(&state);
    let secs = seconds.unwrap_or(600.0).clamp(10.0, 7200.0);
    let session = tauri::async_runtime::spawn_blocking(move || {
        let data = lbr_core::synth::synth_log(lbr_core::Catalog::latest(), secs, 7);
        let mut s = lbr_core::load_log(&data, None, |_| {}, &AtomicBool::new(false))?;
        s.source = format!("Demo session ({:.0} min, fictional data)", secs / 60.0);
        Ok::<_, lbr_core::Error>(s)
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| e.to_string())?;
    Ok(install(&state, session, None))
}

#[tauri::command]
fn session_summary(state: State<'_, AppState>) -> Option<SessionSummary> {
    let live = state.live.lock().unwrap().is_some();
    state.session.read().unwrap().as_ref().map(|s| summarize(s, live))
}

/// Plot data for several channels at once, as one binary buffer
/// (`query::encode_windows`).
#[tauri::command]
fn channel_windows(state: State<'_, AppState>, ids: Vec<String>, t0: f64, t1: f64, max_points: u32) -> Response {
    let guard = state.session.read().unwrap();
    let windows: Vec<query::Window> = match guard.as_ref() {
        Some(s) => ids
            .iter()
            .map(|id| match s.channel_index(id) {
                Some(i) => query::window(&s.channels[i], t0 as i64, t1 as i64, max_points as usize),
                None => query::Window::default(),
            })
            .collect(),
        None => ids.iter().map(|_| query::Window::default()).collect(),
    };
    Response::new(query::encode_windows(&windows))
}

/// Evenly strided samples (no min/max), for paths such as a GPS trace.
#[tauri::command]
fn channel_samples(state: State<'_, AppState>, ids: Vec<String>, t0: f64, t1: f64, max_points: u32) -> Response {
    let guard = state.session.read().unwrap();
    let windows: Vec<query::Window> = ids
        .iter()
        .map(|id| match guard.as_ref().and_then(|s| s.channel_index(id).map(|i| (s, i))) {
            Some((s, i)) => query::strided(&s.channels[i], t0 as i64, t1 as i64, max_points as usize),
            None => query::Window::default(),
        })
        .collect();
    Response::new(query::encode_windows(&windows))
}

#[tauri::command]
fn readouts(state: State<'_, AppState>, ids: Vec<String>, t: f64) -> Vec<Option<query::Readout>> {
    let guard = state.session.read().unwrap();
    let Some(s) = guard.as_ref() else { return vec![None; ids.len()] };
    ids.iter().map(|id| s.channel_index(id).map(|i| query::readout(s, &s.channels[i], t as i64))).collect()
}

#[tauri::command]
fn stats(state: State<'_, AppState>, ids: Vec<String>, t0: f64, t1: f64) -> Vec<Option<query::Stats>> {
    let guard = state.session.read().unwrap();
    let Some(s) = guard.as_ref() else { return vec![None; ids.len()] };
    ids.iter().map(|id| s.channel_index(id).map(|i| query::stats(&s.channels[i], t0 as i64, t1 as i64))).collect()
}

/// Text and event rows over a window, newest last, for the log/event view.
#[derive(Serialize)]
struct EventRow {
    t_us: i64,
    channel: String,
    label: String,
    value: Option<f64>,
}

#[tauri::command]
fn events(state: State<'_, AppState>, ids: Vec<String>, t0: f64, t1: f64, limit: usize) -> Vec<EventRow> {
    let guard = state.session.read().unwrap();
    let Some(s) = guard.as_ref() else { return Vec::new() };
    let mut rows = Vec::new();
    for id in &ids {
        let Some(i) = s.channel_index(id) else { continue };
        let c = &s.channels[i];
        let a = c.lower_bound(t0 as i64);
        let b = c.t_us.partition_point(|&x| x <= t1 as i64);
        for k in a..b {
            let label = c
                .reasons
                .get(&(k as u32))
                .or_else(|| c.labels.get(k))
                .map(|&l| s.string(l).to_string())
                .unwrap_or_default();
            let v = c.values[k];
            rows.push(EventRow { t_us: c.t_us[k], channel: id.clone(), label, value: (!v.is_nan()).then_some(v) });
        }
    }
    rows.sort_by_key(|r| r.t_us);
    let skip = rows.len().saturating_sub(limit);
    rows.split_off(skip)
}

#[tauri::command]
fn list_serial_ports() -> Vec<live::PortInfo> {
    live::list_ports()
}

#[tauri::command]
async fn connect_live(
    state: State<'_, AppState>,
    spec: live::LiveSpec,
    record_path: Option<String>,
) -> Result<SessionSummary, String> {
    stop_live(&state);
    // Opening can take seconds (DNS, a TCP timeout); keep it off the UI thread.
    let session = state.session.clone();
    let l = tauri::async_runtime::spawn_blocking(move || live::start(spec, session, record_path.map(PathBuf::from)))
        .await
        .map_err(|e| e.to_string())??;
    *state.live.lock().unwrap() = Some(l);
    *state.log_path.lock().unwrap() = None;
    let guard = state.session.read().unwrap();
    Ok(summarize(guard.as_ref().expect("live session installed"), true))
}

#[tauri::command]
fn disconnect_live(state: State<'_, AppState>) -> Option<live::LiveStatus> {
    let l = state.live.lock().unwrap().take()?;
    let status = l.status.clone();
    l.stop();
    let st = status.lock().unwrap().clone();
    Some(st)
}

#[derive(Serialize)]
struct LivePoll {
    status: Option<live::LiveStatus>,
    revision: u64,
    channel_count: usize,
    time_range: Option<(i64, i64)>,
    sample_count: usize,
}

#[tauri::command]
fn live_poll(state: State<'_, AppState>) -> LivePoll {
    let status = state.live.lock().unwrap().as_ref().map(|l| l.status());
    let guard = state.session.read().unwrap();
    match guard.as_ref() {
        Some(s) => LivePoll {
            status,
            revision: s.revision,
            channel_count: s.channels.len(),
            time_range: s.time_range(),
            sample_count: s.sample_count(),
        },
        None => LivePoll { status, revision: 0, channel_count: 0, time_range: None, sample_count: 0 },
    }
}

/// Export the open log as lbr-csv, exactly as the firmware's decoder would.
#[tauri::command]
async fn export_csv(state: State<'_, AppState>, dest: String) -> Result<(), String> {
    let src = state.log_path.lock().unwrap().clone().ok_or("CSV export needs a session opened from a log file")?;
    tauri::async_runtime::spawn_blocking(move || {
        let data = std::fs::read(&src).map_err(|e| e.to_string())?;
        let (cat, _) = lbr_core::session::catalog_for_log(&data, Some(&src)).map_err(|e| e.to_string())?;
        let text = lbr_core::csv::export_csv(&cat, &data).map_err(|e| e.to_string())?;
        std::fs::write(&dest, text).map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn central_logs(host: String) -> Result<Vec<central::RemoteLog>, String> {
    tauri::async_runtime::spawn_blocking(move || central::list_logs(&host)).await.map_err(|e| e.to_string())?
}

#[tauri::command]
async fn central_download(app: AppHandle, host: String, name: String, dest: String) -> Result<u64, String> {
    tauri::async_runtime::spawn_blocking(move || {
        central::download_log(&host, &name, std::path::Path::new(&dest), |n| {
            let _ = app.emit("download-progress", n);
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

#[derive(Serialize)]
struct Defaults {
    usb_baud: u32,
    wifi_host: &'static str,
    wifi_stream_port: u16,
    cockpit_udp_port: u16,
}

#[tauri::command]
fn defaults() -> Defaults {
    Defaults {
        usb_baud: live::USB_BAUD,
        wifi_host: central::DEFAULT_HOST,
        wifi_stream_port: central::STREAM_PORT,
        cockpit_udp_port: 47801,
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(AppState::default())
        .invoke_handler(tauri::generate_handler![
            open_log,
            cancel_load,
            open_demo,
            session_summary,
            channel_windows,
            channel_samples,
            readouts,
            stats,
            events,
            list_serial_ports,
            connect_live,
            disconnect_live,
            live_poll,
            export_csv,
            central_logs,
            central_download,
            defaults,
        ])
        .build(tauri::generate_context!())
        .expect("error while building the app")
        .run(|app, event| {
            // Stop a live link on exit so a recording gets its END record and
            // its buffered tail is written.
            if let tauri::RunEvent::Exit = event {
                if let Some(state) = app.try_state::<AppState>() {
                    stop_live(&state);
                }
            }
        });
}
