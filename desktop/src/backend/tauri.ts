import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { open, save } from "@tauri-apps/plugin-dialog";
import {
  decodeWindows,
  type Backend,
  type Defaults,
  type EventRow,
  type LivePoll,
  type LiveSpec,
  type LiveStatus,
  type PortInfo,
  type Readout,
  type RemoteLog,
  type SessionSummary,
  type Stats,
  type Window,
} from "./types";

export class TauriBackend implements Backend {
  readonly native = true;

  defaults(): Promise<Defaults> {
    return invoke("defaults");
  }

  async pickLogFile(): Promise<string | null> {
    const p = await open({
      multiple: false,
      directory: false,
      filters: [
        { name: "Firmware logs", extensions: ["lbrlog", "LBRLOG", "lbr", "LBR"] },
        { name: "All files", extensions: ["*"] },
      ],
    });
    return typeof p === "string" ? p : null;
  }

  async pickSavePath(defaultName: string, ext: string): Promise<string | null> {
    const p = await save({ defaultPath: defaultName, filters: [{ name: ext.toUpperCase(), extensions: [ext] }] });
    return p ?? null;
  }

  async openLog(path: string, onProgress: (f: number) => void): Promise<SessionSummary> {
    const un = await listen<{ fraction: number }>("load-progress", (e) => onProgress(e.payload.fraction));
    try {
      return await invoke("open_log", { path });
    } finally {
      un();
    }
  }

  cancelLoad(): Promise<void> {
    return invoke("cancel_load");
  }

  openDemo(seconds: number): Promise<SessionSummary> {
    return invoke("open_demo", { seconds });
  }

  summary(): Promise<SessionSummary | null> {
    return invoke("session_summary");
  }

  async windows(ids: string[], t0: number, t1: number, maxPoints: number): Promise<Window[]> {
    const buf = await invoke<ArrayBuffer | number[]>("channel_windows", { ids, t0, t1, maxPoints });
    return decodeWindows(buf);
  }

  async samples(ids: string[], t0: number, t1: number, maxPoints: number): Promise<Window[]> {
    const buf = await invoke<ArrayBuffer | number[]>("channel_samples", { ids, t0, t1, maxPoints });
    return decodeWindows(buf);
  }

  readouts(ids: string[], t: number): Promise<(Readout | null)[]> {
    return invoke("readouts", { ids, t });
  }

  stats(ids: string[], t0: number, t1: number): Promise<(Stats | null)[]> {
    return invoke("stats", { ids, t0, t1 });
  }

  events(ids: string[], t0: number, t1: number, limit: number): Promise<EventRow[]> {
    return invoke("events", { ids, t0, t1, limit });
  }

  listPorts(): Promise<PortInfo[]> {
    return invoke("list_serial_ports");
  }

  connect(spec: LiveSpec, recordPath: string | null): Promise<SessionSummary> {
    return invoke("connect_live", { spec, recordPath });
  }

  disconnect(): Promise<LiveStatus | null> {
    return invoke("disconnect_live");
  }

  poll(): Promise<LivePoll> {
    return invoke("live_poll");
  }

  exportCsv(dest: string): Promise<void> {
    return invoke("export_csv", { dest });
  }

  centralLogs(host: string): Promise<RemoteLog[]> {
    return invoke("central_logs", { host });
  }

  async centralDownload(host: string, name: string, dest: string, onProgress: (bytes: number) => void): Promise<number> {
    const un = await listen<number>("download-progress", (e) => onProgress(e.payload));
    try {
      return await invoke("central_download", { host, name, dest });
    } finally {
      un();
    }
  }
}
