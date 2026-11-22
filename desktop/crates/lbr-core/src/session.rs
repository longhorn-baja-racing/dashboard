//! Columnar session store: one compact time/value column per channel, built
//! from decoded records (SD card logs and live streams alike).

use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use serde::Serialize;

use crate::catalog::Catalog;
use crate::log::LogReader;
use crate::records::*;
use crate::stream::{LinkStats, Packet};
use crate::Error;

/// How a channel's values are read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ChannelKind {
    /// A number (f32, i32, u32, counters, health fields).
    Numeric,
    /// 0 or 1.
    Boolean,
    /// An enumerated code (heartbeat state, status signals).
    Status,
    /// Events and faults: a label (`NODE_LOST`) and a numeric argument.
    Event,
    /// Free text (firmware log lines, commands, raw frames).
    Text,
}

#[derive(Debug, Clone, Serialize)]
pub struct ChannelMeta {
    /// Stable path, `/`-separated: `driver_input/BRAKE_PEDAL`.
    pub id: String,
    pub node: String,
    pub name: String,
    pub unit: String,
    pub kind: ChannelKind,
    pub description: String,
    /// Nominal rate from the frame table, if known.
    pub rate_hz: Option<f64>,
    /// `central` for the shared clock, `node` for a node's own clock
    /// (samples taken before the node synchronized). Never mix the two.
    pub clock: &'static str,
}

/// One channel's samples. Times are microseconds; an unavailable sample is
/// NaN in `values` with its reason in `reasons` (never a zero).
#[derive(Debug, Clone)]
pub struct Channel {
    pub meta: ChannelMeta,
    pub t_us: Vec<i64>,
    pub values: Vec<f64>,
    /// Label per sample (string id), for event and text channels.
    pub labels: Vec<u32>,
    /// Sample index -> reason string id, for unavailable samples.
    pub reasons: HashMap<u32, u32>,
    sorted: bool,
}

impl Channel {
    fn new(meta: ChannelMeta) -> Self {
        Self { meta, t_us: Vec::new(), values: Vec::new(), labels: Vec::new(), reasons: HashMap::new(), sorted: true }
    }

    pub fn len(&self) -> usize {
        self.t_us.len()
    }

    pub fn is_empty(&self) -> bool {
        self.t_us.is_empty()
    }

    fn push(&mut self, t: i64, v: f64) {
        if self.t_us.last().is_some_and(|&last| t < last) {
            self.sorted = false;
        }
        self.t_us.push(t);
        self.values.push(v);
    }

    /// Restore time order (stable) if records arrived slightly out of order.
    fn sort(&mut self) {
        if self.sorted {
            return;
        }
        let mut idx: Vec<u32> = (0..self.t_us.len() as u32).collect();
        idx.sort_by_key(|&i| self.t_us[i as usize]);
        let mut inverse = vec![0u32; idx.len()];
        for (new, &old) in idx.iter().enumerate() {
            inverse[old as usize] = new as u32;
        }
        self.t_us = idx.iter().map(|&i| self.t_us[i as usize]).collect();
        self.values = idx.iter().map(|&i| self.values[i as usize]).collect();
        if !self.labels.is_empty() {
            self.labels = idx.iter().map(|&i| self.labels[i as usize]).collect();
        }
        self.reasons = self.reasons.drain().map(|(k, v)| (inverse[k as usize], v)).collect();
        self.sorted = true;
    }

    /// First index with `t_us >= t`.
    pub fn lower_bound(&self, t: i64) -> usize {
        self.t_us.partition_point(|&x| x < t)
    }
}

/// What was skipped, rejected or lost while reading.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Integrity {
    pub records: u64,
    pub corrupt_regions: u64,
    pub skipped_bytes: u64,
    pub truncated_tail: u64,
    /// First skipped regions as (offset, length).
    pub regions: Vec<(usize, usize)>,
    pub malformed_records: u64,
    pub unknown_records: u64,
    pub dropped_records: u64,
    pub dropped_bytes: u64,
    pub end_record: bool,
    pub catalog_checked: bool,
    pub time_sync_frames: u64,
    pub update_data_frames: u64,
    pub tick_records: u64,
    pub notes: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct SessionMeta {
    pub format_version: u16,
    pub protocol_version: u16,
    pub fw_version: u32,
    pub catalog_hash: u32,
    pub config_crc: u32,
    pub logger: String,
    pub reset_reason: u8,
    pub boot_count: u32,
    pub start_time_us: u64,
    pub config: Vec<(String, String)>,
}

/// A telemetry session: channels plus what is known about where they came from.
pub struct Session {
    pub catalog: Catalog,
    dec: BusDecoder,
    pub channels: Vec<Channel>,
    index: HashMap<String, usize>,
    sample_channels: HashMap<(u16, u8, bool), usize>,
    strings: Vec<String>,
    string_ids: HashMap<String, u32>,
    t_us: u64,
    logger: String,
    pub meta: Option<SessionMeta>,
    pub integrity: Integrity,
    pub link: Option<LinkStats>,
    pub source: String,
    /// Bumped whenever data is added, so viewers know to refresh.
    pub revision: u64,
    deriver: crate::derive::Deriver,
}

const MAX_REGIONS: usize = 64;

/// Microseconds as stored: a (corrupt) time past i64 saturates, never wraps
/// negative.
fn time_i64(t: u64) -> i64 {
    t.min(i64::MAX as u64) as i64
}

impl Session {
    pub fn new(catalog: Catalog, source: impl Into<String>) -> Self {
        let logger = catalog.node_name(catalog.central);
        Self {
            catalog,
            dec: BusDecoder::new(),
            channels: Vec::new(),
            index: HashMap::new(),
            sample_channels: HashMap::new(),
            strings: Vec::new(),
            string_ids: HashMap::new(),
            t_us: 0,
            logger,
            meta: None,
            integrity: Integrity::default(),
            link: None,
            source: source.into(),
            revision: 0,
            deriver: Default::default(),
        }
    }

    pub fn string(&self, id: u32) -> &str {
        &self.strings[id as usize]
    }

    fn intern(&mut self, s: &str) -> u32 {
        if let Some(&id) = self.string_ids.get(s) {
            return id;
        }
        let id = self.strings.len() as u32;
        self.strings.push(s.to_string());
        self.string_ids.insert(s.to_string(), id);
        id
    }

    pub fn channel_index(&self, id: &str) -> Option<usize> {
        self.index.get(id).copied()
    }

    /// Add a channel with this metadata (its id must be new).
    pub fn add_channel(&mut self, meta: ChannelMeta) -> usize {
        let id = meta.id.clone();
        self.channels.push(Channel::new(meta));
        self.index.insert(id, self.channels.len() - 1);
        self.channels.len() - 1
    }

    /// Append a computed sample (NaN: unavailable) to a derived channel.
    pub fn push_derived(&mut self, ch: usize, t: i64, v: f64) {
        if v.is_nan() {
            self.push_unavailable(ch, t as u64, "NO_DATA");
        } else {
            self.channels[ch].push(t, v);
        }
    }

    fn channel(&mut self, id: String, make: impl FnOnce() -> ChannelMeta) -> usize {
        if let Some(&i) = self.index.get(&id) {
            return i;
        }
        let mut meta = make();
        meta.id = id.clone();
        self.channels.push(Channel::new(meta));
        self.index.insert(id, self.channels.len() - 1);
        self.channels.len() - 1
    }

    fn meta(node: &str, name: &str, unit: &str, kind: ChannelKind, description: &str) -> ChannelMeta {
        ChannelMeta {
            id: String::new(),
            node: node.into(),
            name: name.into(),
            unit: unit.into(),
            kind,
            description: description.into(),
            rate_hz: None,
            clock: "central",
        }
    }

    fn push_number(&mut self, ch: usize, t: u64, v: f64) {
        self.channels[ch].push(time_i64(t), v);
    }

    fn push_unavailable(&mut self, ch: usize, t: u64, reason: &str) {
        let r = self.intern(reason);
        let c = &mut self.channels[ch];
        let i = c.t_us.len() as u32;
        c.push(time_i64(t), f64::NAN);
        c.reasons.insert(i, r);
        if c.meta.kind == ChannelKind::Event || c.meta.kind == ChannelKind::Text {
            c.labels.push(r);
        }
    }

    fn push_label(&mut self, ch: usize, t: u64, label: &str, v: f64) {
        let l = self.intern(label);
        let c = &mut self.channels[ch];
        c.push(time_i64(t), v);
        c.labels.push(l);
    }

    fn sample(&mut self, s: &Sample) {
        let key = (s.signal, s.source, s.synced);
        let ch = match self.sample_channels.get(&key) {
            Some(&ch) => ch,
            None => {
                let ch = self.sample_channel(s);
                self.sample_channels.insert(key, ch);
                ch
            }
        };
        let kind = self.channels[ch].meta.kind;
        if !s.valid {
            let reason = self.catalog.reason_name(s.bits).to_string();
            self.push_unavailable(ch, s.t_us, &reason);
        } else if kind == ChannelKind::Event {
            let label = self.catalog.event_name(s.bits & 0xFFFF).to_string();
            self.push_label(ch, s.t_us, &label, (s.bits >> 16) as f64);
        } else {
            let v = match s.type_name(&self.catalog) {
                "f32" => f32::from_bits(s.bits) as f64,
                "i32" => s.bits as i32 as f64,
                _ => s.bits as f64,
            };
            self.push_number(ch, s.t_us, v);
        }
    }

    /// Create (or find) the channel of a sample stream; not on the hot path.
    fn sample_channel(&mut self, s: &Sample) -> usize {
        let cat = &self.catalog;
        let info = cat.signals.get(&s.signal).cloned();
        let node = cat.node_name(s.source);
        let name = match &info {
            Some(i) => i.name.clone(),
            None => format!("signal_0x{:04x}", s.signal),
        };
        let kind = if cat.is_event_signal(s.signal) {
            ChannelKind::Event
        } else {
            match s.type_name(cat) {
                "bool" => ChannelKind::Boolean,
                "status" => ChannelKind::Status,
                _ => ChannelKind::Numeric,
            }
        };
        let rate = cat
            .frames
            .values()
            .find(|f| f.fields.iter().any(|fd| fd.signal == s.signal))
            .map(|f| f.info.rate_hz as f64);
        let id = if s.synced { format!("{node}/{name}") } else { format!("{node}/{name}@node-clock") };
        self.channel(id, || {
            let mut m = Self::meta(
                &node,
                &name,
                info.as_ref().map(|i| i.unit.as_str()).unwrap_or(""),
                kind,
                info.as_ref().map(|i| i.desc.as_str()).unwrap_or(""),
            );
            m.rate_hz = rate;
            m.clock = if s.synced { "central" } else { "node" };
            m
        })
    }

    fn numeric(&mut self, node: &str, path: &str, name: &str, unit: &str, t: u64, v: f64) {
        let id = format!("{node}/{path}");
        let ch = self.channel(id, || Self::meta(node, name, unit, ChannelKind::Numeric, ""));
        self.push_number(ch, t, v);
    }

    fn text(&mut self, node: &str, path: &str, t: u64, label: &str) {
        let id = format!("{node}/{path}");
        let ch = self.channel(id, || Self::meta(node, path, "", ChannelKind::Text, ""));
        self.push_label(ch, t, label, 0.0);
    }

    fn health_fields(&mut self, node: &str, t: u64, fields: &HealthFields) {
        for (k, v) in fields {
            self.numeric(node, &format!("health/{k}"), k, "", t, *v as f64);
        }
    }

    fn can_frame(&mut self, f: &CanFrame) {
        self.t_us = f.t_us;
        let t = f.t_us;
        let node = self.catalog.node_name(f.sender);
        match &f.content {
            CanContent::Samples(samples) => {
                for s in samples {
                    self.sample(s);
                }
            }
            CanContent::Heartbeat { state, err_flags } => {
                let id = format!("{node}/heartbeat/state");
                let ch = self.channel(id, || Self::meta(&node, "state", "", ChannelKind::Status, "Heartbeat state"));
                self.push_number(ch, t, *state as f64);
                let names: Vec<&str> = self
                    .catalog
                    .err_flags
                    .iter()
                    .filter(|(_, bit)| *err_flags as u32 & bit != 0)
                    .map(|(n, _)| n.as_str())
                    .collect();
                let label = if names.is_empty() { "ok".to_string() } else { names.join("|") };
                let id = format!("{node}/heartbeat/err_flags");
                let ch = self.channel(id, || {
                    Self::meta(&node, "err_flags", "bitmask", ChannelKind::Status, "Heartbeat error flags")
                });
                let l = self.intern(&label);
                let c = &mut self.channels[ch];
                c.push(time_i64(t), *err_flags as f64);
                c.labels.push(l);
            }
            CanContent::HealthPage { fields, .. } => {
                let fields = fields.clone();
                self.health_fields(&node, t, &fields);
            }
            CanContent::TimeSync { .. } | CanContent::TimeFollowUp { .. } => self.integrity.time_sync_frames += 1,
            CanContent::Command { code, args } => {
                let name = self.catalog.commands.get(&(*code as u32)).cloned().unwrap_or_else(|| format!("code{code}"));
                self.text(&node, "command", t, &format!("{name} {}", hex(args)));
            }
            CanContent::UpdateCtrl { op, target, .. } => {
                let op = self.catalog.update_name("ops", *op);
                let target = if *target == 0xFF { "ALL".to_string() } else { self.catalog.node_name(*target) };
                self.text(&node, "update", t, &format!("{op} {target}"));
            }
            CanContent::UpdateData { .. } => self.integrity.update_data_frames += 1,
            CanContent::UpdateStatus { op, result, state, .. } => {
                let label = format!(
                    "{} {} {}",
                    self.catalog.update_name("ops", *op),
                    self.catalog.update_name("results", *result),
                    self.catalog.update_name("states", *state)
                );
                self.text(&node, "update", t, &label);
            }
            CanContent::Raw => {
                let ident = if f.is_extended() { format!("0x{:08X}", f.id) } else { format!("0x{:03X}", f.id) };
                self.text(&node, "can_raw", t, &format!("{ident} {}", hex(&f.data)));
            }
        }
    }

    /// Add one decoded record.
    pub fn push_record(&mut self, r: &Record) {
        self.integrity.records += 1;
        let logger = self.logger.clone();
        match r {
            Record::Session(s) => {
                self.t_us = s.start_time_us;
                self.logger = self.catalog.node_name(s.node_id);
                self.integrity.catalog_checked = s.catalog_hash == self.catalog.catalog_hash;
                self.meta = Some(SessionMeta {
                    format_version: s.format_version,
                    protocol_version: s.protocol_version,
                    fw_version: s.fw_version,
                    catalog_hash: s.catalog_hash,
                    config_crc: s.config_crc,
                    logger: self.logger.clone(),
                    reset_reason: s.reset_reason,
                    boot_count: s.boot_count,
                    start_time_us: s.start_time_us,
                    config: s
                        .config_text
                        .lines()
                        .map(|l| match l.split_once('=') {
                            Some((k, v)) => (k.to_string(), v.to_string()),
                            None => (String::new(), l.to_string()),
                        })
                        .collect(),
                });
            }
            Record::Sample(s) => {
                self.sample(s);
                if s.synced {
                    self.t_us = s.t_us;
                }
            }
            Record::Health(h) => {
                let node = self.catalog.node_name(h.node_id);
                self.health_fields(&node, self.t_us, &h.fields);
            }
            Record::CanFrame(f) => self.can_frame(f),
            Record::Loss { dropped_records, dropped_bytes, t_us } => {
                self.t_us = *t_us;
                self.integrity.dropped_records += *dropped_records as u64;
                self.integrity.dropped_bytes += *dropped_bytes as u64;
                self.numeric(&logger, "loss/dropped_records", "dropped_records", "", *t_us, *dropped_records as f64);
                self.numeric(&logger, "loss/dropped_bytes", "dropped_bytes", "", *t_us, *dropped_bytes as f64);
            }
            Record::Text(text) => self.text(&logger, "text", self.t_us, text),
            Record::End { t_us, .. } => {
                self.t_us = *t_us;
                self.integrity.end_record = true;
            }
            Record::Key(_) => {}
            Record::Tick { .. } => self.integrity.tick_records += 1,
            Record::Value(v) => {
                self.t_us = v.t_us;
                let id = format!("{logger}/output/{}", v.key);
                let kind = if v.is_bool() { ChannelKind::Boolean } else { ChannelKind::Numeric };
                let ch = self.channel(id, || Self::meta(&logger, &v.key, &v.unit, kind, "Car logic output"));
                match v.number() {
                    Some(x) => self.push_number(ch, v.t_us, x),
                    None => self.push_unavailable(ch, v.t_us, &v.status_name()),
                }
            }
            Record::Malformed { .. } => self.integrity.malformed_records += 1,
            Record::Unknown => self.integrity.unknown_records += 1,
        }
    }

    /// Add the records of a live packet.
    pub fn push_packet(&mut self, p: &Packet) {
        for pr in &p.records {
            match &pr.record {
                Some(r) => self.push_record(r),
                None => {
                    // Live-only record types (HEALTH_LITE, dump records) carry no
                    // plotted data yet; count them.
                    self.integrity.records += 1;
                }
            }
        }
    }

    /// Decode one raw log record into this session.
    pub fn push_raw(&mut self, rtype: u8, payload: &[u8]) {
        let r = decode_log_record(&self.catalog, &mut self.dec, rtype, payload);
        self.push_record(&r);
    }

    /// Decode live packet records with this session's bus state.
    pub fn decoder(&mut self) -> &mut BusDecoder {
        &mut self.dec
    }

    /// Sort out-of-order channels; call once after bulk loading.
    pub fn finish(&mut self) {
        for c in &mut self.channels {
            c.sort();
        }
        let mut d = std::mem::take(&mut self.deriver);
        d.update(self);
        self.deriver = d;
        self.revision += 1;
    }

    /// Earliest and latest sample time on the shared clock, in microseconds.
    pub fn time_range(&self) -> Option<(i64, i64)> {
        let mut lo = i64::MAX;
        let mut hi = i64::MIN;
        for c in self.channels.iter().filter(|c| c.meta.clock == "central") {
            if let (Some(&a), Some(&b)) = (c.t_us.first(), c.t_us.last()) {
                lo = lo.min(a);
                hi = hi.max(b);
            }
        }
        (lo <= hi).then_some((lo, hi))
    }

    pub fn sample_count(&self) -> usize {
        self.channels.iter().map(Channel::len).sum()
    }
}

/// The SESSION record at the start of a log, if its first record is one.
pub fn peek_session(data: &[u8], cat: &Catalog) -> Option<SessionInfo> {
    let mut reader = LogReader::new(data);
    let first = reader.next()?;
    if first.rtype != REC_SESSION {
        return None;
    }
    match decode_log_record(cat, &mut BusDecoder::new(), first.rtype, first.payload) {
        Record::Session(s) => Some(s),
        _ => None,
    }
}

/// Pick the catalog a log was written with: bundled, or a `catalog.json`
/// next to the log whose content matches its own hash.
pub fn catalog_for_log(data: &[u8], path: Option<&Path>) -> Result<(Catalog, Option<SessionInfo>), Error> {
    let latest = Catalog::latest();
    let Some(info) = peek_session(data, &latest) else {
        return Ok((latest, None));
    };
    if let Some(c) = Catalog::bundled_with_hash(info.catalog_hash) {
        return Ok((c, Some(info)));
    }
    if let Some(dir) = path.and_then(Path::parent) {
        let candidate = dir.join("catalog.json");
        if let Ok(c) = Catalog::from_file(&candidate) {
            if c.catalog_hash == info.catalog_hash && c.computed_hash() == c.catalog_hash {
                return Ok((c, Some(info)));
            }
        }
    }
    Err(Error::CatalogMismatch { log: info.catalog_hash, catalog: latest.catalog_hash })
}

/// Read a whole log into a session. `progress` gets the fraction read;
/// setting `cancel` stops the read.
pub fn load_log(
    data: &[u8],
    path: Option<&Path>,
    mut progress: impl FnMut(f64),
    cancel: &AtomicBool,
) -> Result<Session, Error> {
    if data.is_empty() {
        return Err(Error::Log("the file is empty".into()));
    }
    let (catalog, info) = catalog_for_log(data, path)?;
    let source = path.map(|p| p.display().to_string()).unwrap_or_else(|| "log".into());
    let mut session = Session::new(catalog, source);
    if info.is_none() {
        session.integrity.notes.push("no SESSION record: decoded with the newest bundled catalog, unchecked".into());
    }
    let mut reader = LogReader::new(data);
    let mut n = 0u64;
    while let Some(raw) = reader.next() {
        session.push_raw(raw.rtype, raw.payload);
        n += 1;
        if n % 65536 == 0 {
            if cancel.load(Ordering::Relaxed) {
                return Err(Error::Cancelled);
            }
            progress(reader.position() as f64 / data.len() as f64);
        }
    }
    if n == 0 {
        return Err(Error::Log("no valid log record found: is this an .lbrlog file?".into()));
    }
    let i = &mut session.integrity;
    i.corrupt_regions = reader.corrupt_regions;
    i.skipped_bytes = reader.skipped_bytes;
    i.truncated_tail = reader.truncated_tail;
    i.regions = reader.regions.iter().take(MAX_REGIONS).copied().collect();
    session.finish();
    progress(1.0);
    Ok(session)
}

/// Memory-map and load a log file (read-only; the file is never written).
pub fn load_log_file(path: &Path, progress: impl FnMut(f64), cancel: &AtomicBool) -> Result<Session, Error> {
    let file = std::fs::File::open(path).map_err(|e| Error::Io(format!("{}: {e}", path.display())))?;
    let len = file.metadata().map(|m| m.len()).unwrap_or(0);
    if len == 0 {
        return Err(Error::Log(format!("{}: the file is empty", path.display())));
    }
    // SAFETY: the map is read-only and dropped before returning. Another
    // process truncating the file while it is read is the usual mmap caveat.
    let map = unsafe { memmap2::Mmap::map(&file) }.map_err(|e| Error::Io(format!("{}: {e}", path.display())))?;
    load_log(&map, Some(path), progress, cancel)
}
