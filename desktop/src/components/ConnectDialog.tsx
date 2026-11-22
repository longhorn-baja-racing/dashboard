import { useEffect, useRef, useState } from "react";
import { backend, type Defaults, type LiveSpec, type PortInfo, type RemoteLog } from "../backend";
import { formatBytes } from "../lib/format";

type Tab = "usb" | "wifi" | "tcp" | "udp" | "demo";

interface Props {
  onClose: () => void;
  onConnect: (spec: LiveSpec, recordPath: string | null) => Promise<void>;
  onOpenLog: (path: string) => void;
}

function stamp(): string {
  const d = new Date();
  const p = (n: number) => String(n).padStart(2, "0");
  return `${d.getFullYear()}${p(d.getMonth() + 1)}${p(d.getDate())}-${p(d.getHours())}${p(d.getMinutes())}${p(d.getSeconds())}`;
}

export function ConnectDialog({ onClose, onConnect, onOpenLog }: Props) {
  const [tab, setTab] = useState<Tab>("usb");
  const [defaults, setDefaults] = useState<Defaults | null>(null);
  const [ports, setPorts] = useState<PortInfo[]>([]);
  const [port, setPort] = useState("");
  const [baud, setBaud] = useState(921600);
  const [host, setHost] = useState("192.168.4.1");
  const [tcpPort, setTcpPort] = useState(5760);
  const [udpPort, setUdpPort] = useState(47801);
  const [record, setRecord] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [logs, setLogs] = useState<RemoteLog[] | null>(null);
  const [download, setDownload] = useState<{ name: string; bytes: number; size: number } | null>(null);
  // Closing the dialog abandons a pending "download and open".
  const closed = useRef(false);
  useEffect(() => {
    // StrictMode runs cleanup once at mount in dev; set it again here.
    closed.current = false;
    return () => {
      closed.current = true;
    };
  }, []);

  const refreshPorts = async () => {
    const p = await backend.listPorts();
    setPorts(p);
    if (!p.find((x) => x.name === port)) setPort(p[0]?.name ?? "");
  };

  useEffect(() => {
    backend.defaults().then((d) => {
      setDefaults(d);
      setBaud(d.usb_baud);
      setHost(d.wifi_host);
      setTcpPort(d.wifi_stream_port);
      setUdpPort(d.cockpit_udp_port);
    });
    refreshPorts();
    const onKey = (e: KeyboardEvent) => e.key === "Escape" && onClose();
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const connect = async () => {
    let spec: LiveSpec;
    switch (tab) {
      case "usb":
        if (!port) return setError("No serial port selected.");
        spec = { kind: "serial", port, baud };
        break;
      case "wifi":
        spec = { kind: "tcp", host, port: tcpPort };
        break;
      case "tcp":
        spec = { kind: "tcp", host, port: tcpPort };
        break;
      case "udp":
        spec = { kind: "udp", port: udpPort };
        break;
      default:
        spec = { kind: "demo" };
    }
    let recordPath: string | null = null;
    if (record && tab !== "demo") {
      recordPath = await backend.pickSavePath(`live-${stamp()}.lbrlog`, "lbrlog");
      if (!recordPath) return;
    }
    setBusy(true);
    setError(null);
    try {
      await onConnect(spec, recordPath);
      onClose();
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  };

  const fetchLogs = async () => {
    setBusy(true);
    setError(null);
    try {
      setLogs(await backend.centralLogs(host));
    } catch (e) {
      setError(String(e));
      setLogs(null);
    } finally {
      setBusy(false);
    }
  };

  const downloadLog = async (log: RemoteLog) => {
    const dest = await backend.pickSavePath(log.name, "lbrlog");
    if (!dest) return;
    setError(null);
    setDownload({ name: log.name, bytes: 0, size: log.size });
    try {
      await backend.centralDownload(host, log.name, dest, (bytes) => !closed.current && setDownload({ name: log.name, bytes, size: log.size }));
      if (closed.current) return;
      setDownload(null);
      onClose();
      onOpenLog(dest);
    } catch (e) {
      setError(String(e));
      setDownload(null);
    }
  };

  const tabs: [Tab, string][] = [
    ["usb", "USB serial"],
    ["wifi", "WiFi (car)"],
    ["tcp", "TCP / Ethernet"],
    ["udp", "UDP"],
    ["demo", "Demo"],
  ];

  return (
    <div className="modal-backdrop" onMouseDown={(e) => e.target === e.currentTarget && onClose()}>
      <div className="modal" role="dialog" aria-label="Connect">
        <div className="modal-head">
          <h2>Connect to live data</h2>
          <button className="icon-btn" onClick={onClose} title="Close (Esc)">
            <svg viewBox="0 0 16 16" width="14" height="14"><path d="M4 4l8 8M12 4l-8 8" fill="none" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round" /></svg>
          </button>
        </div>
        <div className="segmented">
          {tabs.map(([k, label]) => (
            <button key={k} className={tab === k ? "on" : ""} onClick={() => setTab(k)}>
              {label}
            </button>
          ))}
        </div>

        <div className="modal-body">
          {tab === "usb" && (
            <>
              <p className="hint">The Central streams every CAN frame on its USB cable at {defaults?.usb_baud ?? 921600} baud. Read-only: nothing is sent to the car.</p>
              <label className="field">
                <span>Port</span>
                <div className="row">
                  <select value={port} onChange={(e) => setPort(e.target.value)}>
                    {ports.length === 0 && <option value="">No serial ports found</option>}
                    {ports.map((p) => (
                      <option key={p.name} value={p.name}>
                        {p.label}
                      </option>
                    ))}
                  </select>
                  <button className="btn" onClick={refreshPorts}>Refresh</button>
                </div>
              </label>
              <label className="field">
                <span>Baud</span>
                <input type="number" value={baud} onChange={(e) => setBaud(Number(e.target.value))} />
              </label>
            </>
          )}

          {tab === "wifi" && (
            <>
              <p className="hint">Join the Central's access point (lbr-central), then stream live data or download session logs from its SD card.</p>
              <label className="field">
                <span>Central address</span>
                <input value={host} onChange={(e) => setHost(e.target.value)} spellCheck={false} />
              </label>
              <label className="field">
                <span>Stream port</span>
                <input type="number" value={tcpPort} onChange={(e) => setTcpPort(Number(e.target.value))} />
              </label>
              <div className="subsection">
                <div className="row between">
                  <strong>Logs on the car</strong>
                  <button className="btn" onClick={fetchLogs} disabled={busy}>List logs</button>
                </div>
                {logs && logs.length === 0 && <p className="hint">No session logs on the card.</p>}
                {logs && logs.length > 0 && (
                  <div className="log-list">
                    {logs.map((l) => (
                      <div className="log-row" key={l.name}>
                        <span className="mono">{l.name}</span>
                        <span className="muted">{formatBytes(l.size)}</span>
                        <button className="btn small" disabled={!!download} onClick={() => downloadLog(l)}>Download and open</button>
                      </div>
                    ))}
                  </div>
                )}
                {download && (
                  <div className="progress">
                    <div className="progress-bar" style={{ width: `${download.size ? (100 * download.bytes) / download.size : 0}%` }} />
                    <span>{download.name}: {formatBytes(download.bytes)} of {formatBytes(download.size)}</span>
                  </div>
                )}
              </div>
            </>
          )}

          {tab === "tcp" && (
            <>
              <p className="hint">Any host that serves the live packet stream (COBS frames) over TCP, for example the Central on a wired or bridged network.</p>
              <label className="field">
                <span>Host</span>
                <input value={host} onChange={(e) => setHost(e.target.value)} spellCheck={false} />
              </label>
              <label className="field">
                <span>Port</span>
                <input type="number" value={tcpPort} onChange={(e) => setTcpPort(Number(e.target.value))} />
              </label>
            </>
          )}

          {tab === "udp" && (
            <>
              <p className="hint">Listen for transport packets, one per datagram (the cockpit link broadcasts on port {defaults?.cockpit_udp_port ?? 47801}).</p>
              <label className="field">
                <span>Listen port</span>
                <input type="number" value={udpPort} onChange={(e) => setUdpPort(Number(e.target.value))} />
              </label>
            </>
          )}

          {tab === "demo" && <p className="hint">A simulated Central streaming fictional data in real time, through the same packet decoder as a real link.</p>}

          {tab !== "demo" && backend.native && (
            <label className="check">
              <input type="checkbox" checked={record} onChange={(e) => setRecord(e.target.checked)} />
              <span>Record to an .lbrlog file while connected</span>
            </label>
          )}
          {error && <div className="error">{error}</div>}
        </div>
        <div className="modal-foot">
          <button className="btn ghost" onClick={onClose}>Cancel</button>
          <button className="btn primary" onClick={connect} disabled={busy}>
            {busy ? "Connecting..." : "Connect"}
          </button>
        </div>
      </div>
    </div>
  );
}
