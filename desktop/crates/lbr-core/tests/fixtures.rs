//! The firmware's golden fixtures, decoded and compared with the firmware's
//! expected decodes, as `lbr_decode.py --selftest` does. The fixtures are
//! copied byte for byte from longhorn-baja-racing/firmware
//! `dev/tests/fixtures/` (see `fixtures/README.md`).

use std::path::PathBuf;
use std::sync::atomic::AtomicBool;

use lbr_core::catalog::Catalog;
use lbr_core::records::{decode_can_record, decode_health, decode_sample, BusDecoder};
use lbr_core::session::ChannelKind;
use lbr_core::{csv, json, stream};
use serde_json::{json, Value};

/// The current firmware fixtures (protocol 6).
const V: &str = "v6";

fn dir(version: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(version)
}

/// A fixture file; binary fixtures are kept as hex text (`NAME.hex`).
fn read(version: &str, name: &str) -> Vec<u8> {
    let path = dir(version).join(name);
    if path.exists() {
        return std::fs::read(path).unwrap();
    }
    let hex = std::fs::read_to_string(dir(version).join(format!("{name}.hex"))).unwrap();
    let digits: Vec<u8> = hex.bytes().filter(|b| b.is_ascii_hexdigit()).collect();
    digits
        .chunks(2)
        .map(|p| u8::from_str_radix(std::str::from_utf8(p).unwrap(), 16).unwrap())
        .collect()
}

fn expect(version: &str, name: &str) -> Value {
    serde_json::from_slice(&read(version, name)).unwrap()
}

fn catalog(version: &str) -> Catalog {
    Catalog::from_file(&dir(version).join("catalog.json")).unwrap()
}

#[track_caller]
fn assert_json_eq(got: &Value, want: &Value) {
    if got != want {
        let g = serde_json::to_string_pretty(got).unwrap();
        let w = serde_json::to_string_pretty(want).unwrap();
        for (i, (a, b)) in g.lines().zip(w.lines()).enumerate() {
            if a != b {
                panic!("first difference at line {i}:\n got: {a}\nwant: {b}");
            }
        }
        panic!("lengths differ: got {} lines, want {}", g.lines().count(), w.lines().count());
    }
}

#[test]
fn catalog_hash_matches_content() {
    let cat = catalog(V);
    assert_eq!(cat.computed_hash(), cat.catalog_hash);
    for c in Catalog::bundled() {
        assert_eq!(c.computed_hash(), c.catalog_hash, "bundled catalog {}", c.catalog_hash);
    }
}

#[test]
fn latest_bundled_catalog_is_the_fixtures_catalog() {
    let latest = Catalog::latest();
    assert_eq!(latest.catalog_hash, catalog(V).catalog_hash);
    assert_eq!(latest.protocol_version, 6);
}

#[test]
fn protocol_5_logs_still_open() {
    // A log written before the 2027 layout opens with its bundled catalog
    // and exports exactly what that firmware's decoder wrote.
    let data = read("v5", "session.lbr");
    let s = lbr_core::load_log(&data, None, |_| {}, &AtomicBool::new(false)).unwrap();
    assert_eq!(s.catalog.catalog_hash, 1222068407);
    assert!(s.integrity.catalog_checked);
    let cat = catalog("v5");
    assert_json_eq(&json::decode_log(&cat, &data), &expect("v5", "session.json"));
    let want = String::from_utf8(read("v5", "session.csv")).unwrap();
    assert_eq!(csv::export_csv(&cat, &data).unwrap(), want);
    let mut dec = BusDecoder::new();
    let frames: Vec<Value> = read("v5", "can_capture.bin")
        .chunks(22)
        .map(|c| json::can_frame(&cat, &decode_can_record(&cat, &mut dec, c).unwrap()))
        .collect();
    assert_json_eq(&json!({"record_size": 22, "frames": frames}), &expect("v5", "can_capture.json"));
}

#[test]
fn samples() {
    let cat = catalog(V);
    let data = read(V, "samples.bin");
    let samples: Vec<Value> =
        data.chunks(20).map(|c| json::sample(&cat, &decode_sample(&cat, c).unwrap())).collect();
    assert_json_eq(&json!({"record_size": 20, "samples": samples}), &expect(V, "samples.json"));
}

#[test]
fn health() {
    let h = decode_health(&read(V, "health.bin")).unwrap();
    assert_json_eq(&json!({"record_size": 97, "health": json::health(&h)}), &expect(V, "health.json"));
}

#[test]
fn can_capture() {
    let cat = catalog(V);
    let mut dec = BusDecoder::new();
    let frames: Vec<Value> = read(V, "can_capture.bin")
        .chunks(22)
        .map(|c| json::can_frame(&cat, &decode_can_record(&cat, &mut dec, c).unwrap()))
        .collect();
    assert_json_eq(&json!({"record_size": 22, "frames": frames}), &expect(V, "can_capture.json"));
}

#[test]
fn session_log() {
    let cat = catalog(V);
    assert_json_eq(&json::decode_log(&cat, &read(V, "session.lbr")), &expect(V, "session.json"));
}

#[test]
fn usb_stream() {
    let cat = catalog(V);
    let (packets, bad) = stream::decode_stream(&cat, &read(V, "stream_usb.bin"));
    assert_json_eq(&json::packets(&cat, &packets, bad), &expect(V, "stream_usb.json"));
}

#[test]
fn usb_stream_incremental_matches_whole() {
    // Byte-at-a-time feeding (as a serial port delivers) gives the same packets.
    let cat = catalog(V);
    let data = read(V, "stream_usb.bin");
    let (whole, bad) = stream::decode_stream(&cat, &data);
    let mut s = stream::StreamDecoder::new();
    let mut got = Vec::new();
    for b in data.chunks(1) {
        got.extend(s.push_bytes(&cat, b));
    }
    assert_eq!(got.len(), whole.len());
    assert_eq!(s.stats.rejected_frames, bad);
    assert_json_eq(&json::packets(&cat, &got, bad), &json::packets(&cat, &whole, bad));
}

#[test]
fn csv_export_is_byte_exact() {
    let cat = catalog(V);
    let got = csv::export_csv(&cat, &read(V, "session.lbr")).unwrap();
    let want = String::from_utf8(read(V, "session.csv")).unwrap();
    for (i, (a, b)) in got.lines().zip(want.lines()).enumerate() {
        assert_eq!(a, b, "line {}", i + 1);
    }
    assert_eq!(got, want);
}

#[test]
fn csv_export_refuses_wrong_catalog() {
    let v5 = Catalog::bundled_with_hash(1222068407).unwrap();
    let err = csv::export_csv(&v5, &read(V, "session.lbr")).unwrap_err();
    assert!(matches!(err, lbr_core::Error::CatalogMismatch { .. }));
}

#[test]
fn session_store_from_log() {
    let data = read(V, "session.lbr");
    let s = lbr_core::load_log(&data, None, |_| {}, &AtomicBool::new(false)).unwrap();
    assert_eq!(s.catalog.catalog_hash, 2463738625);
    assert_eq!(s.catalog.protocol_version, 6);
    assert!(s.integrity.catalog_checked);
    assert_eq!(s.integrity.truncated_tail, 9);
    assert_eq!(s.integrity.dropped_records, 5);
    let meta = s.meta.as_ref().unwrap();
    assert_eq!(meta.logger, "central");
    assert_eq!(meta.config[0], ("node".into(), "central".into()));
    // Every sample row of the reference CSV is in the store, value for value.
    let csv_text = String::from_utf8(read(V, "session.csv")).unwrap();
    let mut checked = 0;
    for line in csv_text.lines().skip(1) {
        let cols: Vec<&str> = line.split(',').collect();
        if cols[1] != "sample" {
            continue;
        }
        let id = if cols[7] == "1" { format!("{}/{}", cols[2], cols[3]) } else { format!("{}/{}@node-clock", cols[2], cols[3]) };
        let ch = &s.channels[s.channel_index(&id).unwrap_or_else(|| panic!("no channel {id}"))];
        let t_us: i64 = {
            let (a, b) = cols[0].split_once('.').unwrap();
            a.parse::<i64>().unwrap() * 1_000_000 + b.parse::<i64>().unwrap()
        };
        let k = ch.t_us.iter().position(|&t| t == t_us).unwrap_or_else(|| panic!("{id} at {t_us}"));
        if cols[4].is_empty() {
            assert!(ch.values[k].is_nan(), "{id} unavailable stays missing");
            assert_eq!(s.string(ch.reasons[&(k as u32)]), cols[6]);
        } else {
            let want: f64 = cols[4].parse().unwrap();
            assert!((ch.values[k] - want).abs() <= want.abs() * 1e-6, "{id}: {} vs {want}", ch.values[k]);
        }
        checked += 1;
    }
    assert!(checked >= 10, "checked {checked} samples");
    // Events keep their label and argument.
    let ev = s.channels.iter().find(|c| c.meta.kind == ChannelKind::Event);
    if let Some(ev) = ev {
        assert_eq!(ev.labels.len(), ev.len());
    }
}

#[test]
fn damaged_logs_are_recovered() {
    let data = read(V, "session.lbr");
    // Garbage in the middle: skipped and counted, later records still read.
    let mut bad = data.clone();
    for b in &mut bad[120..140] {
        *b ^= 0x5A;
    }
    let s = lbr_core::load_log(&bad, None, |_| {}, &AtomicBool::new(false)).unwrap();
    assert!(s.integrity.corrupt_regions >= 1);
    assert!(s.integrity.skipped_bytes > 0);
    assert!(s.sample_count() > 0);
    // Not a log at all.
    let err = lbr_core::load_log(b"hello world, not a log", None, |_| {}, &AtomicBool::new(false));
    assert!(err.is_err());
    // Every truncation point is handled without panicking.
    for cut in 0..data.len() {
        let _ = lbr_core::load_log(&data[..cut], None, |_| {}, &AtomicBool::new(false));
    }
}

/// Drop the free-text `error` of MALFORMED records (the wording is the
/// decoder's own); everything else must match.
fn without_errors(mut v: Value) -> Value {
    for r in v["records"].as_array_mut().unwrap() {
        if r["type"] == "MALFORMED" {
            r.as_object_mut().unwrap().remove("error");
        }
    }
    v
}

#[test]
fn extended_log_matches_reference_decoder() {
    // Outputs, ticks, unknown and malformed records, garbage, time sync,
    // command, update and raw frames; expected files from lbr_decode.py
    // (tools/make_extended_fixture.py).
    let cat = catalog(V);
    let data = read(V, "extended.lbr");
    assert_json_eq(
        &without_errors(json::decode_log(&cat, &data)),
        &without_errors(expect(V, "extended.json")),
    );
    let got = csv::export_csv(&cat, &data).unwrap();
    let want = String::from_utf8(read(V, "extended.csv")).unwrap();
    for (i, (a, b)) in got.lines().zip(want.lines()).enumerate() {
        assert_eq!(a, b, "line {}", i + 1);
    }
    assert_eq!(got, want);

    let s = lbr_core::load_log(&data, None, |_| {}, &AtomicBool::new(false)).unwrap();
    let ratio = &s.channels[s.channel_index("central/output/CVT/Ratio").unwrap()];
    assert_eq!(ratio.values[0], 2.75);
    assert!(ratio.values[1].is_nan());
    assert_eq!(s.string(ratio.reasons[&1]), "STALE");
    assert_eq!(s.integrity.malformed_records, 2);
    assert_eq!(s.integrity.unknown_records, 1);
    assert_eq!(s.integrity.tick_records, 3);
    assert_eq!(s.integrity.corrupt_regions, 1);
    assert!(s.integrity.end_record);
}

#[test]
fn stream_sequences_are_tracked_per_sender() {
    // Two senders interleaved on one UDP port must not look like loss.
    let cat = catalog(V);
    let pkt = |source: u8, seq: u32| lbr_core::synth::packet(4, source, seq, 5_000_000 + seq as u64 * 1000, &[]);
    let mut s = stream::StreamDecoder::new();
    for seq in 0..5 {
        assert!(s.push_datagram(&cat, &pkt(6, seq)).is_some());
        assert!(s.push_datagram(&cat, &pkt(11, 100 + seq)).is_some());
    }
    assert_eq!(s.stats.lost_packets, 0);
    // Reordered: 1,2,4,3,5,6 loses nothing and keeps every packet's data.
    let mut s = stream::StreamDecoder::new();
    for seq in [1, 2, 4, 3, 5, 6] {
        assert!(s.push_datagram(&cat, &pkt(6, seq)).is_some(), "seq {seq} delivered");
    }
    assert_eq!((s.stats.lost_packets, s.stats.duplicate_packets), (0, 0));
    // A repeat is dropped; a hole is lost once it leaves the window.
    assert!(s.push_datagram(&cat, &pkt(6, 6)).is_none());
    assert_eq!(s.stats.duplicate_packets, 1);
    assert!(s.push_datagram(&cat, &pkt(6, 8)).is_some()); // 7 missing
    assert_eq!(s.stats.lost_packets, 0);
    assert!(s.push_datagram(&cat, &pkt(6, 8 + stream::REORDER_WINDOW + 1)).is_some());
    assert!(s.stats.lost_packets >= 1);
    // A reboot: the count and the clock both start again.
    let before = s.stats.restarts;
    assert!(s.push_datagram(&cat, &lbr_core::synth::packet(4, 6, 1, 200_000, &[])).is_some());
    assert_eq!(s.stats.restarts, before + 1);
}

#[test]
fn byte_stream_gaps_are_losses_at_once() {
    let cat = catalog(V);
    let frame = |seq: u32| lbr_core::synth::stream_frame(&lbr_core::synth::packet(1, 6, seq, 1_000_000 + seq as u64, &[]));
    let mut s = stream::StreamDecoder::new();
    let mut bytes = Vec::new();
    for seq in [0, 1, 4] {
        bytes.extend(frame(seq));
    }
    assert_eq!(s.push_bytes(&cat, &bytes).len(), 3);
    assert_eq!(s.stats.lost_packets, 2);
}
