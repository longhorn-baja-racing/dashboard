//! Record decoders: samples, health records, CAN frames and log records.
//!
//! A line-by-line port of the firmware's reference decoder
//! (`dev/tools/lbr_decode.py`), so every value, time and name equals what that
//! tool and the firmware's golden fixtures say.

use std::collections::HashMap;

use crate::catalog::{Catalog, Encoding, Frame, TYPE_BOOL, TYPE_F32};

pub const REC_SESSION: u8 = 0x01;
pub const REC_SAMPLE: u8 = 0x02;
pub const REC_HEALTH: u8 = 0x03;
pub const REC_CAN_FRAME: u8 = 0x04;
pub const REC_LOSS: u8 = 0x05;
pub const REC_TEXT: u8 = 0x06;
pub const REC_END: u8 = 0x07;
pub const REC_HEALTH_LITE: u8 = 0x08;
pub const REC_FILE_INFO: u8 = 0x10;
pub const REC_FILE_CHUNK: u8 = 0x11;
pub const REC_FILE_END: u8 = 0x12;
pub const REC_KEY: u8 = 0x20;
pub const REC_VALUE: u8 = 0x21;
pub const REC_TICK: u8 = 0x22;

pub const HEALTH_PAGES: usize = 12;
pub const SESSION_FIXED: usize = 32;
const REC_FLAG_EXT: u8 = 0x01;

/// Car logic output status names (`lbr_status`).
pub const OUTPUT_STATUS: [&str; 12] = [
    "OK",
    "UNSPECIFIED",
    "NOT_FITTED",
    "NO_DATA",
    "SENSOR_FAULT",
    "OUT_OF_RANGE",
    "NOT_CALIBRATED",
    "BUS_ERROR",
    "STALE",
    "NODE_LOST",
    "NODE_MISSING",
    "BAD_MATH",
];
pub const TICK_KINDS: [&str; 3] = ["start", "logic", "heartbeat"];

pub fn record_name(rtype: u8) -> &'static str {
    match rtype {
        REC_SESSION => "SESSION",
        REC_SAMPLE => "SAMPLE",
        REC_HEALTH => "HEALTH",
        REC_CAN_FRAME => "CAN_FRAME",
        REC_LOSS => "LOSS",
        REC_TEXT => "TEXT",
        REC_END => "END",
        REC_KEY => "KEY",
        REC_VALUE => "VALUE",
        REC_TICK => "TICK",
        _ => "?",
    }
}

/// Little-endian reads that fail instead of panicking on short input.
#[derive(Clone, Copy)]
pub struct Bytes<'a>(pub &'a [u8]);

pub type DecodeResult<T> = Result<T, String>;

impl<'a> Bytes<'a> {
    fn take<const N: usize>(&self, off: usize) -> DecodeResult<[u8; N]> {
        self.0
            .get(off..off + N)
            .map(|s| s.try_into().unwrap())
            .ok_or_else(|| format!("need {} bytes at offset {off}, have {}", N, self.0.len()))
    }
    pub fn u8(&self, off: usize) -> DecodeResult<u8> {
        self.0.get(off).copied().ok_or_else(|| "index out of range".to_string())
    }
    pub fn u16(&self, off: usize) -> DecodeResult<u16> {
        Ok(u16::from_le_bytes(self.take(off)?))
    }
    pub fn i16(&self, off: usize) -> DecodeResult<i16> {
        Ok(i16::from_le_bytes(self.take(off)?))
    }
    pub fn u32(&self, off: usize) -> DecodeResult<u32> {
        Ok(u32::from_le_bytes(self.take(off)?))
    }
    pub fn i32(&self, off: usize) -> DecodeResult<i32> {
        Ok(i32::from_le_bytes(self.take(off)?))
    }
    pub fn u64(&self, off: usize) -> DecodeResult<u64> {
        Ok(u64::from_le_bytes(self.take(off)?))
    }
}

pub fn hex(b: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut s = String::with_capacity(b.len() * 2);
    for &x in b {
        s.push(DIGITS[(x >> 4) as usize] as char);
        s.push(DIGITS[(x & 15) as usize] as char);
    }
    s
}

pub fn latin1(b: &[u8]) -> String {
    b.iter().map(|&c| c as char).collect()
}

fn ascii_replace(b: &[u8]) -> String {
    b.iter().map(|&c| if c < 0x80 { c as char } else { '\u{FFFD}' }).collect()
}

/// One measurement: a SAMPLE record, or a field of a CAN data or event frame.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sample {
    pub signal: u16,
    pub source: u8,
    /// Index into the catalog's value types (`raw` for signals the catalog lacks).
    pub type_index: u8,
    pub valid: bool,
    pub synced: bool,
    pub seq_inferred: bool,
    pub seq: u32,
    pub t_us: u64,
    /// Value bits, or the unavailable reason when not valid.
    pub bits: u32,
}

impl Sample {
    pub fn type_name<'c>(&self, cat: &'c Catalog) -> &'c str {
        cat.type_name(self.type_index)
    }
}

pub fn decode_sample(cat: &Catalog, b: &[u8]) -> DecodeResult<Sample> {
    let r = Bytes(b);
    let signal = r.u16(0)?;
    let source = r.u8(2)?;
    let tf = r.u8(3)?;
    let seq = r.u32(4)?;
    let t_us = r.u64(8)?;
    let mut bits = r.u32(16)?;
    if tf & 0x80 != 0 || (tf & 0x0F) as usize >= cat.value_types.len() {
        return Err("bad sample flags".into());
    }
    let type_index = tf & 0x0F;
    let valid = tf & 0x10 != 0;
    if cat.type_name(type_index) == TYPE_BOOL && valid {
        bits = (bits != 0) as u32;
    }
    Ok(Sample {
        signal,
        source,
        type_index,
        valid,
        synced: tf & 0x20 != 0,
        seq_inferred: tf & 0x40 != 0,
        seq,
        t_us,
        bits,
    })
}

/// Health page layouts: (field name or None for reserved, size, signed).
type HealthField = (Option<&'static str>, usize, bool);

const HEALTH_LAYOUT: [&[HealthField]; HEALTH_PAGES] = [
    &[(Some("uptime_ms"), 4, false), (Some("reset_reason"), 1, false), (Some("state"), 1, false), (Some("flags"), 2, false)],
    &[(Some("fw_version"), 4, false), (Some("protocol_version"), 2, false), (Some("boot_count"), 2, false)],
    &[(Some("catalog_hash"), 4, false), (Some("config_crc"), 4, false)],
    &[(Some("can_tec"), 1, false), (Some("can_rec"), 1, false), (None, 2, false), (Some("can_bus_off_count"), 4, false)],
    &[(Some("can_tx_dropped"), 4, false), (Some("can_rx_dropped"), 4, false)],
    &[(Some("overflow_count"), 4, false), (Some("queue_high_water"), 4, false)],
    &[(Some("write_error_count"), 4, false), (Some("transport_error_count"), 4, false)],
    &[(Some("sensor_status"), 4, false), (Some("calibration_state"), 4, false)],
    &[(Some("last_sample_age_ms"), 4, false), (Some("last_sd_write_age_ms"), 4, false)],
    &[(Some("acquire_hz"), 2, false), (Some("publish_hz"), 2, false), (Some("log_hz"), 2, false), (None, 2, false)],
    &[(Some("time_step_count"), 4, false), (Some("last_sync_error_us"), 4, true)],
    &[(Some("rejected_count"), 4, false), (Some("can_bus_errors"), 4, false)],
];

pub type HealthFields = Vec<(&'static str, i64)>;

/// One 8-byte health page; a set reserved field is an error.
pub fn decode_health_page(page: usize, b: &[u8]) -> DecodeResult<HealthFields> {
    if b.len() != 8 {
        return Err(format!("health page {page}: need 8 bytes, have {}", b.len()));
    }
    let r = Bytes(b);
    let mut out = Vec::new();
    let mut off = 0;
    for &(name, size, signed) in HEALTH_LAYOUT[page] {
        let v: i64 = match (size, signed) {
            (1, _) => r.u8(off)? as i64,
            (2, _) => r.u16(off)? as i64,
            (4, true) => r.i32(off)? as i64,
            _ => r.u32(off)? as i64,
        };
        match name {
            Some(n) => out.push((n, v)),
            None if v != 0 => return Err("reserved health field set".into()),
            None => {}
        }
        off += size;
    }
    Ok(out)
}

#[derive(Debug, Clone, PartialEq)]
pub struct Health {
    pub node_id: u8,
    pub fields: HealthFields,
}

pub fn decode_health(b: &[u8]) -> DecodeResult<Health> {
    let node_id = Bytes(b).u8(0)?;
    let mut fields = Vec::new();
    for page in 0..HEALTH_PAGES {
        let start = (1 + 8 * page).min(b.len());
        let end = (9 + 8 * page).min(b.len());
        fields.extend(decode_health_page(page, &b[start..end])?);
    }
    Ok(Health { node_id, fields })
}

fn unwrap24(t_lo: u32, reference: u64) -> u64 {
    let r = reference as i128;
    let mut d = (r - t_lo as i128) & 0xFF_FFFF;
    if d >= 0x80_0000 {
        d -= 0x100_0000;
    }
    (r - d).clamp(0, u64::MAX as i128) as u64
}

fn grid_index(counter: u16, rx_us: u64, period: u64) -> i128 {
    let k_rx = (rx_us / period) as i128;
    let mut d = (k_rx - counter as i128) & 0xFFFF;
    if d >= 0x8000 {
        d -= 0x10000;
    }
    let k = k_rx - d;
    if k < 0 {
        counter as i128
    } else {
        k
    }
}

/// A car logic output name announced by a KEY record.
#[derive(Debug, Clone, PartialEq)]
pub struct OutputKey {
    pub key_id: u16,
    pub key: String,
    pub value_type: String,
    pub unit: String,
}

/// State carried across records: which nodes are on the shared clock, and
/// the car logic output names seen so far.
#[derive(Debug, Clone, Default)]
pub struct BusDecoder {
    hb: HashMap<u8, u8>,
    pub keys: HashMap<u16, OutputKey>,
}

const NOT_SYNCED: u8 = 0x01;

impl BusDecoder {
    pub fn new() -> Self {
        Self::default()
    }

    fn forget_sync(&mut self, cat: &Catalog, source: u8, value: u32) {
        let name = cat.events.get(&(value & 0xFFFF)).map(String::as_str);
        let node = match name {
            Some("BOOT") => source as i64,
            Some("NODE_LOST") | Some("NODE_FOUND") => (value >> 16) as i64,
            _ => return,
        };
        if cat.is_can_node(node) {
            self.hb.insert(node as u8, NOT_SYNCED);
        }
    }

    pub fn synced(&self, cat: &Catalog, node: u8) -> bool {
        node == cat.central || self.hb.get(&node).is_some_and(|f| f & NOT_SYNCED == 0)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum UpdateStatusDetail {
    Info { pending: bool, hash: u32 },
    Progress { next_k: u32, version: u8 },
}

/// What a CAN frame turned out to be.
#[derive(Debug, Clone, PartialEq)]
pub enum CanContent {
    /// Not LBR traffic, an unknown id or a malformed frame.
    Raw,
    Heartbeat { state: u8, err_flags: u8 },
    Samples(Vec<Sample>),
    TimeSync { seq: u8, epoch: u16, ms: u32 },
    TimeFollowUp { seq: u8, tx_us: u64 },
    Command { code: u8, args: Vec<u8> },
    UpdateCtrl { op: u8, target: u8, args: Vec<u8> },
    UpdateData { k_lo: u8 },
    UpdateStatus { op: u8, result: u8, state: u8, detail: UpdateStatusDetail },
    HealthPage { page: usize, fields: HealthFields },
}

#[derive(Debug, Clone, PartialEq)]
pub struct CanFrame {
    pub t_us: u64,
    pub flags: u8,
    pub id: u32,
    pub sender: u8,
    pub dlc: u8,
    /// The first `dlc` data bytes (fewer if the record was short).
    pub data: Vec<u8>,
    pub content: CanContent,
}

impl CanFrame {
    pub fn is_extended(&self) -> bool {
        self.flags & REC_FLAG_EXT != 0
    }
}

fn can_sender(cat: &Catalog, can_id: u32) -> u8 {
    let ids = &cat.ids;
    if can_id > 0x7FF {
        return 0;
    }
    if [ids.time_sync, ids.time_follow_up, ids.command, ids.update_ctrl, ids.update_data]
        .contains(&can_id)
    {
        return cat.central;
    }
    for base in [ids.event_base, ids.heartbeat_base, ids.update_status_base] {
        if base < can_id && can_id <= base + ids.can_node_max {
            return (can_id - base) as u8;
        }
    }
    if can_id >= ids.health_base + 16 {
        let node = ((can_id - ids.health_base) >> 4) as i64;
        let page = (can_id & 0xF) as usize;
        return if cat.is_can_node(node) && page < HEALTH_PAGES { node as u8 } else { 0 };
    }
    cat.frames.get(&can_id).map(|f| f.info.sender).unwrap_or(0)
}

fn decode_field(cat: &Catalog, f: &crate::catalog::Field, data: Bytes) -> DecodeResult<(u8, bool, u32)> {
    let raw: i64 = match f.enc {
        Encoding::I16 => data.i16(f.offset)? as i64,
        Encoding::U16 => data.u16(f.offset)? as i64,
        Encoding::U8 => data.u8(f.offset)? as i64,
        Encoding::I32 => data.i32(f.offset)? as i64,
        Encoding::U32 => data.u32(f.offset)? as i64,
    };
    let (type_index, type_name) = match cat.signals.get(&f.signal) {
        Some(s) => (
            cat.value_types.iter().position(|t| *t == s.type_name).unwrap_or(6) as u8,
            s.type_name.as_str(),
        ),
        None => (cat.value_types.iter().position(|t| t == "raw").unwrap_or(6) as u8, "raw"),
    };
    let base = f.enc.unavailable_base();
    if base <= raw && raw < base + 8 {
        return Ok((type_index, false, (raw - base) as u32));
    }
    let bits = match type_name {
        TYPE_F32 => ((raw as f64 * f.scale32) as f32).to_bits(),
        TYPE_BOOL => (raw != 0) as u32,
        _ => raw as u32,
    };
    Ok((type_index, true, bits))
}

fn decode_data_frame(
    cat: &Catalog,
    dec: &BusDecoder,
    f: &Frame,
    t_us: u64,
    data: Bytes,
) -> DecodeResult<Vec<Sample>> {
    let period = 1_000_000 / f.info.rate_hz as u64;
    let infer = f.info.counter_offset.is_none();
    let k: i128 = match f.info.counter_offset {
        None => (t_us / period) as i128,
        Some(off) => grid_index(data.u16(off as usize)?, t_us, period),
    };
    let synced = dec.synced(cat, f.info.sender);
    let t = (k * period as i128).clamp(0, u64::MAX as i128) as u64;
    f.fields
        .iter()
        .map(|fd| {
            let (type_index, valid, bits) = decode_field(cat, fd, data)?;
            Ok(Sample {
                signal: fd.signal,
                source: f.info.sender,
                type_index,
                valid,
                synced,
                seq_inferred: infer,
                seq: k as u32,
                t_us: t,
                bits,
            })
        })
        .collect()
}

fn status_index(cat: &Catalog) -> u8 {
    cat.value_types.iter().position(|t| t == "status").unwrap_or(5) as u8
}

pub fn decode_can_frame(
    cat: &Catalog,
    dec: &mut BusDecoder,
    t_us: u64,
    flags: u8,
    can_id: u32,
    dlc: u8,
    raw_data: &[u8],
) -> DecodeResult<CanFrame> {
    let ext = flags & REC_FLAG_EXT != 0;
    let shown = &raw_data[..(dlc as usize).min(raw_data.len())];
    let mut frame = CanFrame {
        t_us,
        flags,
        id: can_id,
        sender: if ext { 0 } else { can_sender(cat, can_id) },
        dlc,
        data: shown.to_vec(),
        content: CanContent::Raw,
    };
    if ext || can_id > 0x7FF {
        return Ok(frame);
    }
    let ids = &cat.ids;
    let data = Bytes(raw_data);
    let rel = |base: u32| can_id as i64 - base as i64;
    frame.content = if cat.is_can_node(rel(ids.heartbeat_base)) && dlc == 2 {
        let err_flags = data.u8(1)?;
        let state = data.u8(0)?;
        dec.hb.insert(rel(ids.heartbeat_base) as u8, err_flags);
        CanContent::Heartbeat { state, err_flags }
    } else if cat.is_can_node(rel(ids.event_base)) && dlc == 8 {
        let node = rel(ids.event_base) as u8;
        let fl = data.u8(4)?;
        let name = if fl & 1 != 0 { "FAULT" } else { "EVENT" };
        let signal = *cat.by_name.get(name).ok_or_else(|| format!("catalog lacks {name}"))?;
        let t_lo = data.u8(5)? as u32 | (data.u8(6)? as u32) << 8 | (data.u8(7)? as u32) << 16;
        let value = data.u32(0)?;
        let s = Sample {
            signal,
            source: node,
            type_index: status_index(cat),
            valid: true,
            synced: fl & 2 != 0,
            seq_inferred: false,
            seq: ((fl >> 2) & 0x3F) as u32,
            t_us: unwrap24(t_lo, t_us),
            bits: value,
        };
        dec.forget_sync(cat, node, value);
        CanContent::Samples(vec![s])
    } else if let Some(f) = cat.frames.get(&can_id).filter(|f| f.info.dlc == dlc) {
        CanContent::Samples(decode_data_frame(cat, dec, f, t_us, data)?)
    } else if can_id == ids.time_sync && dlc == 8 {
        CanContent::TimeSync {
            seq: data.u8(4)?,
            epoch: data.u8(5)? as u16 | (data.u8(6)? as u16) << 8,
            ms: data.u32(0)?,
        }
    } else if can_id == ids.time_follow_up && dlc == 8 {
        CanContent::TimeFollowUp { seq: data.u8(0)?, tx_us: data.u64(0)? >> 8 }
    } else if can_id == ids.command && dlc == 8 {
        CanContent::Command { code: data.u8(0)?, args: slice(raw_data, 1, 8) }
    } else if can_id == ids.update_ctrl && dlc == 8 {
        CanContent::UpdateCtrl { op: data.u8(0)?, target: data.u8(1)?, args: slice(raw_data, 2, 8) }
    } else if can_id == ids.update_data && dlc == 8 {
        CanContent::UpdateData { k_lo: data.u8(0)? }
    } else if cat.is_can_node(rel(ids.update_status_base)) && dlc == 8 {
        let op = data.u8(0)?;
        let detail = if cat.update.ops.get(op as usize).is_some_and(|o| o == "INFO") {
            UpdateStatusDetail::Info {
                pending: data.u8(3)? != 0,
                hash: u32::from_be_bytes([data.u8(4)?, data.u8(5)?, data.u8(6)?, data.u8(7)?]),
            }
        } else {
            UpdateStatusDetail::Progress {
                next_k: data.u8(3)? as u32 | (data.u8(4)? as u32) << 8 | (data.u8(5)? as u32) << 16,
                version: data.u8(6)?,
            }
        };
        CanContent::UpdateStatus { op, result: data.u8(1)?, state: data.u8(2)?, detail }
    } else if can_id >= ids.health_base + 16 && dlc == 8 {
        let node = ((can_id - ids.health_base) >> 4) as i64;
        let page = (can_id & 0xF) as usize;
        if cat.is_can_node(node) && page < HEALTH_PAGES && raw_data.len() < 8 {
            // The reference decoder fails the whole record here (struct.error).
            return Err(format!("health page {page}: need 8 bytes, have {}", raw_data.len()));
        }
        match (cat.is_can_node(node) && page < HEALTH_PAGES)
            .then(|| decode_health_page(page, raw_data))
        {
            Some(Ok(fields)) => CanContent::HealthPage { page, fields },
            _ => CanContent::Raw,
        }
    } else {
        CanContent::Raw
    };
    Ok(frame)
}

fn slice(b: &[u8], start: usize, end: usize) -> Vec<u8> {
    b.get(start.min(b.len())..end.min(b.len())).unwrap_or(&[]).to_vec()
}

/// A 22-byte CAN_FRAME record: `t_us u64, id u32, flags u8, dlc u8, data[8]`.
pub fn decode_can_record(cat: &Catalog, dec: &mut BusDecoder, b: &[u8]) -> DecodeResult<CanFrame> {
    let r = Bytes(b);
    let t_us = r.u64(0)?;
    let can_id = r.u32(8)?;
    let flags = r.u8(12)?;
    let dlc = r.u8(13)?;
    if dlc > 8 {
        return Err("bad dlc".into());
    }
    let data = &b[14.min(b.len())..22.min(b.len())];
    decode_can_frame(cat, dec, t_us, flags, can_id, dlc, data)
}

#[derive(Debug, Clone, PartialEq)]
pub struct SessionInfo {
    pub format_version: u16,
    pub protocol_version: u16,
    pub fw_version: u32,
    pub catalog_hash: u32,
    pub config_crc: u32,
    pub node_id: u8,
    pub reset_reason: u8,
    pub boot_count: u32,
    pub start_time_us: u64,
    pub config_text: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct OutputValue {
    pub t_us: u64,
    pub key_id: u16,
    pub key: String,
    pub unit: String,
    pub value_type: String,
    pub status: u8,
    pub bits: u32,
}

impl OutputValue {
    pub fn ok(&self) -> bool {
        self.status == 0
    }
    pub fn status_name(&self) -> String {
        OUTPUT_STATUS
            .get(self.status as usize)
            .map(|s| s.to_string())
            .unwrap_or_else(|| format!("status{}", self.status))
    }
    pub fn is_bool(&self) -> bool {
        self.value_type == TYPE_BOOL
    }
    /// The value as a number (bool as 0/1); None when unavailable.
    pub fn number(&self) -> Option<f64> {
        if !self.ok() {
            None
        } else if self.is_bool() {
            Some((self.bits != 0) as u8 as f64)
        } else {
            Some(f32::from_bits(self.bits) as f64)
        }
    }
}

/// The content of one log record.
#[derive(Debug, Clone, PartialEq)]
pub enum Record {
    Session(SessionInfo),
    Sample(Sample),
    Health(Health),
    CanFrame(CanFrame),
    Loss { dropped_records: u32, dropped_bytes: u32, t_us: u64 },
    Text(String),
    End { t_us: u64, records_written: u32 },
    Key(OutputKey),
    Value(OutputValue),
    Tick { t_us: u64, kind: u8, can_up: u8, node_timeout_ms: u16 },
    /// A record type this decoder does not know (skipped by length).
    Unknown,
    /// A record with a good CRC whose content does not decode.
    Malformed { error: String },
}

pub fn decode_output_record(
    cat: &Catalog,
    dec: &mut BusDecoder,
    rtype: u8,
    p: &[u8],
) -> DecodeResult<Record> {
    let r = Bytes(p);
    if rtype == REC_KEY {
        let key_id = r.u16(0)?;
        let vtype = r.u8(2)?;
        let unit = r.u8(3)?;
        let key = OutputKey {
            key_id,
            key: ascii_replace(&p[4..]),
            value_type: cat
                .value_types
                .get(vtype as usize)
                .cloned()
                .unwrap_or_else(|| format!("type{vtype}")),
            unit: cat.units.get(unit as usize).cloned().unwrap_or_default(),
        };
        dec.keys.insert(key_id, key.clone());
        return Ok(Record::Key(key));
    }
    let t_us = r.u64(0)?;
    let key_id = r.u16(8)?;
    let status = r.u8(10)?;
    let bits = r.u32(11)?;
    let (key, unit, value_type) = match dec.keys.get(&key_id) {
        Some(k) => (k.key.clone(), k.unit.clone(), k.value_type.clone()),
        None => (format!("key{key_id}"), String::new(), TYPE_F32.to_string()),
    };
    Ok(Record::Value(OutputValue { t_us, key_id, key, unit, value_type, status, bits }))
}

fn decode_record_content(cat: &Catalog, dec: &mut BusDecoder, rtype: u8, p: &[u8]) -> DecodeResult<Record> {
    let r = Bytes(p);
    Ok(match rtype {
        REC_SESSION => Record::Session(SessionInfo {
            format_version: r.u16(0)?,
            protocol_version: r.u16(2)?,
            fw_version: r.u32(4)?,
            catalog_hash: r.u32(8)?,
            config_crc: r.u32(12)?,
            node_id: r.u8(16)?,
            reset_reason: r.u8(17)?,
            boot_count: r.u32(20)?,
            start_time_us: r.u64(24)?,
            config_text: latin1(&p[SESSION_FIXED..]),
        }),
        REC_SAMPLE => Record::Sample(decode_sample(cat, p)?),
        REC_HEALTH => Record::Health(decode_health(p)?),
        REC_CAN_FRAME => Record::CanFrame(decode_can_record(cat, dec, p)?),
        REC_LOSS => Record::Loss { dropped_records: r.u32(0)?, dropped_bytes: r.u32(4)?, t_us: r.u64(8)? },
        REC_TEXT => Record::Text(latin1(p)),
        REC_END => Record::End { t_us: r.u64(0)?, records_written: r.u32(8)? },
        REC_KEY | REC_VALUE => decode_output_record(cat, dec, rtype, p)?,
        REC_TICK => Record::Tick {
            t_us: r.u64(0)?,
            kind: r.u8(8)?,
            can_up: r.u8(9)?,
            node_timeout_ms: r.u16(10)?,
        },
        _ => Record::Unknown,
    })
}

/// One log record's content; a record whose content does not decode comes
/// back as `Malformed` instead of ending the decode.
pub fn decode_log_record(cat: &Catalog, dec: &mut BusDecoder, rtype: u8, p: &[u8]) -> Record {
    decode_record_content(cat, dec, rtype, p).unwrap_or_else(|error| Record::Malformed { error })
}
