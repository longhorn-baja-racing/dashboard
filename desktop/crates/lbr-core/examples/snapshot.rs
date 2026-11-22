//! Export a synthetic session as JSON for the browser preview (dev aid):
//! `cargo run --release -p lbr-core --example snapshot -- OUT.json [SECONDS]`.
//! The UI's browser backend uses `window.__LBR_SNAPSHOT__` when it is set.

use std::sync::atomic::AtomicBool;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let secs: f64 = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(90.0);
    let data = lbr_core::synth::synth_log(lbr_core::Catalog::latest(), secs, 7);
    let s = lbr_core::load_log(&data, None, |_| {}, &AtomicBool::new(false)).unwrap();
    let mut out = Vec::new();
    for c in &s.channels {
        // Keep at most ~50 Hz so the file stays small.
        let step = if c.len() as f64 / secs > 60.0 { 2 } else { 1 };
        let idx: Vec<usize> = (0..c.len()).step_by(step).collect();
        let labels: Vec<String> = idx
            .iter()
            .map(|&i| {
                c.reasons
                    .get(&(i as u32))
                    .or_else(|| c.labels.get(i))
                    .map(|&l| s.string(l).to_string())
                    .unwrap_or_default()
            })
            .collect();
        out.push(serde_json::json!({
            "info": { "id": c.meta.id, "node": c.meta.node, "name": c.meta.name, "unit": c.meta.unit,
                      "kind": c.meta.kind, "description": c.meta.description, "rate_hz": c.meta.rate_hz,
                      "clock": c.meta.clock, "count": idx.len() },
            "t": idx.iter().map(|&i| c.t_us[i]).collect::<Vec<_>>(),
            "v": idx.iter().map(|&i| if c.values[i].is_nan() { serde_json::Value::Null } else { serde_json::json!(c.values[i]) }).collect::<Vec<_>>(),
            "labels": if labels.iter().any(|l| !l.is_empty()) { serde_json::json!(labels) } else { serde_json::Value::Null },
        }));
    }
    std::fs::write(&args[1], serde_json::to_string(&out).unwrap()).unwrap();
    println!("wrote {} channels", out.len());
}
