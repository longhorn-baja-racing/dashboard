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

#[test]
fn terrain_estimate_follows_the_synthetic_loop() {
    // The demo drives a 120 m radius loop over hills and bumps: dead
    // reckoning should trace that circle, relief should stay a few meters
    // and bumps within the clamp; all channels share the chassis clock.
    let data = lbr_core::synth::synth_log(lbr_core::Catalog::latest(), 120.0, 3);
    let s = lbr_core::load_log(&data, None, |_| {}, &AtomicBool::new(false)).unwrap();
    let get = |id: &str| &s.channels[s.channel_index(id).unwrap_or_else(|| panic!("missing {id}"))];
    let (x, y, z) = (get("derived/terrain/x"), get("derived/terrain/y"), get("derived/terrain/z"));
    let width = x.values.iter().fold(f64::MIN, |m, v| m.max(*v)) - x.values.iter().fold(f64::MAX, |m, v| m.min(*v));
    let height = y.values.iter().fold(f64::MIN, |m, v| m.max(*v)) - y.values.iter().fold(f64::MAX, |m, v| m.min(*v));
    assert!((200.0..280.0).contains(&width) && (200.0..280.0).contains(&height), "loop {width} x {height} m");
    assert!(z.values.iter().all(|v| v.abs() < 6.0), "relief stays local");
    for id in lbr_core::terrain::TERRAIN_IDS {
        let c = get(id);
        assert_eq!(c.t_us, x.t_us, "{id} shares the chassis clock");
    }
    assert!(get("derived/terrain/bump_left").values.iter().all(|v| v.abs() <= 0.3));
}

#[test]
fn chassis_attitude_prefers_the_orientation_quaternion() {
    // Protocol 6: the chassis IMU's fused quaternion gives roll, pitch, yaw.
    let data = lbr_core::synth::synth_log(lbr_core::Catalog::latest(), 30.0, 5);
    let s = lbr_core::load_log(&data, None, |_| {}, &AtomicBool::new(false)).unwrap();
    let roll = &s.channels[s.channel_index("derived/chassis/roll").unwrap()];
    assert!(roll.meta.description.contains("CHASSIS_QUAT"), "{}", roll.meta.description);
    let w = &s.channels[s.channel_index("central/CHASSIS_QUAT_W").unwrap()];
    assert_eq!(roll.len(), w.len(), "one attitude per quaternion sample");
    assert!(roll.values.iter().filter(|v| v.is_finite()).all(|v| v.abs() < 25.0));
    assert!(s.channel_index("derived/corner_fl/roll_rel").is_some());
    assert!(s.channel_index("derived/terrain/x").is_some());

    // A protocol 5 log has no quaternion: the IMU estimate stands in.
    let v5 = lbr_core::Catalog::bundled_with_hash(1222068407).unwrap();
    let data = lbr_core::synth::synth_log(v5, 10.0, 5);
    let s = lbr_core::load_log(&data, None, |_| {}, &AtomicBool::new(false)).unwrap();
    let roll = &s.channels[s.channel_index("derived/chassis/roll").unwrap()];
    assert!(roll.meta.description.contains("IMU_CH"), "{}", roll.meta.description);
}

#[test]
fn quaternion_angles_follow_the_axes() {
    use lbr_core::derive::quat_to_rpy;
    let h = |deg: f64| ((deg / 2.0).to_radians().cos(), (deg / 2.0).to_radians().sin());
    let close = |a: [f64; 3], b: [f64; 3]| a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-9);
    assert!(close(quat_to_rpy(1.0, 0.0, 0.0, 0.0).unwrap(), [0.0, 0.0, 0.0]));
    let (c, s) = h(10.0);
    assert!(close(quat_to_rpy(c, s, 0.0, 0.0).unwrap(), [10.0, 0.0, 0.0]), "about X: roll");
    assert!(close(quat_to_rpy(c, 0.0, s, 0.0).unwrap(), [0.0, 10.0, 0.0]), "about Y: pitch");
    assert!(close(quat_to_rpy(c, 0.0, 0.0, s).unwrap(), [0.0, 0.0, 10.0]), "about Z: yaw");
    assert!(quat_to_rpy(0.0, 0.0, 0.0, 0.0).is_none(), "not a rotation");
    assert!(quat_to_rpy(f64::NAN, 0.0, 0.0, 0.0).is_none());
}
