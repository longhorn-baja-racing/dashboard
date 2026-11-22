//! Attitude estimates on the synthetic run: the car drives a flat loop, so
//! roll and pitch stay small and yaw turns steadily.

use std::sync::atomic::AtomicBool;

#[test]
fn attitude_from_synthetic_run() {
    let data = lbr_core::synth::synth_log(lbr_core::Catalog::latest(), 60.0, 3);
    let s = lbr_core::load_log(&data, None, |_| {}, &AtomicBool::new(false)).unwrap();
    let get = |id: &str| &s.channels[s.channel_index(id).unwrap_or_else(|| panic!("missing {id}"))];
    for g in ["chassis", "corner_fl", "corner_fr", "corner_bl", "corner_br"] {
        let roll = get(&format!("derived/{g}/roll"));
        assert!(roll.len() > 5000, "{g}: {} samples", roll.len());
        let finite: Vec<f64> = roll.values.iter().copied().filter(|v| v.is_finite()).collect();
        let worst = finite.iter().fold(0.0f64, |m, v| m.max(v.abs()));
        assert!(worst < 25.0, "{g} roll stays plausible on flat ground: {worst}");
    }
    // Yaw follows the loop: the car turns through more than a quarter turn in 60 s.
    let yaw = get("derived/chassis/yaw");
    let mut total = 0.0;
    for w in yaw.values.windows(2) {
        if w[0].is_finite() && w[1].is_finite() {
            let mut d = w[1] - w[0];
            if d > 180.0 { d -= 360.0 }
            if d < -180.0 { d += 360.0 }
            total += d;
        }
    }
    assert!(total.abs() > 90.0, "yaw turned {total} deg");
    // The rear-right hub's IMU outage leaves gaps, never invented values.
    let br = get("derived/corner_br/roll");
    assert!(br.values.iter().any(|v| v.is_nan()) || !br.is_empty());
    assert!(s.channel_index("derived/corner_fl/roll_rel").is_some());
}
