//! Write a synthetic demo log and time how fast lbr-core reads it back.
//!
//!     cargo run --release -p lbr-core --example synth -- OUT.lbrlog [SECONDS]

use std::sync::atomic::AtomicBool;
use std::time::Instant;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let out = args.get(1).map(String::as_str).unwrap_or("demo.lbrlog");
    let seconds: f64 = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(600.0);
    let t = Instant::now();
    let data = lbr_core::synth::synth_log(lbr_core::Catalog::latest(), seconds, 7);
    std::fs::write(out, &data).unwrap();
    println!("wrote {out}: {:.1} MB, {seconds} s of data, in {:.2?}", data.len() as f64 / 1e6, t.elapsed());

    let t = Instant::now();
    let s = lbr_core::load_log_file(std::path::Path::new(out), |_| {}, &AtomicBool::new(false)).unwrap();
    let dt = t.elapsed();
    let n = s.sample_count();
    println!(
        "read back: {} channels, {} samples, {} records in {:.2?} ({:.0} MB/s, {:.1} M samples/s)",
        s.channels.len(),
        n,
        s.integrity.records,
        dt,
        data.len() as f64 / 1e6 / dt.as_secs_f64(),
        n as f64 / 1e6 / dt.as_secs_f64()
    );
    let mem: usize = s.channels.iter().map(|c| c.t_us.capacity() * 8 + c.values.capacity() * 8 + c.labels.capacity() * 4).sum();
    println!("column memory: {:.0} MB ({:.1} bytes/sample)", mem as f64 / 1e6, mem as f64 / n as f64);
    println!("integrity: {:?}", s.integrity);
}
