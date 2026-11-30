//! Derived signals computed from raw channels: the attitude (roll, pitch,
//! yaw) of every IMU, and each wheel hub's tilt relative to the chassis.
//!
//! When the session has the chassis orientation quaternion
//! (`CHASSIS_QUAT_W/X/Y/Z`, the chassis IMU's own sensor fusion), the chassis
//! roll, pitch and yaw come from it; otherwise they are estimated from the
//! chassis IMU like every hub.
//!
//! IMU sets are found by the catalog's naming (`IMU_<TAG>_ACCEL_X` ...
//! `IMU_<TAG>_GYRO_Z`), so a new IMU in the catalog gets attitude for free.
//! Each set runs a complementary filter: the gyro integrates angle, and the
//! gravity direction from the accelerometer pulls roll and pitch back with a
//! time constant of `TAU_S`. Yaw is integrated gyro only, so it drifts.
//!
//! Axes are taken as sensor X forward, Y left, Z up (ISO 8855). The firmware
//! reports sensor-frame values and leaves mounting transforms to session
//! metadata, which is not defined yet; until it is, a sensor mounted another
//! way gives wrong angles here. Derived signals are labelled as estimates.

use std::collections::HashMap;

use crate::session::{ChannelKind, Session};

const TAU_S: f64 = 1.0;
const G: f64 = 9.80665;
/// Low-pass of the accelerometer before it is used as the gravity reference.
const ACC_TAU_S: f64 = 0.2;
/// A gap longer than this restarts a filter from the accelerometer.
const MAX_GAP_S: f64 = 0.5;

#[derive(Debug, Clone, Default)]
struct Filter {
    ready: bool,
    /// Low-passed accelerometer (the gravity reference): bumps average out.
    acc: [f64; 3],
    roll: f64,
    pitch: f64,
    yaw: f64,
    last_t: i64,
}

#[derive(Debug, Clone)]
struct ImuSet {
    /// `chassis`, `corner_fl`, ...: the derived group name.
    group: String,
    accel: [usize; 3],
    gyro: [usize; 3],
    out: [usize; 3],
    /// Next gyro-X sample to process.
    next: usize,
    /// Read positions in the other five inputs.
    ptr: [usize; 5],
    filter: Filter,
    is_chassis: bool,
    /// A chassis estimate replaced by the orientation quaternion.
    suppressed: bool,
}

/// Chassis attitude from the orientation quaternion (sensor frame to the
/// IMU's world frame, Z up).
#[derive(Debug, Clone)]
struct Quat {
    /// Channels of W, X, Y, Z.
    q: [usize; 4],
    out: [usize; 3],
    /// Next W sample to process.
    next: usize,
    /// Read positions in X, Y, Z.
    ptr: [usize; 3],
    /// Outputs already written up to this time (by an IMU estimate that ran
    /// before the quaternion appeared): later samples only.
    after: i64,
}

/// Roll (right side down +), pitch (nose down +) and yaw (left +), degrees,
/// of a sensor-to-world quaternion; `None` if it is not near unit length.
pub fn quat_to_rpy(w: f64, x: f64, y: f64, z: f64) -> Option<[f64; 3]> {
    let n = (w * w + x * x + y * y + z * z).sqrt();
    if !n.is_finite() || !(0.5..1.5).contains(&n) {
        return None;
    }
    let (w, x, y, z) = (w / n, x / n, y / n, z / n);
    let roll = (2.0 * (w * x + y * z)).atan2(1.0 - 2.0 * (x * x + y * y));
    let pitch = (2.0 * (w * y - z * x)).clamp(-1.0, 1.0).asin();
    let yaw = (2.0 * (w * z + x * y)).atan2(1.0 - 2.0 * (y * y + z * z));
    Some([roll.to_degrees(), pitch.to_degrees(), yaw.to_degrees()])
}

#[derive(Debug, Clone)]
struct Relative {
    hub: usize,
    out: [usize; 2],
    next: usize,
    ptr: usize,
}

/// IMU tag -> (node, channel indices of accel X/Y/Z and gyro X/Y/Z).
type ImuInputs = HashMap<String, (String, [Option<usize>; 6])>;

/// Speed for compensating the chassis accelerometer: (channel, factor to m/s).
#[derive(Debug, Clone, Default)]
struct Speed {
    channel: Option<(usize, f64)>,
    ptr: usize,
    v: f64,
    dvdt: f64,
    last: Option<(i64, f64)>,
}

#[derive(Debug, Clone, Default)]
pub struct Deriver {
    speed: Speed,
    sets: Vec<ImuSet>,
    quat: Option<Quat>,
    relative: Vec<Relative>,
    terrain: Option<crate::terrain::Terrain>,
    seen_channels: usize,
}

fn wrap_deg(a: f64) -> f64 {
    let mut a = (a + 180.0) % 360.0;
    if a < 0.0 {
        a += 360.0;
    }
    a - 180.0
}

/// Latest index `<= t`, moving forward from `*p`.
fn seek(ts: &[i64], p: &mut usize, t: i64) -> Option<usize> {
    while *p + 1 < ts.len() && ts[*p + 1] <= t {
        *p += 1;
    }
    (ts.get(*p).is_some_and(|&x| x <= t)).then_some(*p)
}

impl Deriver {
    fn discover(&mut self, s: &mut Session) {
        if s.channels.len() == self.seen_channels {
            return;
        }
        self.discover_quat(s);
        self.discover_imus(s);
        if self.speed.channel.is_none() {
            self.speed.channel = crate::terrain::speed_channel(s);
        }
        // Terrain needs chassis attitude and a speed; a live session may
        // bring the speed later, so look again whenever channels appear.
        if self.terrain.is_none() {
            if let Some(out) = self.chassis_out() {
                self.terrain = crate::terrain::Terrain::discover(s, out[2], out[1]);
            }
        }
        self.seen_channels = s.channels.len();
    }

    /// The chassis roll, pitch and yaw channels, from either source.
    fn chassis_out(&self) -> Option<[usize; 3]> {
        self.quat.as_ref().map(|q| q.out).or_else(|| self.sets.iter().find(|x| x.is_chassis).map(|x| x.out))
    }

    fn discover_quat(&mut self, s: &mut Session) {
        if self.quat.is_some() {
            return;
        }
        let mut q = [None; 4];
        for (i, c) in s.channels.iter().enumerate() {
            if c.meta.clock != "central" || c.meta.node == "derived" {
                continue;
            }
            if let Some(k) = ["CHASSIS_QUAT_W", "CHASSIS_QUAT_X", "CHASSIS_QUAT_Y", "CHASSIS_QUAT_Z"].iter().position(|n| *n == c.meta.name) {
                q[k] = Some(i);
            }
        }
        let [Some(w), Some(x), Some(y), Some(z)] = q else { return };
        let what = "from the chassis orientation quaternion (CHASSIS_QUAT_*, the IMU's sensor fusion)";
        let out = [
            s.derived_channel("derived/chassis/roll", "roll", "deg", &format!("Chassis roll (positive: right side down), {what}")),
            s.derived_channel("derived/chassis/pitch", "pitch", "deg", &format!("Chassis pitch (positive: nose down), {what}")),
            s.derived_channel("derived/chassis/yaw", "yaw", "deg", &format!("Chassis yaw (positive: left), {what}")),
        ];
        // A live session may have run the IMU estimate first: it stops here,
        // and the quaternion continues after its last sample.
        let after = s.channels[out[0]].t_us.last().copied().unwrap_or(i64::MIN);
        for x in self.sets.iter_mut().filter(|x| x.is_chassis) {
            x.suppressed = true;
        }
        self.quat = Some(Quat { q: [w, x, y, z], out, next: 0, ptr: [0; 3], after });
    }

    fn discover_imus(&mut self, s: &mut Session) {
        // tag -> (node, [ax, ay, az, gx, gy, gz])
        let mut found: ImuInputs = HashMap::new();
        for (i, c) in s.channels.iter().enumerate() {
            if c.meta.clock != "central" || !c.meta.name.starts_with("IMU_") || c.meta.node == "derived" {
                continue;
            }
            let rest = &c.meta.name[4..];
            let Some((tag, kind)) = rest.split_once('_') else { continue };
            let slot = match kind {
                "ACCEL_X" => 0,
                "ACCEL_Y" => 1,
                "ACCEL_Z" => 2,
                "GYRO_X" => 3,
                "GYRO_Y" => 4,
                "GYRO_Z" => 5,
                _ => continue,
            };
            let e = found.entry(tag.to_string()).or_insert_with(|| (c.meta.node.clone(), [None; 6]));
            e.1[slot] = Some(i);
        }
        let mut tags: Vec<_> = found.into_iter().collect();
        tags.sort_by(|a, b| a.0.cmp(&b.0));
        for (tag, (node, idx)) in tags {
            let Some(idx) = idx.iter().copied().collect::<Option<Vec<usize>>>() else { continue };
            let is_chassis = tag == "CH" || tag == "CHASSIS";
            if is_chassis && self.quat.is_some() {
                continue;
            }
            let group = if is_chassis { "chassis".to_string() } else { node.clone() };
            if self.sets.iter().any(|x| x.group == group) {
                continue;
            }
            let what = if is_chassis { "chassis".to_string() } else { format!("{node} hub") };
            let out = [
                s.derived_channel(&format!("derived/{group}/roll"), "roll", "deg", &format!("Estimated {what} roll (positive: right side down), from IMU_{tag}")),
                s.derived_channel(&format!("derived/{group}/pitch"), "pitch", "deg", &format!("Estimated {what} pitch (positive: nose down), from IMU_{tag}")),
                s.derived_channel(&format!("derived/{group}/yaw"), "yaw", "deg", &format!("Integrated {what} yaw rate from IMU_{tag} (drifts; relative only)")),
            ];
            self.sets.push(ImuSet {
                group,
                accel: [idx[0], idx[1], idx[2]],
                gyro: [idx[3], idx[4], idx[5]],
                out,
                next: 0,
                ptr: [0; 5],
                filter: Filter::default(),
                is_chassis,
                suppressed: false,
            });
        }
        if self.chassis_out().is_some() {
            for h in 0..self.sets.len() {
                if self.sets[h].is_chassis || self.relative.iter().any(|r| r.hub == h) {
                    continue;
                }
                let g = self.sets[h].group.clone();
                let out = [
                    s.derived_channel(&format!("derived/{g}/roll_rel"), "roll_rel", "deg", &format!("Estimated {g} hub roll relative to the chassis (suspension articulation)")),
                    s.derived_channel(&format!("derived/{g}/pitch_rel"), "pitch_rel", "deg", &format!("Estimated {g} hub pitch relative to the chassis")),
                ];
                self.relative.push(Relative { hub: h, out, next: 0, ptr: 0 });
            }
        }
    }

    /// Process every input sample added since the last call.
    pub fn update(&mut self, s: &mut Session) {
        self.discover(s);
        if let Some(q) = self.quat.as_mut() {
            let mut out: Vec<(i64, [f64; 3])> = Vec::new();
            {
                let ch = &s.channels;
                let w = &ch[q.q[0]];
                for k in q.next..w.len() {
                    let t = w.t_us[k];
                    if t <= q.after {
                        continue;
                    }
                    let mut v = [w.values[k], f64::NAN, f64::NAN, f64::NAN];
                    for j in 0..3 {
                        let c = &ch[q.q[j + 1]];
                        // The four fields share one frame, so one time.
                        if let Some(i) = seek(&c.t_us, &mut q.ptr[j], t) {
                            if c.t_us[i] == t {
                                v[j + 1] = c.values[i];
                            }
                        }
                    }
                    out.push((t, quat_to_rpy(v[0], v[1], v[2], v[3]).unwrap_or([f64::NAN; 3])));
                }
                q.next = w.len();
            }
            for (t, v) in out {
                for (j, &o) in q.out.iter().enumerate() {
                    s.push_derived(o, t, v[j]);
                }
            }
        }
        let chassis_out = self.chassis_out();
        let speed = &mut self.speed;
        for set in self.sets.iter_mut().filter(|x| !x.suppressed) {
            let mut out: Vec<(i64, [f64; 3])> = Vec::new();
            {
                let ch = &s.channels;
                let gx = &ch[set.gyro[0]];
                let inputs = [set.gyro[1], set.gyro[2], set.accel[0], set.accel[1], set.accel[2]];
                for k in set.next..gx.len() {
                    let t = gx.t_us[k];
                    let mut v = [gx.values[k], 0.0, 0.0, 0.0, 0.0, 0.0];
                    for (j, &ci) in inputs.iter().enumerate() {
                        v[j + 1] = match seek(&ch[ci].t_us, &mut set.ptr[j], t) {
                            Some(i) => ch[ci].values[i],
                            None => f64::NAN,
                        };
                    }
                    let [gxv, gyv, gzv, mut rax, mut ray, raz] = v;
                    // Chassis: remove the car's own acceleration (speeding up,
                    // cornering) so only gravity tilts the reference.
                    if set.is_chassis {
                        if let Some((sc, factor)) = speed.channel {
                            if let Some(i) = seek(&ch[sc].t_us, &mut speed.ptr, t) {
                                let sv = ch[sc].values[i] * factor;
                                if sv.is_finite() {
                                    if let Some((lt, lv)) = speed.last {
                                        let span = (ch[sc].t_us[i] - lt) as f64 / 1e6;
                                        if span > 0.0 && span < 1.0 {
                                            let raw = (sv - lv) / span;
                                            speed.dvdt += (raw - speed.dvdt) * 0.3;
                                        }
                                    }
                                    if speed.last.is_none_or(|(lt, _)| ch[sc].t_us[i] != lt) {
                                        speed.last = Some((ch[sc].t_us[i], sv));
                                    }
                                    speed.v = sv;
                                }
                            }
                            if !gzv.is_nan() {
                                rax -= speed.dvdt;
                                ray -= speed.v * gzv;
                            }
                        }
                    }
                    let f = &mut set.filter;
                    // Gravity reference: the accelerometer low-passed, so
                    // wheel impacts (large on unsprung hubs) average out.
                    let raw_ok = !(rax.is_nan() || ray.is_nan() || raz.is_nan());
                    if raw_ok {
                        let step = (t - f.last_t) as f64 / 1e6;
                        let k = if f.ready && step > 0.0 && step <= MAX_GAP_S { (step / ACC_TAU_S).min(1.0) } else { 1.0 };
                        for (i, x) in [rax, ray, raz].into_iter().enumerate() {
                            f.acc[i] += (x - f.acc[i]) * k;
                        }
                    }
                    let (ax, ay, az) = if raw_ok { (f.acc[0], f.acc[1], f.acc[2]) } else { (f64::NAN, f64::NAN, f64::NAN) };
                    if gxv.is_nan() || gyv.is_nan() || gzv.is_nan() {
                        f.ready = false;
                        out.push((t, [f64::NAN; 3]));
                        continue;
                    }
                    // Trust the accelerometer's gravity direction only near 1 g:
                    // during impacts and hard maneuvers the gyro carries the angle.
                    let norm = (ax * ax + ay * ay + az * az).sqrt();
                    let acc_ok = !(ax.is_nan() || ay.is_nan() || az.is_nan()) && (norm - G).abs() < 0.25 * G;
                    let dt = (t - f.last_t) as f64 / 1e6;
                    if !f.ready || dt <= 0.0 || dt > MAX_GAP_S {
                        if !acc_ok {
                            out.push((t, [f64::NAN; 3]));
                            continue;
                        }
                        f.roll = ay.atan2(az).to_degrees();
                        f.pitch = (-ax).atan2((ay * ay + az * az).sqrt()).to_degrees();
                        if !f.ready {
                            f.yaw = 0.0;
                        }
                        f.ready = true;
                    } else {
                        let a = TAU_S / (TAU_S + dt);
                        let r = f.roll + gxv.to_degrees() * dt;
                        let p = f.pitch + gyv.to_degrees() * dt;
                        if acc_ok {
                            let ra = ay.atan2(az).to_degrees();
                            let pa = (-ax).atan2((ay * ay + az * az).sqrt()).to_degrees();
                            f.roll = a * r + (1.0 - a) * ra;
                            f.pitch = a * p + (1.0 - a) * pa;
                        } else {
                            f.roll = r;
                            f.pitch = p;
                        }
                        f.yaw = wrap_deg(f.yaw + gzv.to_degrees() * dt);
                    }
                    f.last_t = t;
                    // Report roll positive right-side-down and pitch positive
                    // nose-down, as the UI draws them.
                    out.push((t, [f.roll, f.pitch, f.yaw]));
                }
                set.next = gx.len();
            }
            for (t, v) in out {
                for (j, &o) in set.out.iter().enumerate() {
                    s.push_derived(o, t, v[j]);
                }
            }
        }
        let Some(chassis_out) = chassis_out else { return };
        if let Some(terrain) = self.terrain.as_mut() {
            terrain.update(s);
        }
        for rel in &mut self.relative {
            let hub_out = self.sets[rel.hub].out;
            let mut out: Vec<(i64, f64, f64)> = Vec::new();
            {
                let hr = &s.channels[hub_out[0]];
                let hp = &s.channels[hub_out[1]];
                let cr = &s.channels[chassis_out[0]];
                let cp = &s.channels[chassis_out[1]];
                for k in rel.next..hr.len() {
                    let t = hr.t_us[k];
                    let (r, p) = match seek(&cr.t_us, &mut rel.ptr, t) {
                        Some(i) => (hr.values[k] - cr.values[i], hp.values[k] - cp.values[i]),
                        None => (f64::NAN, f64::NAN),
                    };
                    out.push((t, r, p));
                }
                rel.next = hr.len();
            }
            for (t, r, p) in out {
                s.push_derived(rel.out[0], t, r);
                s.push_derived(rel.out[1], t, p);
            }
        }
    }
}

impl Session {
    /// Find or create a derived numeric channel.
    pub fn derived_channel(&mut self, id: &str, name: &str, unit: &str, description: &str) -> usize {
        if let Some(i) = self.channel_index(id) {
            return i;
        }
        self.add_channel(crate::session::ChannelMeta {
            id: id.to_string(),
            node: "derived".into(),
            name: name.into(),
            unit: unit.into(),
            kind: ChannelKind::Numeric,
            description: description.into(),
            rate_hz: None,
            clock: "central",
        })
    }
}
