//! Plot queries: decimated windows and readouts at a time.

use serde::Serialize;

use crate::session::{Channel, ChannelKind, Session};

/// Points for one channel over a time window. Times in microseconds.
/// NaN values are gaps (unavailable samples) and break the line.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Window {
    pub t_us: Vec<f64>,
    pub values: Vec<f64>,
    /// True when the points are min/max envelopes, not every sample.
    pub decimated: bool,
}

/// Points of `ch` covering `[t0, t1]` (plus one sample either side, so lines
/// reach the edges), at most about `2 * max_points` of them.
pub fn window(ch: &Channel, t0: i64, t1: i64, max_points: usize) -> Window {
    let n = ch.len();
    if n == 0 || t1 < t0 {
        return Window::default();
    }
    let start = ch.lower_bound(t0).saturating_sub(1);
    let end = (ch.t_us.partition_point(|&x| x <= t1) + 1).min(n);
    if start >= end {
        return Window::default();
    }
    let count = end - start;
    let max_points = max_points.max(16);
    if count <= max_points * 2 {
        return Window {
            t_us: ch.t_us[start..end].iter().map(|&t| t as f64).collect(),
            values: ch.values[start..end].to_vec(),
            decimated: false,
        };
    }
    // Min/max per time bucket, emitted in time order, with a NaN after any
    // bucket that held an unavailable sample so gaps stay visible.
    let span = (t1 as f64 - t0 as f64).max(1.0);
    let width = span / max_points as f64;
    let bucket_of = |t: i64| ((t as f64 - t0 as f64) / width).floor();
    let mut out = Window { decimated: true, ..Default::default() };
    let mut i = start;
    while i < end {
        let bucket = bucket_of(ch.t_us[i]);
        let mut lo = (f64::INFINITY, 0usize);
        let mut hi = (f64::NEG_INFINITY, 0usize);
        let mut gap: Option<i64> = None;
        let mut j = i;
        while j < end && bucket_of(ch.t_us[j]) == bucket {
            let v = ch.values[j];
            if v.is_nan() {
                gap.get_or_insert(ch.t_us[j]);
            } else {
                if v < lo.0 {
                    lo = (v, j);
                }
                if v > hi.0 {
                    hi = (v, j);
                }
            }
            j += 1;
        }
        // Emit min, max and the gap marker in time order (plots need
        // ascending x).
        let mut pts: [(i64, f64); 3] = [(i64::MAX, 0.0); 3];
        let mut n = 0;
        if lo.0.is_finite() {
            pts[n] = (ch.t_us[lo.1], lo.0);
            n += 1;
            if hi.1 != lo.1 {
                pts[n] = (ch.t_us[hi.1], hi.0);
                n += 1;
            }
        }
        if let Some(t) = gap {
            pts[n] = (t, f64::NAN);
            n += 1;
        }
        pts[..n].sort_by_key(|p| p.0);
        for &(t, v) in &pts[..n] {
            out.t_us.push(t as f64);
            out.values.push(v);
        }
        i = j;
    }
    out
}

/// Every k-th sample of `[t0, t1]` (at most about `max_points`), keeping
/// samples of different channels at the same times paired, as a path needs.
pub fn strided(ch: &Channel, t0: i64, t1: i64, max_points: usize) -> Window {
    let a = ch.lower_bound(t0);
    let b = ch.t_us.partition_point(|&x| x <= t1);
    if a >= b {
        return Window::default();
    }
    let step = ((b - a) / max_points.max(1)).max(1);
    let idx: Vec<usize> = (a..b).step_by(step).collect();
    Window {
        t_us: idx.iter().map(|&i| ch.t_us[i] as f64).collect(),
        values: idx.iter().map(|&i| ch.values[i]).collect(),
        decimated: step > 1,
    }
}

/// Encode a window for the UI: `n u32`, then `n` f64 times, then `n` f64 values,
/// little-endian (an ArrayBuffer the UI reads as Float64Arrays).
pub fn encode_windows(windows: &[Window]) -> Vec<u8> {
    let total: usize = windows.iter().map(|w| 8 + w.t_us.len() * 16).sum();
    let mut out = Vec::with_capacity(4 + total);
    out.extend_from_slice(&(windows.len() as u32).to_le_bytes());
    for w in windows {
        out.extend_from_slice(&(w.t_us.len() as u32).to_le_bytes());
        out.extend_from_slice(&(w.decimated as u32).to_le_bytes());
        for &t in &w.t_us {
            out.extend_from_slice(&t.to_le_bytes());
        }
        for &v in &w.values {
            out.extend_from_slice(&v.to_le_bytes());
        }
    }
    out
}

/// A channel's reading at a time: the latest sample at or before it.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Readout {
    pub id: String,
    pub t_us: Option<i64>,
    pub value: Option<f64>,
    /// Event or text label, or the reason an unavailable sample gives.
    pub label: Option<String>,
    pub available: bool,
}

pub fn readout(session: &Session, ch: &Channel, t: i64) -> Readout {
    let i = ch.t_us.partition_point(|&x| x <= t);
    if i == 0 {
        return Readout { id: ch.meta.id.clone(), t_us: None, value: None, label: None, available: false };
    }
    let k = i - 1;
    let v = ch.values[k];
    let reason = ch.reasons.get(&(k as u32)).map(|&r| session.string(r).to_string());
    let label = match (ch.meta.kind, &reason) {
        (_, Some(r)) => Some(r.clone()),
        (ChannelKind::Event | ChannelKind::Text, None) | (ChannelKind::Status, None) if !ch.labels.is_empty() => {
            ch.labels.get(k).map(|&l| session.string(l).to_string())
        }
        _ => None,
    };
    Readout {
        id: ch.meta.id.clone(),
        t_us: Some(ch.t_us[k]),
        value: (!v.is_nan()).then_some(v),
        label,
        available: reason.is_none(),
    }
}

/// Summary statistics of a channel over `[t0, t1]`.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Stats {
    pub count: usize,
    pub unavailable: usize,
    pub min: Option<f64>,
    pub max: Option<f64>,
    pub mean: Option<f64>,
    pub stddev: Option<f64>,
}

pub fn stats(ch: &Channel, t0: i64, t1: i64) -> Stats {
    let a = ch.lower_bound(t0);
    let b = ch.t_us.partition_point(|&x| x <= t1);
    let (mut n, mut nan, mut sum, mut sq) = (0usize, 0usize, 0.0, 0.0);
    let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
    for &v in &ch.values[a..b.max(a)] {
        if v.is_nan() {
            nan += 1;
            continue;
        }
        n += 1;
        sum += v;
        sq += v * v;
        lo = lo.min(v);
        hi = hi.max(v);
    }
    let mean = (n > 0).then(|| sum / n as f64);
    Stats {
        count: n,
        unavailable: nan,
        min: (n > 0).then_some(lo),
        max: (n > 0).then_some(hi),
        mean,
        stddev: mean.map(|m| (sq / n as f64 - m * m).max(0.0).sqrt()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::Catalog;
    use crate::session::{ChannelKind, ChannelMeta};

    #[test]
    fn decimated_points_stay_in_time_order() {
        let mut s = Session::new(Catalog::latest(), "test");
        let ch = s.add_channel(ChannelMeta {
            id: "x".into(),
            node: "n".into(),
            name: "x".into(),
            unit: String::new(),
            kind: ChannelKind::Numeric,
            description: String::new(),
            rate_hz: None,
            clock: "central",
        });
        for i in 0..2000i64 {
            let v = if i % 20 == 0 { f64::NAN } else { ((i * 7) % 13) as f64 };
            s.push_derived(ch, i * 50, v);
        }
        let w = window(&s.channels[ch], 0, 100_000, 100);
        assert!(w.decimated);
        assert!(w.t_us.windows(2).all(|p| p[0] <= p[1]), "times ascend");
        assert!(w.values.iter().any(|v| v.is_nan()), "gaps survive decimation");
        // Huge spans do not overflow.
        let _ = window(&s.channels[ch], i64::MIN, i64::MAX, 100);
    }
}
