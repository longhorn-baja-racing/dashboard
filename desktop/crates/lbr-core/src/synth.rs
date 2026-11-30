//! Synthetic telemetry for demos, UI work and benchmarks: a plausible run of
//! the car, encoded exactly as the firmware does (CAN frames per the catalog's
//! frame table, heartbeats, events, car logic outputs), as a `.lbrlog` file or
//! as a live packet stream. Every value is fictional.

use crate::catalog::{Catalog, Encoding};
use crate::records::{REC_CAN_FRAME, REC_END, REC_KEY, REC_SESSION, REC_TEXT, REC_VALUE};
use crate::stream::cobs_encode;

/// Small deterministic PRNG (xorshift64*), so demos are reproducible.
#[derive(Clone)]
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    /// Uniform in [0, 1).
    fn f(&mut self) -> f64 {
        (self.next() >> 11) as f64 / (1u64 << 53) as f64
    }
    /// Roughly normal, mean 0, sd 1.
    fn n(&mut self) -> f64 {
        (0..4).map(|_| self.f()).sum::<f64>() * 1.732 - 3.464
    }
}

/// A record the synthesizer emits, in time order.
#[derive(Debug, Clone)]
pub enum SynthRecord {
    Can { t_us: u64, id: u32, dlc: u8, data: [u8; 8] },
    Text { text: String },
    Key { key_id: u16, value_type: u8, unit: u8, key: String },
    Value { t_us: u64, key_id: u16, status: u8, bits: u32 },
}

impl SynthRecord {
    /// (record type, payload) as in logs and packets.
    pub fn encode(&self) -> (u8, Vec<u8>) {
        match self {
            SynthRecord::Can { t_us, id, dlc, data } => {
                let mut p = Vec::with_capacity(22);
                p.extend_from_slice(&t_us.to_le_bytes());
                p.extend_from_slice(&id.to_le_bytes());
                p.push(0);
                p.push(*dlc);
                p.extend_from_slice(data);
                (REC_CAN_FRAME, p)
            }
            SynthRecord::Text { text } => (REC_TEXT, text.as_bytes().to_vec()),
            SynthRecord::Key { key_id, value_type, unit, key } => {
                let mut p = key_id.to_le_bytes().to_vec();
                p.push(*value_type);
                p.push(*unit);
                p.extend_from_slice(key.as_bytes());
                (REC_KEY, p)
            }
            SynthRecord::Value { t_us, key_id, status, bits } => {
                let mut p = t_us.to_le_bytes().to_vec();
                p.extend_from_slice(&key_id.to_le_bytes());
                p.push(*status);
                p.extend_from_slice(&bits.to_le_bytes());
                (REC_VALUE, p)
            }
        }
    }
}

/// Frame a log record: `A5 5A type flags len payload crc32`.
pub fn log_record(rtype: u8, payload: &[u8]) -> Vec<u8> {
    let mut head = vec![rtype, 0];
    head.extend_from_slice(&(payload.len() as u16).to_le_bytes());
    head.extend_from_slice(payload);
    let crc = crc32fast::hash(&head);
    let mut out = vec![0xA5, 0x5A];
    out.extend_from_slice(&head);
    out.extend_from_slice(&crc.to_le_bytes());
    out
}

/// Build a transport packet (protocol "Transport packets"), CRC included.
pub fn packet(link: u8, source: u8, seq: u32, t_us: u64, records: &[(u8, Vec<u8>)]) -> Vec<u8> {
    let mut p = vec![1, link, source, records.len() as u8];
    p.extend_from_slice(&seq.to_le_bytes());
    p.extend_from_slice(&t_us.to_le_bytes());
    for (t, payload) in records {
        p.push(*t);
        p.push(payload.len() as u8);
        p.extend_from_slice(payload);
    }
    let crc = crc32fast::hash(&p);
    p.extend_from_slice(&crc.to_le_bytes());
    p
}

/// A packet COBS-encoded and delimited, as on the USB and WiFi byte streams.
pub fn stream_frame(packet: &[u8]) -> Vec<u8> {
    let mut f = cobs_encode(packet);
    f.push(0);
    f
}

const GRAVITY: f64 = 9.80665;
/// A fictional practice loop (center and radius), in degrees and meters.
const LOOP_LAT: f64 = 30.2849;
const LOOP_LON: f64 = -97.7341;
const LOOP_RADIUS_M: f64 = 120.0;
/// Fictional tire radius and half track, meters.
const WHEEL_RADIUS_M: f64 = 0.29;
const HALF_TRACK_M: f64 = 0.62;

/// Vehicle state the signals are drawn from.
#[derive(Clone, Default)]
struct Vehicle {
    speed: f64,
    accel: f64,
    distance: f64,
    heading: f64,
    yaw_rate: f64,
    gas: f64,
    brake: f64,
    steer: f64,
    engine_rpm: f64,
    cvt_rpm: f64,
    brake_temp: [f64; 4],
    cvt_temp: f64,
    /// Fuel flow to the carburetor, mL/min.
    fuel_flow: f64,
    cockpit_battery: f64,
    /// Ground height under each wheel (FL, FR, BL, BR), meters.
    bump: [f64; 4],
    road_prev: [[f64; 2]; 4],
    road_acc: [f64; 4],
    road_init: bool,
    susp_pitch: f64,
    /// Chassis roll (right side down +) and pitch (nose down +), degrees,
    /// and their rates in degrees per second.
    roll: f64,
    pitch: f64,
    roll_rate: f64,
    pitch_rate: f64,
    /// Suspension travel per corner (FL, FR, BL, BR), mm, compression +.
    travel: [f64; 4],
    travel_rate: [f64; 4],
    heave_accel: f64,
}

pub struct Synth {
    cat: Catalog,
    rng: Rng,
    pub start_us: u64,
    t_ms: u64,
    v: Vehicle,
    frames: Vec<(u32, u64)>,
    keys_sent_ms: Option<u64>,
    event_seq: [u8; 16],
    /// Seconds into the run during which the rear-right corner IMU reports
    /// NOT_FITTED / SENSOR_FAULT, so gaps show up in the demo.
    outage: (f64, f64),
}

impl Synth {
    pub fn new(cat: Catalog, seed: u64) -> Self {
        let frames = {
            let mut f: Vec<(u32, u64)> =
                cat.frames.values().map(|f| (f.info.id, (1000 / f.info.rate_hz.max(1)).max(1) as u64)).collect();
            f.sort();
            f
        };
        let v = Vehicle {
            brake_temp: [28.0; 4],
            cvt_temp: 35.0,
            fuel_flow: 6.0,
            cockpit_battery: 88.0,
            engine_rpm: 1800.0,
            ..Default::default()
        };
        Self {
            cat,
            rng: Rng(seed.max(1)),
            start_us: 1_500_000,
            t_ms: 0,
            v,
            frames,
            keys_sent_ms: None,
            event_seq: [0; 16],
            outage: (95.0, 101.0),
        }
    }

    pub fn catalog(&self) -> &Catalog {
        &self.cat
    }

    /// Time of the next step, microseconds on the shared clock.
    pub fn now_us(&self) -> u64 {
        self.start_us + self.t_ms * 1000
    }

    /// The SESSION record payload this run's log starts with.
    pub fn session_payload(&self) -> Vec<u8> {
        let bitrate = if self.cat.ids.bitrate > 0 { self.cat.ids.bitrate } else { 1_000_000 };
        let config = format!("node=central\nnode_id=6\ncan_bitrate={bitrate}\nsource=synthetic demo (fictional data)\n");
        let mut p = Vec::new();
        p.extend_from_slice(&1u16.to_le_bytes());
        p.extend_from_slice(&(self.cat.protocol_version as u16).to_le_bytes());
        p.extend_from_slice(&512u32.to_le_bytes());
        p.extend_from_slice(&self.cat.catalog_hash.to_le_bytes());
        p.extend_from_slice(&crc32fast::hash(config.as_bytes()).to_le_bytes());
        p.push(self.cat.central);
        p.push(1);
        p.extend_from_slice(&0u16.to_le_bytes());
        p.extend_from_slice(&7u32.to_le_bytes());
        p.extend_from_slice(&self.start_us.to_le_bytes());
        p.extend_from_slice(config.as_bytes());
        p
    }

    fn drive(&mut self, dt: f64) {
        let t = self.t_ms as f64 / 1000.0;
        let v = &mut self.v;
        // Laps of about 40 s: launch, straights, a braking zone and a slow
        // corner; idle for the first 5 s.
        let lap = (t - 5.0).rem_euclid(40.0);
        let target = if t < 5.0 {
            0.0
        } else if lap < 12.0 {
            4.0 + lap * 1.1
        } else if lap < 18.0 {
            17.0
        } else if lap < 22.0 {
            6.0
        } else if lap < 32.0 {
            9.0 + 0.4 * (lap - 22.0)
        } else {
            11.0
        };
        let err = target - v.speed;
        v.gas = if t < 5.0 { 0.0 } else { (err * 25.0 + 35.0).clamp(0.0, 100.0) };
        v.brake = if err < -1.5 { ((-err - 1.5) * 18.0).clamp(0.0, 85.0) } else { 0.0 };
        let drive = v.gas / 100.0 * 3.2;
        let braking = v.brake / 100.0 * 9.0;
        let drag = 0.015 * v.speed * v.speed + if v.speed > 0.1 { 0.4 } else { 0.0 };
        v.accel = drive - braking - drag;
        v.speed = (v.speed + v.accel * dt).max(0.0);
        v.distance += v.speed * dt;
        // Steering follows the loop, with corrections.
        v.steer = if v.speed > 0.5 { 14.0 + 6.0 * (t * 0.7).sin() + self.rng.n() * 0.4 } else { 0.0 };
        v.yaw_rate = v.speed / LOOP_RADIUS_M;
        v.heading = (v.heading + v.yaw_rate * dt).rem_euclid(std::f64::consts::TAU);
        // CVT: secondary follows wheel speed; engine revs to a band under load.
        v.cvt_rpm = v.speed * 60.0 / (std::f64::consts::PI * 0.58) * 11.5;
        let engine_target = if v.gas > 5.0 { 2400.0 + v.gas * 13.0 } else { 1800.0 };
        v.engine_rpm += (engine_target - v.engine_rpm) * (dt * 6.0).min(1.0);
        // Heat and consumption.
        for b in &mut v.brake_temp {
            *b += (v.brake * v.speed * 0.09 - (*b - 28.0) * 0.012) * dt;
        }
        v.cvt_temp += ((v.engine_rpm - 1800.0) * 0.00025 - (v.cvt_temp - 35.0) * 0.006) * dt;
        // Fuel flow follows the throttle with the carburetor's lag.
        let flow_target = 6.0 + v.gas * 0.32;
        v.fuel_flow += (flow_target - v.fuel_flow) * (dt * 3.0).min(1.0);
        v.cockpit_battery = (v.cockpit_battery - 0.0009 * dt).max(0.0);
        // Terrain, fixed in space along the distance driven: rolling hills
        // (which pitch the car), a bumpy surface that differs between the
        // left and right tracks, and a whoops section each lap. The rears
        // roll over the fronts' tracks a wheelbase (1.56 m) later.
        let road = |d: f64, side: f64| -> f64 {
            let surface: f64 = [(0.8, 0.0025, 0.0), (2.1, 0.01, 1.3), (4.7, 0.022, 2.1), (11.0, 0.04, 0.4)]
                .iter()
                .map(|&(len, amp, ph)| amp * (std::f64::consts::TAU * d / len + ph + side * 1.7).sin())
                .sum();
            let lap = d.rem_euclid(480.0);
            // Smooth rollers: whole periods, so the section starts and ends flat.
            let whoops = if (300.0..330.0).contains(&lap) {
                0.045 * (1.0 - (std::f64::consts::TAU * (lap - 300.0) / 2.5).cos())
            } else {
                0.0
            };
            surface + whoops
        };
        let grade = |d: f64| -> f64 {
            // d(elevation)/d(distance) of 1.2 m hills every 70 m and 0.5 m every 23 m.
            let tau = std::f64::consts::TAU;
            1.2 * tau / 70.0 * (tau * d / 70.0).cos() + 0.5 * tau / 23.0 * (tau * d / 23.0 + 0.7).cos()
        };
        let d = v.distance;
        let heights = [road(d, 0.0), road(d, 1.0), road(d - 1.56, 0.0), road(d - 1.56, 1.0)];
        for (c, &h) in heights.iter().enumerate() {
            // Ground acceleration under each wheel, by finite differences.
            let [h1, h2] = v.road_prev[c];
            v.road_acc[c] = if dt > 0.0 && v.road_init { (h - 2.0 * h1 + h2) / (dt * dt) } else { 0.0 };
            v.road_prev[c] = [h, h1];
        }
        v.road_init = true;
        v.bump = heights;
        // Body motion: roll with lateral acceleration, dive under braking and
        // squat on throttle, the grade of the hill, and the roll and pitch the
        // bumps put in; each a damped first-order response.
        let lat = v.speed * v.yaw_rate;
        let b = v.bump;
        let roll_target = 3.5 * lat / GRAVITY + 20.0 * ((b[1] + b[3]) - (b[0] + b[2]));
        // Suspension pitch (dive, squat, bumps) moves the springs; the hill's
        // grade tilts the whole car without compressing them.
        let susp_target = -2.8 * v.accel / GRAVITY + 15.0 * ((b[2] + b[3]) - (b[0] + b[1]));
        let k = (dt * 8.0).min(1.0);
        let (r0, p0) = (v.roll, v.pitch);
        v.roll += (roll_target - v.roll) * k;
        v.susp_pitch += (susp_target - v.susp_pitch) * k;
        v.pitch = v.susp_pitch - grade(d).atan().to_degrees();
        v.roll_rate = (v.roll - r0) / dt;
        v.pitch_rate = (v.pitch - p0) / dt;
        // Travel: static sag, plus body roll/pitch at each corner, plus most
        // of the corner's own bump (the tire takes the rest).
        let old = v.travel;
        let roll_mm = v.roll.to_radians() * 650.0;
        let pitch_mm = v.susp_pitch.to_radians() * 700.0;
        let signs = [(-1.0, 1.0), (1.0, 1.0), (-1.0, -1.0), (1.0, -1.0)];
        for c in 0..4 {
            let (rs, ps) = signs[c];
            v.travel[c] = (90.0 + rs * roll_mm + ps * pitch_mm + b[c] * 700.0).clamp(0.0, 250.0);
            v.travel_rate[c] = (v.travel[c] - old[c]) / dt;
        }
        let heave = (v.travel.iter().sum::<f64>() / 4.0 - old.iter().sum::<f64>() / 4.0) / dt;
        v.heave_accel = v.heave_accel * 0.9 + heave * 0.004;
    }

    fn value(&mut self, name: &str, t: f64) -> Option<f64> {
        let v = self.v.clone();
        let n = self.rng.n();
        Some(match name {
            "BRAKE_PEDAL" => v.brake,
            "GAS_PEDAL" => v.gas,
            "STEERING_ANGLE" => v.steer,
            "ENGINE_RPM" => v.engine_rpm + n * 12.0,
            "CVT_RPM" => v.cvt_rpm + n * 6.0,
            "FUEL_FLOW" => (v.fuel_flow + n * 0.3).max(0.0),
            "TEMP_CVT" => v.cvt_temp + n * 0.1,
            "GPS_LATITUDE" => {
                let a = v.distance / LOOP_RADIUS_M;
                (LOOP_LAT + LOOP_RADIUS_M * a.cos() / 111_320.0) * 1e7
            }
            "GPS_LONGITUDE" => {
                let a = v.distance / LOOP_RADIUS_M;
                // Counter-clockwise seen from above, matching the left-turning yaw.
                (LOOP_LON - LOOP_RADIUS_M * a.sin() / (111_320.0 * LOOP_LAT.to_radians().cos())) * 1e7
            }
            "GPS_SPEED" => (v.speed + n * 0.05).max(0.0),
            // Compass course (clockwise from north) of a counter-clockwise loop.
            "GPS_COURSE" => (270.0 - (v.distance / LOOP_RADIUS_M).to_degrees()).rem_euclid(360.0),
            "GPS_ALTITUDE" => 149.0 + 2.0 * (v.distance / LOOP_RADIUS_M).sin(),
            "GPS_UTC" => 170_000.0 + t.floor(),
            "GPS_FIX" => 3.0,
            "GPS_SATELLITES" => 10.0 + (t / 30.0).sin().round(),
            "GPS_HDOP" => 0.9 + 0.1 * (t / 17.0).sin(),
            "COCKPIT_BATTERY" => v.cockpit_battery,
            "COCKPIT_LINK" => 1.0,
            s if s.starts_with("TEMP_BRAKE_") => {
                let i = ["FL", "FR", "BL", "BR"].iter().position(|c| s.ends_with(c)).unwrap_or(0);
                v.brake_temp[i] + n * 0.2
            }
            s if s.starts_with("WHEEL_SPEED_") => {
                // The inside (left, on this loop) wheels turn slower.
                let i = ["FL", "FR", "BL", "BR"].iter().position(|c| s.ends_with(c)).unwrap_or(0);
                let side = if i % 2 == 0 { -1.0 } else { 1.0 };
                let ground = (v.speed + side * v.yaw_rate * HALF_TRACK_M).max(0.0);
                ground * 60.0 / (std::f64::consts::TAU * WHEEL_RADIUS_M)
            }
            s if s.starts_with("SHOCK_POS_") => {
                // Fictional linear potentiometer: the corner's travel, meters.
                let i = ["FL", "FR", "BL", "BR"].iter().position(|c| s.ends_with(c)).unwrap_or(0);
                v.travel[i] / 1000.0 + n * 0.0002
            }
            s if s.starts_with("CHASSIS_QUAT_") => {
                // Sensor frame to world (X forward, Y left, Z up): yaw, then
                // pitch, then roll (right side down +, nose down +, left +).
                let (r, p, y) = (v.roll.to_radians() / 2.0, v.pitch.to_radians() / 2.0, v.heading / 2.0);
                let (cr, sr, cp, sp, cy, sy) = (r.cos(), r.sin(), p.cos(), p.sin(), y.cos(), y.sin());
                match s.as_bytes().last() {
                    Some(b'W') => cr * cp * cy + sr * sp * sy,
                    Some(b'X') => sr * cp * cy - cr * sp * sy,
                    Some(b'Y') => cr * sp * cy + sr * cp * sy,
                    _ => cr * cp * sy - sr * sp * cy,
                }
            }
            s if s.starts_with("STRESS_") => {
                let i: usize = s[7..].parse().unwrap_or(1);
                let c = (i - 1) % 4;
                3.0 * (v.travel[c] - 90.0) + 40.0 * v.accel + n * 6.0
            }
            s if s.starts_with("IMU_") => {
                // Hubs tilt with the body plus their own articulation (travel
                // over a ~0.4 m arm); the chassis IMU just with the body.
                let corner = ["FL", "FR", "BL", "BR"].iter().position(|c| s[4..6] == **c);
                let (art, art_rate) = match corner {
                    Some(c) => {
                        let side = if c % 2 == 0 { 1.0 } else { -1.0 };
                        (side * (v.travel[c] - 90.0) / 400.0, side * v.travel_rate[c] / 400.0)
                    }
                    None => (0.0, 0.0),
                };
                let roll = v.roll.to_radians() + art;
                let pitch = v.pitch.to_radians();
                let lateral = v.speed * v.yaw_rate;
                let axis = s.chars().last().unwrap_or('X');
                let vib = if corner.is_some() { 0.25 } else { 0.08 };
                if s.contains("ACCEL") {
                    // Specific force in the sensor frame (X forward, Y left, Z up).
                    match axis {
                        'X' => v.accel * pitch.cos() - GRAVITY * pitch.sin() + n * vib,
                        'Y' => lateral * roll.cos() + GRAVITY * roll.sin() * pitch.cos() + n * vib,
                        _ => {
                            // The unsprung hub follows the ground; the body
                            // feels a filtered share through the springs.
                            let ground = match corner {
                                Some(c) => v.road_acc[c] * 0.9,
                                None => v.road_acc.iter().sum::<f64>() * 0.03,
                            };
                            GRAVITY * roll.cos() * pitch.cos() + v.heave_accel + ground.clamp(-300.0, 300.0) + n * vib * 2.0
                        }
                    }
                } else {
                    match axis {
                        'X' => v.roll_rate.to_radians() + art_rate + n * 0.004,
                        'Y' => v.pitch_rate.to_radians() + n * 0.004,
                        _ => v.yaw_rate + n * 0.004,
                    }
                }
            }
            _ => return None,
        })
    }

    fn encode_value(enc: Encoding, x: f64) -> i64 {
        let (lo, hi) = match enc {
            Encoding::I16 => (-32767i64, 32767i64),
            Encoding::U16 => (0, 0xFFF7),
            Encoding::U8 => (0, 0xF7),
            Encoding::I32 => (-2_147_483_647, 2_147_483_647),
            Encoding::U32 => (0, 0xFFFF_FFF7),
        };
        (x.round() as i64).clamp(lo, hi)
    }

    fn put(data: &mut [u8; 8], enc: Encoding, off: usize, raw: i64) {
        let b = (raw as u64).to_le_bytes();
        data[off..off + enc.size()].copy_from_slice(&b[..enc.size()]);
    }

    fn event(&mut self, out: &mut Vec<SynthRecord>, node: u8, code: u32, arg: u32, fault: bool, t_us: u64) {
        let seq = self.event_seq[node as usize & 15];
        self.event_seq[node as usize & 15] = seq.wrapping_add(1) & 0x3F;
        let value = code | arg << 16;
        let mut data = [0u8; 8];
        data[..4].copy_from_slice(&value.to_le_bytes());
        data[4] = fault as u8 | 2 | seq << 2;
        let lo = (t_us & 0xFF_FFFF) as u32;
        data[5..8].copy_from_slice(&lo.to_le_bytes()[..3]);
        out.push(SynthRecord::Can { t_us: t_us + 150, id: self.cat.ids.event_base + node as u32, dlc: 8, data });
    }

    fn code(&self, name: &str) -> u32 {
        self.cat.events.iter().find(|(_, n)| *n == name).map(|(c, _)| *c).unwrap_or(0)
    }

    /// Advance one millisecond, appending the records due.
    pub fn step(&mut self, out: &mut Vec<SynthRecord>) {
        let t_ms = self.t_ms;
        let t = t_ms as f64 / 1000.0;
        let now = self.now_us();
        self.drive(0.001);
        // The catalog's CAN nodes (retired ids are gone from it).
        let mut can_nodes: Vec<u8> = self.cat.nodes.keys().copied().filter(|&n| self.cat.is_can_node(n as i64)).collect();
        can_nodes.sort();

        if t_ms == 0 {
            out.push(SynthRecord::Text { text: "I (1500) central: session started (synthetic demo data)".into() });
            for &node in &can_nodes {
                self.event(out, node, self.code("BOOT"), 0, false, now + node as u64 * 37);
            }
        }
        // Heartbeats at 1 Hz, offset per node; the outage node reports DEGRADED.
        for &node in &can_nodes {
            if (t_ms + node as u64 * 83) % 1000 == 0 {
                let degraded = node == 10 && t >= self.outage.0 && t < self.outage.1;
                let data = [if degraded { 2 } else { 1 }, if degraded { 2 } else { 0 }, 0, 0, 0, 0, 0, 0];
                out.push(SynthRecord::Can { t_us: now + 210, id: self.cat.ids.heartbeat_base + node as u32, dlc: 2, data });
                // Health page 0 (uptime) and 8 (ages) after each heartbeat.
                let mut p0 = [0u8; 8];
                p0[..4].copy_from_slice(&((t_ms + 1500) as u32).to_le_bytes());
                p0[4] = 1;
                p0[5] = data[0];
                let base = self.cat.ids.health_base + 16 * node as u32;
                out.push(SynthRecord::Can { t_us: now + 260, id: base, dlc: 8, data: p0 });
                let mut p8 = [0u8; 8];
                p8[..4].copy_from_slice(&(3 + (self.rng.f() * 4.0) as u32).to_le_bytes());
                p8[4..].copy_from_slice(&(if node == self.cat.central { 400 } else { u32::MAX }).to_le_bytes());
                out.push(SynthRecord::Can { t_us: now + 300, id: base + 8, dlc: 8, data: p8 });
            }
        }
        if t_ms == 200 {
            for &node in &can_nodes {
                self.event(out, node, self.code("TIME_SYNCED"), 0, false, now + node as u64 * 11);
            }
        }
        if t_ms == (self.outage.0 * 1000.0) as u64 {
            self.event(out, 10, self.code("SENSOR_INIT_FAIL"), 1, true, now);
            out.push(SynthRecord::Text { text: format!("W ({}) central: corner_br IMU fault", t_ms + 1500) });
        }
        if t_ms == (self.outage.1 * 1000.0) as u64 {
            self.event(out, 10, self.code("SENSOR_RECOVERED"), 1, false, now);
        }

        // Data frames due this millisecond.
        let frames = self.frames.clone();
        for (id, period_ms) in frames {
            let phase = (id as u64 * 7) % period_ms;
            if t_ms % period_ms != phase {
                continue;
            }
            let f = self.cat.frames[&id].clone();
            // Sampled at the latest grid point of the shared clock, sent now.
            let period_us = period_ms * 1000;
            let k_grid = now / period_us;
            let grid_us = k_grid * period_us;
            let mut data = [0u8; 8];
            if let Some(off) = f.info.counter_offset {
                data[off as usize..off as usize + 2].copy_from_slice(&((k_grid & 0xFFFF) as u16).to_le_bytes());
            }
            let outage = f.info.sender == 10 && t >= self.outage.0 && t < self.outage.1;
            for fd in &f.fields {
                let name = self.cat.signals.get(&fd.signal).map(|s| s.name.clone()).unwrap_or_default();
                let raw = if outage && name.starts_with("IMU_BR") {
                    // Reason 3 SENSOR_FAULT, then 1 NOT_FITTED for the second half.
                    let reason = if t < (self.outage.0 + self.outage.1) / 2.0 { 3 } else { 1 };
                    fd.enc.unavailable_base() + reason
                } else {
                    match self.value(&name, t) {
                        Some(x) => Self::encode_value(fd.enc, x / fd.scale32),
                        None => fd.enc.unavailable_base() + 2,
                    }
                };
                Self::put(&mut data, fd.enc, fd.offset, raw);
            }
            let rx = now + 120 + (self.rng.f() * 600.0) as u64;
            let _ = grid_us;
            out.push(SynthRecord::Can { t_us: rx, id, dlc: f.info.dlc, data });
        }

        // Car logic outputs, named as the firmware's car/logic declares them;
        // keys are re-sent every second.
        let degc = self.cat.units.iter().position(|u| u == "degC").unwrap_or(0) as u8;
        if self.keys_sent_ms.is_none_or(|s| t_ms >= s + 1000) {
            self.keys_sent_ms = Some(t_ms);
            for (key_id, value_type, unit, key) in [
                (1u16, 1u8, 0u8, "CVT/Ratio"),
                (2, 1, 0, "Vehicle/SpeedKph"),
                (3, 4, 0, "Engine/Running"),
                (4, 1, degc, "Brakes/HottestC"),
                (5, 4, 0, "Alarms/BrakeOverheat"),
                (6, 4, 0, "Alarms/CvtOverheat"),
            ] {
                out.push(SynthRecord::Key { key_id, value_type, unit, key: key.into() });
            }
        }
        if t_ms % 20 == 0 {
            // CVT/Ratio at 50 Hz; unavailable (BAD_MATH) while the CVT is still.
            let (status, bits) = if self.v.cvt_rpm > 50.0 {
                (0, ((self.v.engine_rpm / self.v.cvt_rpm) as f32).to_bits())
            } else {
                (11, 0)
            };
            out.push(SynthRecord::Value { t_us: now, key_id: 1, status, bits });
        }
        if t_ms % 100 == 0 {
            let hottest = self.v.brake_temp.iter().cloned().fold(f64::MIN, f64::max);
            let f = |x: f64| (x as f32).to_bits();
            out.push(SynthRecord::Value { t_us: now, key_id: 2, status: 0, bits: f(self.v.speed * 3.6) });
            out.push(SynthRecord::Value { t_us: now, key_id: 3, status: 0, bits: (self.v.engine_rpm > 1000.0) as u32 });
            out.push(SynthRecord::Value { t_us: now, key_id: 4, status: 0, bits: f(hottest) });
            out.push(SynthRecord::Value { t_us: now, key_id: 5, status: 0, bits: (hottest > 300.0) as u32 });
            out.push(SynthRecord::Value { t_us: now, key_id: 6, status: 0, bits: (self.v.cvt_temp > 90.0) as u32 });
        }
        if t_ms % 15_000 == 7_000 {
            out.push(SynthRecord::Text { text: format!("I ({}) central: sd sync ok, {} records", t_ms + 1500, t_ms * 3) });
        }
        self.t_ms += 1;
    }
}

/// A complete synthetic `.lbrlog` of `seconds` length.
pub fn synth_log(cat: Catalog, seconds: f64, seed: u64) -> Vec<u8> {
    let mut s = Synth::new(cat, seed);
    let mut out = log_record(REC_SESSION, &s.session_payload());
    let mut recs = Vec::new();
    let mut count = 1u32;
    for _ in 0..(seconds * 1000.0) as u64 {
        recs.clear();
        s.step(&mut recs);
        for r in &recs {
            let (t, p) = r.encode();
            out.extend_from_slice(&log_record(t, &p));
            count += 1;
        }
    }
    let mut end = s.now_us().to_le_bytes().to_vec();
    end.extend_from_slice(&(count + 1).to_le_bytes());
    out.extend_from_slice(&log_record(REC_END, &end));
    out
}
