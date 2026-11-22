//! Percentiles of the terrain estimate on a synthetic run (dev aid).
use std::sync::atomic::AtomicBool;
fn main() {
    let data = lbr_core::synth::synth_log(lbr_core::Catalog::latest(), 120.0, 3);
    let s = lbr_core::load_log(&data, None, |_| {}, &AtomicBool::new(false)).unwrap();
    for id in lbr_core::terrain::TERRAIN_IDS {
        let c = &s.channels[s.channel_index(id).unwrap()];
        let mut v: Vec<f64> = c.values.iter().copied().filter(|x| x.is_finite()).collect();
        v.sort_by(|a, b| a.partial_cmp(b).unwrap());
        let p = |q: f64| v[((v.len() - 1) as f64 * q) as usize];
        println!("{id:30} n={} p1={:.3} p50={:.3} p99={:.3}", v.len(), p(0.01), p(0.5), p(0.99));
    }
}
