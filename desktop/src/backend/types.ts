// Shapes shared with the Rust side (src-tauri/src/lib.rs, lbr-core).

export type ChannelKind = "numeric" | "boolean" | "status" | "event" | "text";

export interface ChannelInfo {
  id: string;
  node: string;
  name: string;
  unit: string;
  kind: ChannelKind;
  description: string;
  rate_hz: number | null;
  clock: "central" | "node";
  count: number;
}

export interface Integrity {
  records: number;
  corrupt_regions: number;
  skipped_bytes: number;
  truncated_tail: number;
  regions: [number, number][];
  malformed_records: number;
  unknown_records: number;
  dropped_records: number;
  dropped_bytes: number;
  end_record: boolean;
  catalog_checked: boolean;
  time_sync_frames: number;
  update_data_frames: number;
  tick_records: number;
  notes: string[];
}

export interface SessionMeta {
  format_version: number;
  protocol_version: number;
  fw_version: number;
  catalog_hash: number;
  config_crc: number;
  logger: string;
  reset_reason: number;
  boot_count: number;
  start_time_us: number;
  config: [string, string][];
}

export interface LinkStats {
  bytes: number;
  packets: number;
  rejected_frames: number;
  lost_packets: number;
  duplicate_packets: number;
  restarts: number;
  last_error: string | null;
}

export interface SessionSummary {
  source: string;
  live: boolean;
  channels: ChannelInfo[];
  time_range: [number, number] | null;
  meta: SessionMeta | null;
  integrity: Integrity;
  link: LinkStats | null;
  revision: number;
  catalog_hash: number;
  protocol_version: number;
  sample_count: number;
}

/** Points of one channel; NaN values are gaps (unavailable samples). */
export interface Window {
  t: Float64Array;
  v: Float64Array;
  decimated: boolean;
}

export interface Readout {
  id: string;
  t_us: number | null;
  value: number | null;
  label: string | null;
  available: boolean;
}

export interface Stats {
  count: number;
  unavailable: number;
  min: number | null;
  max: number | null;
  mean: number | null;
  stddev: number | null;
}

export interface EventRow {
  t_us: number;
  channel: string;
  label: string;
  value: number | null;
}

export interface PortInfo {
  name: string;
  label: string;
  usb: boolean;
}

export type LiveSpec =
  | { kind: "serial"; port: string; baud?: number }
  | { kind: "tcp"; host: string; port: number }
  | { kind: "udp"; port: number }
  | { kind: "demo" };

export interface RecordingStatus {
  path: string;
  bytes: number;
  records: number;
  lost_packets: number;
}

export interface LiveStatus {
  connected: boolean;
  label: string;
  error: string | null;
  link: LinkStats;
  recording: RecordingStatus | null;
  last_packet_ms: number | null;
}

export interface LivePoll {
  status: LiveStatus | null;
  revision: number;
  channel_count: number;
  time_range: [number, number] | null;
  sample_count: number;
}

export interface RemoteLog {
  name: string;
  size: number;
}

export interface Defaults {
  usb_baud: number;
  wifi_host: string;
  wifi_stream_port: number;
  cockpit_udp_port: number;
}

/** Everything the UI needs from the backend. */
export interface Backend {
  readonly native: boolean;
  defaults(): Promise<Defaults>;
  pickLogFile(): Promise<string | null>;
  pickSavePath(defaultName: string, ext: string): Promise<string | null>;
  openLog(path: string, onProgress: (f: number) => void): Promise<SessionSummary>;
  cancelLoad(): Promise<void>;
  openDemo(seconds: number): Promise<SessionSummary>;
  summary(): Promise<SessionSummary | null>;
  windows(ids: string[], t0: number, t1: number, maxPoints: number): Promise<Window[]>;
  /** Evenly strided samples (pairs stay aligned across channels). */
  samples(ids: string[], t0: number, t1: number, maxPoints: number): Promise<Window[]>;
  readouts(ids: string[], t: number): Promise<(Readout | null)[]>;
  stats(ids: string[], t0: number, t1: number): Promise<(Stats | null)[]>;
  events(ids: string[], t0: number, t1: number, limit: number): Promise<EventRow[]>;
  listPorts(): Promise<PortInfo[]>;
  connect(spec: LiveSpec, recordPath: string | null): Promise<SessionSummary>;
  disconnect(): Promise<LiveStatus | null>;
  poll(): Promise<LivePoll>;
  exportCsv(dest: string): Promise<void>;
  centralLogs(host: string): Promise<RemoteLog[]>;
  centralDownload(host: string, name: string, dest: string, onProgress: (bytes: number) => void): Promise<number>;
}

/** Decode `query::encode_windows` output. */
export function decodeWindows(raw: ArrayBuffer | Uint8Array | number[]): Window[] {
  // Tauri returns an ArrayBuffer over its custom protocol, but its postMessage
  // fallback (seen on some Linux WebKitGTK setups) can deliver a plain array.
  const bytes = raw instanceof ArrayBuffer ? new Uint8Array(raw) : raw instanceof Uint8Array ? raw : Uint8Array.from(raw);
  const dv = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  const n = dv.getUint32(0, true);
  const out: Window[] = [];
  let off = 4;
  for (let i = 0; i < n; i++) {
    const len = dv.getUint32(off, true);
    const decimated = dv.getUint32(off + 4, true) !== 0;
    off += 8;
    // Copy into aligned arrays (the offset is not always 8-aligned).
    const t = new Float64Array(len);
    const v = new Float64Array(len);
    for (let k = 0; k < len; k++) t[k] = dv.getFloat64(off + k * 8, true);
    off += len * 8;
    for (let k = 0; k < len; k++) v[k] = dv.getFloat64(off + k * 8, true);
    off += len * 8;
    out.push({ t, v, decimated });
  }
  return out;
}
