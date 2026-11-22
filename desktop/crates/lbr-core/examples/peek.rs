//! Print a few samples of channels from a synthetic run (debug aid).
use std::sync::atomic::AtomicBool;
fn main() {
    let ids: Vec<String> = std::env::args().skip(1).collect();
    let data = lbr_core::synth::synth_log(lbr_core::Catalog::latest(), 60.0, 3);
    let s = lbr_core::load_log(&data, None, |_| {}, &AtomicBool::new(false)).unwrap();
    for id in ids {
        let c = &s.channels[s.channel_index(&id).unwrap()];
        let step = (c.len() / 12).max(1);
        let pts: Vec<String> = (0..c.len()).step_by(step).map(|i| format!("{:.1}s={:.2}", (c.t_us[i] - 1_500_000) as f64 / 1e6, c.values[i])).collect();
        let max = c.values.iter().filter(|v| v.is_finite()).fold(0.0f64, |m, v| m.max(v.abs()));
        let at = c.values.iter().position(|v| v.abs() == max).unwrap_or(0);
        println!("{id}: max |{max:.2}| at {:.2}s\n  {}", (c.t_us[at] - 1_500_000) as f64 / 1e6, pts.join(" "));
    }
}
