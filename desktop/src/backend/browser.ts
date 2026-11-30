// A stand-in backend for working on the UI in a plain browser (`npm run dev`
// without Tauri). It fakes a few fictional channels in JavaScript; the real
// decoding only exists in the Rust core.

import type {
  Backend,
  ChannelInfo,
  ChannelKind,
  Defaults,
  EventRow,
  Integrity,
  LivePoll,
  LiveSpec,
  LiveStatus,
  PortInfo,
  Readout,
  RemoteLog,
  SessionSummary,
  Stats,
  Window,
} from "./types";

interface FakeChannel {
  info: ChannelInfo;
  t: Float64Array;
  v: Float64Array;
  labels?: string[];
}

const EMPTY_INTEGRITY: Integrity = {
  records: 0,
  corrupt_regions: 0,
  skipped_bytes: 0,
  truncated_tail: 0,
  regions: [],
  malformed_records: 0,
  unknown_records: 0,
  dropped_records: 0,
  dropped_bytes: 0,
  end_record: true,
  catalog_checked: true,
  time_sync_frames: 0,
  update_data_frames: 0,
  tick_records: 0,
  notes: ["browser preview: fictional data generated in JavaScript"],
};

function channel(node: string, name: string, unit: string, kind: ChannelKind, rate: number, seconds: number, f: (t: number) => number): FakeChannel {
  const n = Math.floor(seconds * rate);
  const t = new Float64Array(n);
  const v = new Float64Array(n);
  for (let i = 0; i < n; i++) {
    const ts = i / rate;
    t[i] = 1_500_000 + ts * 1e6;
    v[i] = f(ts);
  }
  return {
    info: { id: `${node}/${name}`, node, name, unit, kind, description: "", rate_hz: rate, clock: "central", count: n },
    t,
    v,
  };
}

interface Snapshot {
  info: ChannelInfo;
  t: number[];
  v: (number | null)[];
  labels: string[] | null;
}

/** A session exported by `cargo run -p lbr-core --example snapshot` (dev aid). */
function fromSnapshot(snap: Snapshot[]): FakeChannel[] {
  return snap.map((c) => ({
    info: c.info,
    t: Float64Array.from(c.t),
    v: Float64Array.from(c.v, (x) => (x === null ? NaN : x)),
    labels: c.labels ?? undefined,
  }));
}

function makeChannels(seconds: number): FakeChannel[] {
  const snap = (globalThis as { __LBR_SNAPSHOT__?: Snapshot[] }).__LBR_SNAPSHOT__;
  if (snap) return fromSnapshot(snap);
  const speed = (t: number) => Math.max(0, 12 + 6 * Math.sin(t / 6) + 2 * Math.sin(t / 1.7));
  const noise = () => (Math.random() - 0.5) * 0.4;
  const chans = [
    channel("powertrain", "ENGINE_RPM", "rpm", "numeric", 100, seconds, (t) => 2400 + 900 * Math.sin(t / 6) + 40 * noise()),
    channel("powertrain", "CVT_RPM", "rpm", "numeric", 100, seconds, (t) => speed(t) * 380),
    channel("driver_input", "GAS_PEDAL", "%", "numeric", 100, seconds, (t) => Math.max(0, 50 + 50 * Math.sin(t / 6))),
    channel("driver_input", "BRAKE_PEDAL", "%", "numeric", 100, seconds, (t) => Math.max(0, -60 * Math.sin(t / 6) - 20)),
    channel("central", "IMU_CH_ACCEL_Z", "m/s^2", "numeric", 100, seconds, (t) => 9.81 + 2 * Math.sin(t * 9) * Math.random()),
    channel("powertrain", "TEMP_CVT", "degC", "numeric", 10, seconds, (t) => 35 + 40 * (1 - Math.exp(-t / 200))),
    channel("central", "GPS_SPEED", "m/s", "numeric", 10, seconds, speed),
    channel("powertrain", "FUEL_FLOW", "mL/min", "numeric", 10, seconds, (t) => 6 + 16 * Math.max(0, Math.sin(t / 6)) + noise()),
    channel("corner_fl", "WHEEL_SPEED_FL", "rpm", "numeric", 100, seconds, (t) => (speed(t) * 60) / (2 * Math.PI * 0.29)),
    channel("central", "COCKPIT_LINK", "", "boolean", 1, seconds, (t) => (t % 50 < 45 ? 1 : 0)),
  ];
  // A gap of unavailable samples, as a real sensor fault would leave.
  const accel = chans[4];
  for (let i = 0; i < accel.v.length; i++) if (accel.t[i] > 41.5e6 && accel.t[i] < 44e6) accel.v[i] = NaN;
  const text: FakeChannel = {
    info: { id: "central/text", node: "central", name: "text", unit: "", kind: "text", description: "", rate_hz: null, clock: "central", count: 0 },
    t: new Float64Array([1.5e6, 20e6, 42e6]),
    v: new Float64Array([0, 0, 0]),
    labels: ["I (1500) central: session started", "I (20000) central: sd sync ok", "W (42000) central: chassis IMU fault"],
  };
  text.info.count = 3;
  return [...chans, text];
}

function lowerBound(a: Float64Array, x: number): number {
  let lo = 0;
  let hi = a.length;
  while (lo < hi) {
    const m = (lo + hi) >> 1;
    if (a[m] < x) lo = m + 1;
    else hi = m;
  }
  return lo;
}

export class BrowserBackend implements Backend {
  readonly native = false;
  private chans: FakeChannel[] = [];
  private source = "";
  private live = false;
  private liveStart = 0;
  private revision = 0;

  async defaults(): Promise<Defaults> {
    return { usb_baud: 921600, wifi_host: "192.168.4.1", wifi_stream_port: 5760, cockpit_udp_port: 47801 };
  }
  async pickLogFile(): Promise<string | null> {
    alert("Opening log files needs the desktop app (npm run tauri dev). Use the demo session here.");
    return null;
  }
  async pickSavePath(): Promise<string | null> {
    return null;
  }
  async openLog(): Promise<SessionSummary> {
    throw new Error("Opening log files needs the desktop app.");
  }
  async cancelLoad(): Promise<void> {}

  async openDemo(seconds: number): Promise<SessionSummary> {
    this.live = false;
    this.chans = makeChannels(Math.min(seconds, 600));
    this.source = "Browser preview (fictional data)";
    this.revision++;
    return this.makeSummary();
  }

  private makeSummary(): SessionSummary {
    let lo = Infinity;
    let hi = -Infinity;
    for (const c of this.chans) {
      const t = this.visibleT(c);
      if (t.length) {
        lo = Math.min(lo, t[0]);
        hi = Math.max(hi, t[t.length - 1]);
      }
    }
    return {
      source: this.source,
      live: this.live,
      channels: this.chans.map((c) => ({ ...c.info, count: this.visibleT(c).length })),
      time_range: lo <= hi ? [lo, hi] : null,
      meta: null,
      integrity: EMPTY_INTEGRITY,
      link: null,
      revision: this.revision,
      catalog_hash: 0,
      protocol_version: 6,
      sample_count: this.chans.reduce((n, c) => n + this.visibleT(c).length, 0),
    };
  }

  /** In live mode only the samples "received" so far are visible. */
  private visibleT(c: FakeChannel): Float64Array {
    if (!this.live) return c.t;
    const now = 1_500_000 + (performance.now() - this.liveStart) * 1000;
    return c.t.subarray(0, lowerBound(c.t, now));
  }

  async summary(): Promise<SessionSummary | null> {
    return this.chans.length ? this.makeSummary() : null;
  }

  async windows(ids: string[], t0: number, t1: number, maxPoints: number): Promise<Window[]> {
    return ids.map((id) => {
      const c = this.chans.find((x) => x.info.id === id);
      if (!c) return { t: new Float64Array(), v: new Float64Array(), decimated: false };
      const t = this.visibleT(c);
      const a = Math.max(0, lowerBound(t, t0) - 1);
      const b = Math.min(t.length, lowerBound(t, t1) + 1);
      const step = Math.max(1, Math.floor((b - a) / (maxPoints * 2)));
      const ts: number[] = [];
      const vs: number[] = [];
      for (let i = a; i < b; i += step) {
        ts.push(t[i]);
        vs.push(c.v[i]);
      }
      return { t: Float64Array.from(ts), v: Float64Array.from(vs), decimated: step > 1 };
    });
  }

  samples(ids: string[], t0: number, t1: number, maxPoints: number): Promise<Window[]> {
    return this.windows(ids, t0, t1, maxPoints);
  }

  async readouts(ids: string[], t: number): Promise<(Readout | null)[]> {
    return ids.map((id) => {
      const c = this.chans.find((x) => x.info.id === id);
      if (!c) return null;
      const ts = this.visibleT(c);
      const k = lowerBound(ts, t + 1) - 1;
      if (k < 0) return { id, t_us: null, value: null, label: null, available: false };
      const v = c.v[k];
      return { id, t_us: ts[k], value: Number.isNaN(v) ? null : v, label: c.labels?.[k] ?? (Number.isNaN(v) ? "SENSOR_FAULT" : null), available: !Number.isNaN(v) };
    });
  }

  async stats(ids: string[], t0: number, t1: number): Promise<(Stats | null)[]> {
    return ids.map((id) => {
      const c = this.chans.find((x) => x.info.id === id);
      if (!c) return null;
      const ts = this.visibleT(c);
      let n = 0, nan = 0, sum = 0, sq = 0, lo = Infinity, hi = -Infinity;
      for (let i = lowerBound(ts, t0); i < ts.length && ts[i] <= t1; i++) {
        const v = c.v[i];
        if (Number.isNaN(v)) { nan++; continue; }
        n++; sum += v; sq += v * v; lo = Math.min(lo, v); hi = Math.max(hi, v);
      }
      const mean = n ? sum / n : null;
      return { count: n, unavailable: nan, min: n ? lo : null, max: n ? hi : null, mean, stddev: mean === null ? null : Math.sqrt(Math.max(0, sq / n - mean * mean)) };
    });
  }

  async events(ids: string[], t0: number, t1: number, limit: number): Promise<EventRow[]> {
    const rows: EventRow[] = [];
    for (const c of this.chans) {
      if (!ids.includes(c.info.id) || !c.labels) continue;
      c.t.forEach((t, i) => {
        if (t >= t0 && t <= t1) rows.push({ t_us: t, channel: c.info.id, label: c.labels![i], value: null });
      });
    }
    return rows.sort((a, b) => a.t_us - b.t_us).slice(-limit);
  }

  async listPorts(): Promise<PortInfo[]> {
    return [];
  }

  async connect(spec: LiveSpec): Promise<SessionSummary> {
    if (spec.kind !== "demo") throw new Error("Live hardware links need the desktop app (npm run tauri dev).");
    this.chans = makeChannels(3600);
    this.source = "Browser preview live stream (fictional data)";
    this.live = true;
    this.liveStart = performance.now();
    this.revision++;
    return this.makeSummary();
  }

  async disconnect(): Promise<LiveStatus | null> {
    this.live = false;
    return null;
  }

  async poll(): Promise<LivePoll> {
    const s = this.makeSummary();
    const status: LiveStatus | null = this.live
      ? {
          connected: true,
          label: this.source,
          error: null,
          link: { bytes: 0, packets: Math.floor((performance.now() - this.liveStart) / 20), rejected_frames: 0, lost_packets: 0, duplicate_packets: 0, restarts: 0, last_error: null },
          recording: null,
          last_packet_ms: 5,
        }
      : null;
    return { status, revision: this.live ? Math.floor(performance.now() / 50) : this.revision, channel_count: s.channels.length, time_range: s.time_range, sample_count: s.sample_count };
  }

  async exportCsv(): Promise<void> {
    throw new Error("CSV export needs the desktop app.");
  }
  async centralLogs(): Promise<RemoteLog[]> {
    throw new Error("Downloading from the car needs the desktop app.");
  }
  async centralDownload(): Promise<number> {
    throw new Error("Downloading from the car needs the desktop app.");
  }
}
