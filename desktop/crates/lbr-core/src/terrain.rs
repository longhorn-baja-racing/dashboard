//! A rough estimate of the terrain the car drove over, for the 3D view.
//!
//! - Path: speed (GPS, the car logic's vehicle speed, or a front wheel
//!   speed) integrated along the chassis yaw (dead reckoning; it drifts
//!   over minutes but is good over the tens of meters the view shows).
//! - Grade: the chassis pitch, low-passed so braking dive and squat mostly
//!   drop out, turns distance into elevation.
//! - Bumps: each front hub's vertical acceleration (unsprung, so it follows
//!   the ground) is double-integrated through leaky integrators, which keep
//!   bumps and drop slow drift. The front wheels see the ground first; the
//!   rears roll over the same tracks a wheelbase later.
//!
//! Every output sample sits on a chassis yaw sample time, so the channels
//! line up index for index. All of it is an estimate and is labelled so.

use crate::session::{ChannelMeta, Session};

const G: f64 = 9.80665;
/// Pitch low-pass: longer than a braking event, shorter than a hill.
const GRADE_TAU_S: f64 = 2.0;
/// Leak of the bump integrators: removes drift below roughly 0.3 Hz.
const BUMP_TAU_S: f64 = 0.4;
/// Accelerations below this are sensor noise, not ground (m/s^2); without it
/// the double integration turns noise into phantom bumps.
const BUMP_DEADBAND: f64 = 0.6;
const BUMP_LIMIT_M: f64 = 0.3;
const MAX_GAP_S: f64 = 0.5;
/// Elevation leaks back toward zero over this time: the view shows local
/// relief, and a slow pitch bias (squat while accelerating) must not build
/// into a mountain.
const ELEVATION_TAU_S: f64 = 20.0;

pub const TERRAIN_IDS: [&str; 7] = [
    "derived/terrain/x",
    "derived/terrain/y",
    "derived/terrain/z",
    "derived/terrain/heading",
    "derived/terrain/distance",
    "derived/terrain/bump_left",
    "derived/terrain/bump_right",
];

#[derive(Debug, Clone, Default)]
struct State {
    started: bool,
    last_t: i64,
    last_yaw: f64,
    heading: f64,
    x: f64,
    y: f64,
    z: f64,
    s: f64,
    v: f64,
    pitch_lp: f64,
    bump_v: [f64; 2],
    bump_p: [f64; 2],
}

#[derive(Debug, Clone)]
pub struct Terrain {
    yaw: usize,
    pitch: usize,
    /// Speed channel and its factor to m/s.
    speed: (usize, f64),
    /// Front-left and front-right hub vertical acceleration.
    hubs: [Option<usize>; 2],
    out: [usize; 7],
    next: usize,
    ptr: [usize; 4],
    st: State,
}

fn find(s: &Session, pred: impl Fn(&ChannelMeta) -> bool) -> Option<usize> {
    s.channels.iter().position(|c| c.meta.clock == "central" && pred(&c.meta))
}

/// Latest index `<= t`, moving forward from `*p`.
fn seek(ts: &[i64], p: &mut usize, t: i64) -> Option<usize> {
    while *p + 1 < ts.len() && ts[*p + 1] <= t {
        *p += 1;
    }
    (ts.get(*p).is_some_and(|&x| x <= t)).then_some(*p)
}

/// Tire radius assumed to turn a wheel speed in rpm into m/s (the catalog
/// has no wheel size); only used when there is no GPS or logic speed.
const WHEEL_RADIUS_M: f64 = 0.29;

/// The best speed signal in a session, with its factor to m/s: GPS speed,
/// then the car logic's vehicle speed, then a front (undriven, so least
/// slipping) wheel speed.
pub fn speed_channel(s: &Session) -> Option<(usize, f64)> {
    let wheel = WHEEL_RADIUS_M * std::f64::consts::TAU / 60.0;
    find(s, |m| m.name == "GPS_SPEED")
        .map(|i| (i, if s.channels[i].meta.unit == "km/h" { 1.0 / 3.6 } else { 1.0 }))
        .or_else(|| find(s, |m| m.id.ends_with("output/Vehicle/SpeedKph")).map(|i| (i, 1.0 / 3.6)))
        .or_else(|| find(s, |m| m.name == "WHEEL_SPEED_FL" && m.unit == "rpm").map(|i| (i, wheel)))
        .or_else(|| find(s, |m| m.name == "WHEEL_SPEED_FR" && m.unit == "rpm").map(|i| (i, wheel)))
}

impl Terrain {
    /// Set up when the session has chassis attitude and a speed signal.
    pub fn discover(s: &mut Session, yaw: usize, pitch: usize) -> Option<Terrain> {
        let speed = speed_channel(s)?;
        let hubs = [find(s, |m| m.name == "IMU_FL_ACCEL_Z"), find(s, |m| m.name == "IMU_FR_ACCEL_Z")];
        let what = [
            ("x", "m", "Estimated path, meters east of the start in the yaw frame (dead reckoning)"),
            ("y", "m", "Estimated path, meters left of the start in the yaw frame (dead reckoning)"),
            ("z", "m", "Estimated ground elevation from the low-passed chassis pitch"),
            ("heading", "deg", "Heading along the path (unwrapped chassis yaw)"),
            ("distance", "m", "Distance driven"),
            ("bump_left", "m", "Estimated bump height under the front-left wheel (from its hub accelerometer)"),
            ("bump_right", "m", "Estimated bump height under the front-right wheel (from its hub accelerometer)"),
        ];
        let mut out = [0usize; 7];
        for (i, (name, unit, desc)) in what.iter().enumerate() {
            out[i] = s.derived_channel(TERRAIN_IDS[i], name, unit, &format!("{desc}; a rough estimate"));
        }
        Some(Terrain { yaw, pitch, speed, hubs, out, next: 0, ptr: [0; 4], st: State::default() })
    }

    pub fn update(&mut self, s: &mut Session) {
        let mut rows: Vec<(i64, [f64; 7])> = Vec::new();
        {
            let ch = &s.channels;
            let yaw = &ch[self.yaw];
            let pitch = &ch[self.pitch];
            let speed = &ch[self.speed.0];
            let st = &mut self.st;
            for k in self.next..yaw.len() {
                let t = yaw.t_us[k];
                let y = yaw.values[k];
                let dt = if st.started { (t - st.last_t) as f64 / 1e6 } else { 0.0 };
                let dt = if dt > 0.0 && dt <= MAX_GAP_S { dt } else { 0.0 };
                st.last_t = t;
                if y.is_finite() {
                    if st.started {
                        let mut d = y - st.last_yaw;
                        if d > 180.0 {
                            d -= 360.0;
                        } else if d < -180.0 {
                            d += 360.0;
                        }
                        st.heading += d;
                    } else {
                        st.heading = y;
                    }
                    st.last_yaw = y;
                }
                st.started = true;
                if let Some(i) = seek(&speed.t_us, &mut self.ptr[0], t) {
                    let v = speed.values[i] * self.speed.1;
                    if v.is_finite() {
                        st.v = v.clamp(0.0, 60.0);
                    }
                }
                if let Some(i) = seek(&pitch.t_us, &mut self.ptr[1], t) {
                    let p = pitch.values[i];
                    if p.is_finite() && dt > 0.0 {
                        st.pitch_lp += (p - st.pitch_lp) * (dt / GRADE_TAU_S).min(1.0);
                    }
                }
                let h = st.heading.to_radians();
                st.x += st.v * h.cos() * dt;
                st.y += st.v * h.sin() * dt;
                st.s += st.v * dt;
                // Nose down (positive pitch) means going downhill.
                st.z = (st.z - st.v * dt * st.pitch_lp.to_radians().sin()) * (1.0 - dt / ELEVATION_TAU_S);
                for side in 0..2 {
                    let a = match self.hubs[side] {
                        Some(hc) => match seek(&ch[hc].t_us, &mut self.ptr[2 + side], t) {
                            Some(i) if ch[hc].values[i].is_finite() => {
                                let a = ch[hc].values[i] - G;
                                if a.abs() < BUMP_DEADBAND {
                                    0.0
                                } else {
                                    a - BUMP_DEADBAND * a.signum()
                                }
                            }
                            _ => 0.0,
                        },
                        None => 0.0,
                    };
                    let leak = 1.0 - (dt / BUMP_TAU_S).min(1.0);
                    st.bump_v[side] = (st.bump_v[side] + a * dt) * leak;
                    st.bump_p[side] = ((st.bump_p[side] + st.bump_v[side] * dt) * leak).clamp(-BUMP_LIMIT_M, BUMP_LIMIT_M);
                }
                rows.push((t, [st.x, st.y, st.z, st.heading, st.s, st.bump_p[0], st.bump_p[1]]));
            }
            self.next = yaw.len();
        }
        for (t, v) in rows {
            for (j, &o) in self.out.iter().enumerate() {
                s.push_derived(o, t, v[j]);
            }
        }
    }
}
