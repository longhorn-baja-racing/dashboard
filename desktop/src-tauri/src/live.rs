//! Live sources: USB serial, WiFi/Ethernet TCP, UDP and a synthetic demo
//! stream. Each runs on its own thread, decodes packets with lbr-core and
//! appends them to the shared session. All sources are read-only: nothing is
//! ever sent to the car.

use std::fs::File;
use std::io::{BufWriter, Read, Write};
use std::net::{TcpStream, ToSocketAddrs, UdpSocket};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use lbr_core::records::{REC_END, REC_LOSS, REC_SESSION, REC_TEXT};
use lbr_core::stream::{LinkStats, Packet, StreamDecoder};
use lbr_core::synth::{self, Synth};
use lbr_core::{Catalog, Session};
use serde::{Deserialize, Serialize};

pub const USB_BAUD: u32 = 921_600;

#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum LiveSpec {
    Serial { port: String, baud: Option<u32> },
    Tcp { host: String, port: u16 },
    Udp { port: u16 },
    Demo,
}

impl LiveSpec {
    pub fn label(&self) -> String {
        match self {
            LiveSpec::Serial { port, .. } => format!("USB serial {port}"),
            LiveSpec::Tcp { host, port } => format!("TCP {host}:{port}"),
            LiveSpec::Udp { port } => format!("UDP port {port}"),
            LiveSpec::Demo => "Demo live stream (fictional data)".into(),
        }
    }
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct RecordingStatus {
    pub path: String,
    pub bytes: u64,
    pub records: u64,
    pub lost_packets: u64,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct LiveStatus {
    pub connected: bool,
    pub label: String,
    pub error: Option<String>,
    pub link: LinkStats,
    pub recording: Option<RecordingStatus>,
    /// Milliseconds since the last packet arrived.
    pub last_packet_ms: Option<u64>,
}

pub struct Live {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
    pub status: Arc<Mutex<LiveStatus>>,
    last_packet: Arc<Mutex<Option<Instant>>>,
}

impl Live {
    pub fn status(&self) -> LiveStatus {
        let mut s = self.status.lock().unwrap().clone();
        s.last_packet_ms = self.last_packet.lock().unwrap().map(|t| t.elapsed().as_millis() as u64);
        s
    }

    pub fn stop(mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// Writes what a live link delivered as an `.lbrlog` the app (and the
/// firmware's decoder) can replay. It is not the SD card log: lost packets
/// are marked with LOSS records, never filled in.
struct Recorder {
    out: BufWriter<File>,
    status: RecordingStatus,
    started: bool,
    catalog_hash: u32,
    protocol: u16,
    label: String,
    last_t: u64,
}

impl Recorder {
    fn create(path: &PathBuf, cat: &Catalog, label: &str) -> Result<Self, String> {
        // The save dialog already asked before replacing an existing file.
        let file = File::create(path)
            .map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(Self {
            out: BufWriter::new(file),
            status: RecordingStatus { path: path.display().to_string(), ..Default::default() },
            started: false,
            catalog_hash: cat.catalog_hash,
            protocol: cat.protocol_version as u16,
            label: label.to_string(),
            last_t: 0,
        })
    }

    fn write(&mut self, rtype: u8, payload: &[u8]) {
        let rec = synth::log_record(rtype, payload);
        if self.out.write_all(&rec).is_ok() {
            self.status.bytes += rec.len() as u64;
            self.status.records += 1;
        }
    }

    fn packet(&mut self, p: &Packet, lost_before: u64) {
        if !self.started {
            self.started = true;
            let config = format!(
                "host_capture=live_stream\nhost_source={}\nhost_note=received over a live link; not the SD card log\n",
                self.label
            );
            let mut s = Vec::new();
            s.extend_from_slice(&1u16.to_le_bytes());
            s.extend_from_slice(&self.protocol.to_le_bytes());
            s.extend_from_slice(&0u32.to_le_bytes());
            s.extend_from_slice(&self.catalog_hash.to_le_bytes());
            s.extend_from_slice(&lbr_core::crc32(config.as_bytes()).to_le_bytes());
            s.push(p.header.source);
            s.push(0);
            s.extend_from_slice(&0u16.to_le_bytes());
            s.extend_from_slice(&0u32.to_le_bytes());
            s.extend_from_slice(&p.header.t_us.to_le_bytes());
            s.extend_from_slice(config.as_bytes());
            self.write(REC_SESSION, &s);
        }
        if lost_before > 0 {
            self.status.lost_packets += lost_before;
            let mut l = (lost_before as u32).to_le_bytes().to_vec();
            l.extend_from_slice(&0u32.to_le_bytes());
            l.extend_from_slice(&p.header.t_us.to_le_bytes());
            self.write(REC_LOSS, &l);
            let text = format!("host: {lost_before} packet(s) lost on the live link");
            self.write(REC_TEXT, text.as_bytes());
        }
        for r in &p.records {
            self.write(r.rtype, &r.payload);
        }
        self.last_t = p.header.t_us;
    }

    fn finish(mut self) {
        let mut end = self.last_t.to_le_bytes().to_vec();
        end.extend_from_slice(&((self.status.records + 1) as u32).to_le_bytes());
        self.write(REC_END, &end);
        let _ = self.out.flush();
    }
}

enum Input {
    Bytes(Box<dyn Read + Send>),
    Datagrams(UdpSocket),
    Demo(Box<Synth>),
}

fn open(spec: &LiveSpec, cat: &Catalog) -> Result<Input, String> {
    match spec {
        LiveSpec::Serial { port, baud } => {
            let mut p = serialport::new(port, baud.unwrap_or(USB_BAUD))
                .timeout(Duration::from_millis(100))
                .open()
                .map_err(|e| format!("Could not open {port}: {e}"))?;
            // Keep the ESP32's auto-reset circuit from resetting the Central.
            let _ = p.write_data_terminal_ready(false);
            let _ = p.write_request_to_send(false);
            Ok(Input::Bytes(Box::new(p)))
        }
        LiveSpec::Tcp { host, port } => {
            let addr = (host.as_str(), *port)
                .to_socket_addrs()
                .map_err(|e| format!("{host}: {e}"))?
                .next()
                .ok_or_else(|| format!("{host}: no address"))?;
            let s = TcpStream::connect_timeout(&addr, Duration::from_secs(3))
                .map_err(|e| format!("Could not connect to {host}:{port}: {e}"))?;
            s.set_read_timeout(Some(Duration::from_millis(200))).ok();
            s.set_nodelay(true).ok();
            Ok(Input::Bytes(Box::new(s)))
        }
        LiveSpec::Udp { port } => {
            let s = UdpSocket::bind(("0.0.0.0", *port)).map_err(|e| format!("UDP port {port}: {e}"))?;
            s.set_read_timeout(Some(Duration::from_millis(200))).ok();
            Ok(Input::Datagrams(s))
        }
        LiveSpec::Demo => Ok(Input::Demo(Box::new(Synth::new(cat.clone(), 11)))),
    }
}

pub fn start(
    spec: LiveSpec,
    session: Arc<RwLock<Option<Session>>>,
    record: Option<PathBuf>,
) -> Result<Live, String> {
    let cat = Catalog::latest();
    let label = spec.label();
    let input = open(&spec, &cat)?;
    let recorder = match &record {
        Some(p) => Some(Recorder::create(p, &cat, &label)?),
        None => None,
    };
    {
        let mut s = Session::new(cat.clone(), label.clone());
        s.link = Some(LinkStats::default());
        *session.write().unwrap() = Some(s);
    }
    let stop = Arc::new(AtomicBool::new(false));
    let status = Arc::new(Mutex::new(LiveStatus {
        connected: true,
        label: label.clone(),
        recording: recorder.as_ref().map(|r| r.status.clone()),
        ..Default::default()
    }));
    let last_packet = Arc::new(Mutex::new(None));
    let thread = {
        let (stop, status, last_packet) = (stop.clone(), status.clone(), last_packet.clone());
        std::thread::Builder::new()
            .name("live-source".into())
            .spawn(move || run(input, cat, session, stop, status, last_packet, recorder))
            .map_err(|e| e.to_string())?
    };
    Ok(Live { stop, thread: Some(thread), status, last_packet })
}

fn run(
    mut input: Input,
    cat: Catalog,
    session: Arc<RwLock<Option<Session>>>,
    stop: Arc<AtomicBool>,
    status: Arc<Mutex<LiveStatus>>,
    last_packet: Arc<Mutex<Option<Instant>>>,
    mut recorder: Option<Recorder>,
) {
    let mut dec = StreamDecoder::new();
    let mut buf = vec![0u8; 64 * 1024];
    let mut error: Option<String> = None;
    let started = Instant::now();
    let mut demo_ms = 0u64;
    let mut demo_seq = 0u32;
    let mut pending: Vec<Packet> = Vec::new();
    let mut last_flush = Instant::now();
    while !stop.load(Ordering::Relaxed) {
        match &mut input {
            Input::Bytes(r) => match r.read(&mut buf) {
                Ok(0) => {
                    error = Some("the connection was closed".into());
                    break;
                }
                Ok(n) => pending.extend(dec.push_bytes(&cat, &buf[..n])),
                Err(e) if matches!(e.kind(), std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock | std::io::ErrorKind::Interrupted) => {}
                Err(e) => {
                    error = Some(format!("read failed: {e}"));
                    break;
                }
            },
            Input::Datagrams(s) => match s.recv(&mut buf) {
                Ok(n) => pending.extend(dec.push_datagram(&cat, &buf[..n])),
                Err(e) if matches!(e.kind(), std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock) => {}
                Err(e) => {
                    error = Some(format!("receive failed: {e}"));
                    break;
                }
            },
            Input::Demo(synth) => {
                std::thread::sleep(Duration::from_millis(20));
                let target = started.elapsed().as_millis() as u64;
                let mut recs = Vec::new();
                while demo_ms < target {
                    synth.step(&mut recs);
                    demo_ms += 1;
                }
                // Batch like the Central does (stream_batch_ms), through the
                // same COBS framing and decoder a real link uses.
                let mut bytes = Vec::new();
                for chunk in recs.chunks(40) {
                    let encoded: Vec<(u8, Vec<u8>)> =
                        chunk.iter().map(|r| r.encode()).filter(|(_, p)| p.len() <= 255).collect();
                    let pkt = synth::packet(1, cat.central, demo_seq, synth.now_us(), &encoded);
                    demo_seq = demo_seq.wrapping_add(1);
                    bytes.extend_from_slice(&synth::stream_frame(&pkt));
                }
                pending.extend(dec.push_bytes(&cat, &bytes));
            }
        }
        // Apply in batches so the UI sees a steady stream without lock churn;
        // counters update even when nothing decodes (wrong baud, boot text).
        if last_flush.elapsed() >= Duration::from_millis(30) {
            flush(&mut pending, &dec, &session, &status, &last_packet, &mut recorder);
            last_flush = Instant::now();
        }
    }
    dec.close_window();
    flush(&mut pending, &dec, &session, &status, &last_packet, &mut recorder);
    if let Some(r) = recorder.take() {
        let st = r.status.clone();
        r.finish();
        status.lock().unwrap().recording = Some(st);
    }
    let mut st = status.lock().unwrap();
    st.connected = false;
    st.error = error;
    st.link = dec.stats.clone();
}

fn flush(
    pending: &mut Vec<Packet>,
    dec: &StreamDecoder,
    session: &Arc<RwLock<Option<Session>>>,
    status: &Arc<Mutex<LiveStatus>>,
    last_packet: &Arc<Mutex<Option<Instant>>>,
    recorder: &mut Option<Recorder>,
) {
    if pending.is_empty() {
        if let Some(s) = session.write().unwrap().as_mut() {
            s.link = Some(dec.stats.clone());
        }
        status.lock().unwrap().link = dec.stats.clone();
        return;
    }
    let lost_total = dec.stats.lost_packets;
    if let Some(r) = recorder.as_mut() {
        let already = r.status.lost_packets;
        for (i, p) in pending.iter().enumerate() {
            // Attribute newly counted losses to the first packet of the batch.
            let lost = if i == 0 { lost_total.saturating_sub(already) } else { 0 };
            r.packet(p, lost);
        }
    }
    if let Some(s) = session.write().unwrap().as_mut() {
        for p in pending.iter() {
            s.push_packet(p);
        }
        s.link = Some(dec.stats.clone());
        s.finish();
    }
    pending.clear();
    *last_packet.lock().unwrap() = Some(Instant::now());
    let mut st = status.lock().unwrap();
    st.link = dec.stats.clone();
    if let Some(r) = recorder.as_ref() {
        st.recording = Some(r.status.clone());
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct PortInfo {
    pub name: String,
    pub label: String,
    pub usb: bool,
}

/// Serial ports, USB ones first, with a description.
pub fn list_ports() -> Vec<PortInfo> {
    let mut ports: Vec<PortInfo> = serialport::available_ports()
        .unwrap_or_default()
        .into_iter()
        .map(|p| match p.port_type {
            serialport::SerialPortType::UsbPort(u) => {
                let desc = u.product.or(u.manufacturer).unwrap_or_else(|| "USB serial".into());
                PortInfo { label: format!("{} - {desc}", p.port_name), name: p.port_name, usb: true }
            }
            _ => PortInfo { label: p.port_name.clone(), name: p.port_name, usb: false },
        })
        .collect();
    ports.sort_by_key(|p| (!p.usb, p.name.clone()));
    ports
}
