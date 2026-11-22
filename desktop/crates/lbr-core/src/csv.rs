//! lbr-csv version 1 export (docs/protocol.md "CSV export"), equal byte for
//! byte to `lbr_decode.py csv`.

use crate::catalog::Catalog;
use crate::fmt::{csv_f32, csv_time, fmt_g};
use crate::log::LogReader;
use crate::records::*;
use crate::Error;

pub const CSV_VERSION: u32 = 1;
const COLUMNS: [&str; 9] = ["t_s", "kind", "node", "name", "value", "unit", "status", "synced", "seq"];

fn field(out: &mut String, s: &str) {
    if s.contains([',', '"', '\n', '\r']) {
        out.push('"');
        out.push_str(&s.replace('"', "\"\""));
        out.push('"');
    } else {
        out.push_str(s);
    }
}

pub struct CsvExporter<'c> {
    cat: &'c Catalog,
    pub out: String,
    dec: BusDecoder,
    t_us: u64,
    logger: String,
    catalog_checked: u32,
    tick_records: u64,
    time_sync_frames: u64,
    time_follow_up_frames: u64,
    update_data_frames: u64,
}

impl<'c> CsvExporter<'c> {
    pub fn new(cat: &'c Catalog) -> Self {
        let mut x = Self {
            cat,
            out: String::new(),
            dec: BusDecoder::new(),
            t_us: 0,
            logger: String::new(),
            catalog_checked: 0,
            tick_records: 0,
            time_sync_frames: 0,
            time_follow_up_frames: 0,
            update_data_frames: 0,
        };
        x.out.push_str(&COLUMNS.join(","));
        x.out.push('\n');
        x.row(0, "format", "", "lbr_csv_version", &CSV_VERSION.to_string(), "", "", "", "");
        x
    }

    #[allow(clippy::too_many_arguments)]
    fn row(&mut self, t_us: u64, kind: &str, node: &str, name: &str, value: &str, unit: &str, status: &str, synced: &str, seq: &str) {
        let cells = [csv_time(t_us).as_str(), kind, node, name, value, unit, status, synced, seq].map(str::to_string);
        for (i, c) in cells.iter().enumerate() {
            if i > 0 {
                self.out.push(',');
            }
            field(&mut self.out, c);
        }
        self.out.push('\n');
    }

    fn simple(&mut self, t_us: u64, kind: &str, node: &str, name: &str, value: &str) {
        self.row(t_us, kind, node, name, value, "", "", "", "");
    }

    fn sample(&mut self, s: &Sample) {
        let cat = self.cat;
        let info = cat.signals.get(&s.signal);
        let mut kind = "sample".to_string();
        let mut unit = info.map(|i| i.unit.clone()).unwrap_or_default();
        let mut status = "ok".to_string();
        let mut name = match info {
            Some(i) => i.name.clone(),
            None => format!("signal_0x{:04x}", s.signal),
        };
        let mut value = String::new();
        if !s.valid {
            status = cat.reason_name(s.bits).to_string();
        } else if cat.is_event_signal(s.signal) {
            kind = info.map(|i| i.name.to_lowercase()).unwrap_or_default();
            name = cat.event_name(s.bits & 0xFFFF).to_string();
            value = (s.bits >> 16).to_string();
            unit.clear();
        } else {
            value = match s.type_name(cat) {
                "f32" => csv_f32(s.bits),
                "i32" => (s.bits as i32).to_string(),
                _ => s.bits.to_string(),
            };
        }
        let node = cat.node_name(s.source);
        let synced = (s.synced as u8).to_string();
        self.row(s.t_us, &kind, &node, &name, &value, &unit, &status, &synced, &s.seq.to_string());
    }

    fn can_frame(&mut self, f: &CanFrame) {
        self.t_us = f.t_us;
        let t = f.t_us;
        let node = self.cat.node_name(f.sender);
        match &f.content {
            CanContent::Samples(samples) => {
                for s in samples {
                    self.sample(s);
                }
            }
            CanContent::Heartbeat { state, err_flags } => {
                let names: Vec<&str> = self
                    .cat
                    .err_flags
                    .iter()
                    .filter(|(_, bit)| *err_flags as u32 & bit != 0)
                    .map(|(n, _)| n.as_str())
                    .collect();
                let status = if names.is_empty() { "ok".to_string() } else { names.join("|") };
                self.simple(t, "heartbeat", &node, "state", &state.to_string());
                self.row(t, "heartbeat", &node, "err_flags", &err_flags.to_string(), "bitmask", &status, "", "");
            }
            CanContent::HealthPage { fields, .. } => {
                for (k, v) in fields.clone() {
                    self.simple(t, "health", &node, k, &v.to_string());
                }
            }
            CanContent::TimeSync { .. } => self.time_sync_frames += 1,
            CanContent::TimeFollowUp { .. } => self.time_follow_up_frames += 1,
            CanContent::Command { code, args } => {
                let name = self.cat.commands.get(&(*code as u32)).cloned().unwrap_or_else(|| format!("code{code}"));
                self.simple(t, "command", &node, &name, &hex(args));
            }
            CanContent::UpdateCtrl { op, target, .. } => {
                let target = if *target == 0xFF { "ALL".to_string() } else { self.cat.node_name(*target) };
                let op = self.cat.update_name("ops", *op);
                self.simple(t, "update", &node, &op, &target);
            }
            CanContent::UpdateData { .. } => self.update_data_frames += 1,
            CanContent::UpdateStatus { op, result, state, .. } => {
                let op = self.cat.update_name("ops", *op);
                let result = self.cat.update_name("results", *result);
                let state = self.cat.update_name("states", *state);
                self.row(t, "update", &node, &op, &result, "", &state, "", "");
            }
            CanContent::Raw => {
                let ident = if f.is_extended() { format!("0x{:08X}", f.id) } else { format!("0x{:03X}", f.id) };
                self.simple(t, "can_raw", &node, &ident, &hex(&f.data));
            }
        }
    }

    /// Export one log record. Fails on a catalog mismatch, as the reference does.
    pub fn record(&mut self, rtype: u8, p: &[u8]) -> Result<(), Error> {
        let r = decode_log_record(self.cat, &mut self.dec, rtype, p);
        let logger = self.logger.clone();
        match &r {
            Record::Session(s) => {
                self.t_us = s.start_time_us;
                self.logger = self.cat.node_name(s.node_id);
                if s.catalog_hash != self.cat.catalog_hash {
                    return Err(Error::CatalogMismatch { log: s.catalog_hash, catalog: self.cat.catalog_hash });
                }
                self.catalog_checked = 1;
                let lg = self.logger.clone();
                let t = self.t_us;
                for (k, v) in [
                    ("format_version", s.format_version as u64),
                    ("protocol_version", s.protocol_version as u64),
                    ("fw_version", s.fw_version as u64),
                    ("catalog_hash", s.catalog_hash as u64),
                    ("config_crc", s.config_crc as u64),
                    ("reset_reason", s.reset_reason as u64),
                    ("boot_count", s.boot_count as u64),
                    ("start_time_us", s.start_time_us),
                ] {
                    self.simple(t, "session", &lg, k, &v.to_string());
                }
                for line in py_splitlines(&s.config_text) {
                    match line.split_once('=') {
                        Some((k, v)) => self.simple(t, "config", &lg, k, v),
                        None => self.simple(t, "config", &lg, "", line),
                    }
                }
            }
            Record::Sample(s) => {
                self.sample(s);
                if s.synced {
                    self.t_us = s.t_us;
                }
            }
            Record::Health(h) => {
                let node = self.cat.node_name(h.node_id);
                for (k, v) in &h.fields {
                    self.simple(self.t_us, "health", &node, k, &v.to_string());
                }
            }
            Record::CanFrame(f) => self.can_frame(f),
            Record::Loss { dropped_records, dropped_bytes, t_us } => {
                self.t_us = *t_us;
                self.simple(*t_us, "loss", &logger, "dropped_records", &dropped_records.to_string());
                self.simple(*t_us, "loss", &logger, "dropped_bytes", &dropped_bytes.to_string());
            }
            Record::Text(text) => self.simple(self.t_us, "text", &logger, "text", text),
            Record::End { t_us, records_written } => {
                self.t_us = *t_us;
                self.simple(*t_us, "end", &logger, "records_written", &records_written.to_string());
            }
            Record::Key(_) => {}
            Record::Tick { .. } => self.tick_records += 1,
            Record::Value(v) => {
                self.t_us = v.t_us;
                let value = match (v.ok(), v.is_bool()) {
                    (false, _) => String::new(),
                    (true, true) => ((v.bits != 0) as u8).to_string(),
                    (true, false) => fmt_g(f32::from_bits(v.bits) as f64, 9),
                };
                let status = if v.ok() { "ok".to_string() } else { v.status_name() };
                self.row(v.t_us, "output", &logger, &v.key, &value, &v.unit, &status, "1", "");
            }
            Record::Malformed { .. } => {
                self.row(self.t_us, "unknown_record", &logger, &format!("type{rtype}"), &hex(p), "", "malformed", "", "");
            }
            Record::Unknown => {
                self.simple(self.t_us, "unknown_record", &logger, &format!("type{rtype}"), &hex(p));
            }
        }
        Ok(())
    }

    pub fn finish(&mut self, reader: &LogReader, records: u64) {
        let lg = self.logger.clone();
        let t = self.t_us;
        for (k, v) in [
            ("records", records),
            ("corrupt_regions", reader.corrupt_regions),
            ("skipped_bytes", reader.skipped_bytes),
            ("truncated_tail", reader.truncated_tail),
            ("time_sync_frames", self.time_sync_frames),
            ("time_follow_up_frames", self.time_follow_up_frames),
            ("update_data_frames", self.update_data_frames),
            ("catalog_checked", self.catalog_checked as u64),
        ] {
            self.simple(t, "integrity", &lg, k, &v.to_string());
        }
        if self.tick_records > 0 {
            let n = self.tick_records.to_string();
            self.simple(t, "integrity", &lg, "tick_records", &n);
        }
    }
}

/// Python `str.splitlines()` for the line breaks a config text can hold.
fn py_splitlines(s: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = 0;
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() {
        let c = s[i..].chars().next().unwrap();
        let len = c.len_utf8();
        let brk = matches!(c, '\n' | '\r' | '\x0b' | '\x0c' | '\x1c' | '\x1d' | '\x1e' | '\u{85}');
        if brk {
            out.push(&s[start..i]);
            i += len;
            if c == '\r' && i < b.len() && b[i] == b'\n' {
                i += 1;
            }
            start = i;
        } else {
            i += len;
        }
    }
    if start < b.len() {
        out.push(&s[start..]);
    }
    out
}

/// Export a whole log as lbr-csv.
pub fn export_csv(cat: &Catalog, data: &[u8]) -> Result<String, Error> {
    let mut reader = LogReader::new(data);
    let mut x = CsvExporter::new(cat);
    let mut n = 0u64;
    for raw in reader.by_ref() {
        x.record(raw.rtype, raw.payload)?;
        n += 1;
    }
    x.finish(&reader, n);
    Ok(x.out)
}
