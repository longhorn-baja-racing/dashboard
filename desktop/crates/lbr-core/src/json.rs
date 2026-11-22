//! Records rendered as the reference decoder's JSON (`lbr_decode.py --json`),
//! so the firmware's expected-decode fixtures can be compared directly.

use serde_json::{json, Map, Value};

use crate::catalog::Catalog;
use crate::log::LogReader;
use crate::records::*;
use crate::stream::Packet;

pub fn sample(cat: &Catalog, s: &Sample) -> Value {
    let info = cat.signals.get(&s.signal);
    let mut d = json!({
        "signal": s.signal,
        "name": info.map(|i| i.name.as_str()).unwrap_or("?"),
        "source": s.source,
        "type": s.type_name(cat),
        "valid": s.valid,
        "synced": s.synced,
        "seq_inferred": s.seq_inferred,
        "seq": s.seq,
        "t_us": s.t_us,
        "value_bits": format!("{:08x}", s.bits),
    });
    let m = d.as_object_mut().unwrap();
    if !s.valid {
        m.insert("reason".into(), cat.reason_name(s.bits).into());
    } else if cat.is_event_signal(s.signal) {
        m.insert("event".into(), cat.event_name(s.bits & 0xFFFF).into());
        m.insert("event_arg".into(), (s.bits >> 16).into());
    }
    d
}

pub fn health(h: &Health) -> Value {
    let mut m = Map::new();
    m.insert("node_id".into(), h.node_id.into());
    for (k, v) in &h.fields {
        m.insert((*k).into(), (*v).into());
    }
    Value::Object(m)
}

pub fn can_frame(cat: &Catalog, f: &CanFrame) -> Value {
    let mut d = json!({
        "t_us": f.t_us, "flags": f.flags, "id": f.id, "sender": f.sender,
        "dlc": f.dlc, "data": hex(&f.data),
    });
    let m = d.as_object_mut().unwrap();
    match &f.content {
        CanContent::Raw => {}
        CanContent::Heartbeat { state, err_flags } => {
            m.insert("heartbeat".into(), json!({"state": state, "err_flags": err_flags}));
        }
        CanContent::Samples(s) => {
            m.insert("samples".into(), s.iter().map(|s| sample(cat, s)).collect());
        }
        CanContent::TimeSync { seq, epoch, ms } => {
            m.insert("time_sync".into(), json!({"seq": seq, "epoch": epoch, "ms": ms}));
        }
        CanContent::TimeFollowUp { seq, tx_us } => {
            m.insert("time_follow_up".into(), json!({"seq": seq, "tx_us": tx_us}));
        }
        CanContent::Command { code, args } => {
            m.insert("command".into(), json!({"code": code, "args": hex(args)}));
        }
        CanContent::UpdateCtrl { op, target, args } => {
            m.insert("update_ctrl".into(), json!({"op": op, "target": target, "args": hex(args)}));
        }
        CanContent::UpdateData { k_lo } => {
            m.insert("update_data".into(), json!({"k_lo": k_lo}));
        }
        CanContent::UpdateStatus { op, result, state, detail } => {
            let mut u = json!({"op": op, "result": result, "state": state});
            let um = u.as_object_mut().unwrap();
            match detail {
                UpdateStatusDetail::Info { pending, hash } => {
                    um.insert("pending".into(), (*pending).into());
                    um.insert("hash".into(), (*hash).into());
                }
                UpdateStatusDetail::Progress { next_k, version } => {
                    um.insert("next_k".into(), (*next_k).into());
                    um.insert("version".into(), (*version).into());
                }
            }
            m.insert("update_status".into(), u);
        }
        CanContent::HealthPage { page, .. } => {
            m.insert("health_page".into(), (*page).into());
        }
    }
    d
}

fn output_fields(m: &mut Map<String, Value>, r: &Record) {
    match r {
        Record::Key(k) => {
            m.insert("key_id".into(), k.key_id.into());
            m.insert("key".into(), k.key.clone().into());
            m.insert("value_type".into(), k.value_type.clone().into());
            m.insert("unit".into(), k.unit.clone().into());
        }
        Record::Value(v) => {
            m.insert("t_us".into(), v.t_us.into());
            m.insert("key_id".into(), v.key_id.into());
            m.insert("key".into(), v.key.clone().into());
            m.insert("unit".into(), v.unit.clone().into());
            m.insert("value_type".into(), v.value_type.clone().into());
            m.insert("ok".into(), v.ok().into());
            m.insert("status".into(), v.status_name().into());
            let value = match (v.ok(), v.is_bool()) {
                (false, _) => Value::Null,
                (true, true) => Value::Bool(v.bits != 0),
                (true, false) => json!(f32::from_bits(v.bits) as f64),
            };
            m.insert("value".into(), value);
        }
        _ => {}
    }
}

pub fn log_record(cat: &Catalog, offset: usize, rtype: u8, payload: &[u8], r: &Record) -> Value {
    let mut m = Map::new();
    m.insert("offset".into(), offset.into());
    if let Record::Malformed { error } = r {
        m.insert("type".into(), "MALFORMED".into());
        m.insert("record_type".into(), rtype.into());
        m.insert("error".into(), error.clone().into());
        m.insert("payload".into(), hex(payload).into());
        return Value::Object(m);
    }
    m.insert("type".into(), record_name(rtype).into());
    match r {
        Record::Session(s) => {
            for (k, v) in [
                ("format_version", json!(s.format_version)),
                ("protocol_version", json!(s.protocol_version)),
                ("fw_version", json!(s.fw_version)),
                ("catalog_hash", json!(s.catalog_hash)),
                ("config_crc", json!(s.config_crc)),
                ("node_id", json!(s.node_id)),
                ("reset_reason", json!(s.reset_reason)),
                ("boot_count", json!(s.boot_count)),
                ("start_time_us", json!(s.start_time_us)),
                ("config_text", json!(s.config_text)),
            ] {
                m.insert(k.into(), v);
            }
        }
        Record::Sample(s) => {
            m.insert("sample".into(), sample(cat, s));
        }
        Record::Health(h) => {
            m.insert("health".into(), health(h));
        }
        Record::CanFrame(f) => {
            m.insert("frame".into(), can_frame(cat, f));
        }
        Record::Loss { dropped_records, dropped_bytes, t_us } => {
            m.insert("dropped_records".into(), (*dropped_records).into());
            m.insert("dropped_bytes".into(), (*dropped_bytes).into());
            m.insert("t_us".into(), (*t_us).into());
        }
        Record::Text(t) => {
            m.insert("text".into(), t.clone().into());
        }
        Record::End { t_us, records_written } => {
            m.insert("t_us".into(), (*t_us).into());
            m.insert("records_written".into(), (*records_written).into());
        }
        Record::Key(_) | Record::Value(_) => output_fields(&mut m, r),
        Record::Tick { t_us, kind, can_up, node_timeout_ms } => {
            m.insert("t_us".into(), (*t_us).into());
            let name = TICK_KINDS
                .get(*kind as usize)
                .map(|s| s.to_string())
                .unwrap_or_else(|| format!("kind{kind}"));
            m.insert("tick".into(), name.into());
            m.insert("can_up".into(), (*can_up).into());
            m.insert("node_timeout_ms".into(), (*node_timeout_ms).into());
        }
        Record::Unknown | Record::Malformed { .. } => {}
    }
    Value::Object(m)
}

/// `decode_log` of the reference decoder.
pub fn decode_log(cat: &Catalog, data: &[u8]) -> Value {
    let mut reader = LogReader::new(data);
    let mut dec = BusDecoder::new();
    let mut records = Vec::new();
    for raw in reader.by_ref() {
        let r = decode_log_record(cat, &mut dec, raw.rtype, raw.payload);
        records.push(log_record(cat, raw.offset, raw.rtype, raw.payload, &r));
    }
    json!({
        "records": records,
        "truncated_tail": reader.truncated_tail,
        "corrupt_regions": reader.corrupt_regions,
        "skipped_bytes": reader.skipped_bytes,
    })
}

pub fn packets(cat: &Catalog, packets: &[Packet], bad_frames: u64) -> Value {
    let list: Vec<Value> = packets
        .iter()
        .map(|p| {
            let records: Vec<Value> = p
                .records
                .iter()
                .map(|pr| {
                    let mut m = Map::new();
                    m.insert("type".into(), pr.rtype.into());
                    m.insert("len".into(), pr.len.into());
                    match &pr.record {
                        Some(Record::CanFrame(f)) => {
                            m.insert("frame".into(), can_frame(cat, f));
                        }
                        Some(Record::Text(t)) => {
                            m.insert("text".into(), t.clone().into());
                        }
                        Some(r @ (Record::Key(_) | Record::Value(_))) => output_fields(&mut m, r),
                        _ => {}
                    }
                    Value::Object(m)
                })
                .collect();
            json!({
                "link": p.header.link, "source": p.header.source,
                "seq": p.header.seq, "t_us": p.header.t_us, "records": records,
            })
        })
        .collect();
    json!({"packets": list, "bad_frames": bad_frames})
}
