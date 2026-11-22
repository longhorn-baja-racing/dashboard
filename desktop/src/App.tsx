import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { backend, type ChannelInfo, type LiveSpec, type LiveStatus, type SessionSummary } from "./backend";
import { ConnectDialog } from "./components/ConnectDialog";
import { EventsPanel } from "./components/EventsPanel";
import { LineGraph, type Axis, type Series } from "./components/LineGraph";
import { SessionPanel } from "./components/SessionPanel";
import { Sidebar } from "./components/Sidebar";
import { Timeline } from "./components/Timeline";
import { ViewBoundary } from "./components/ViewBoundary";
import { nextColor, SERIES_COLORS } from "./lib/colors";
import { formatBytes, formatClock, formatCount } from "./lib/format";
import { clampView, time, type Range } from "./lib/store";
import { CAR_SLOTS, CarView } from "./views/CarView";
import { GAUGE_SLOTS, GaugesView } from "./views/GaugesView";
import { GPS_SLOTS, GpsView } from "./views/GpsView";
import { slotFor, type SlotDef, type SlotMap, type ViewProps } from "./views/slots";
import { StrainView } from "./views/StrainView";

type ViewType = "line" | "car" | "strain" | "gauges" | "gps";

interface GraphTab {
  id: string;
  title: string;
  type?: ViewType;
  series: Series[];
  stats: boolean;
  slots?: SlotMap;
  options?: Record<string, unknown>;
}

const VIEWS: { type: ViewType; title: string; about: string; slots?: SlotDef[]; component?: (p: ViewProps) => React.JSX.Element }[] = [
  { type: "line", title: "Line graph", about: "Signals over time" },
  { type: "car", title: "3D car", about: "Attitude, steering, wheel vectors, suspension", slots: CAR_SLOTS, component: CarView },
  { type: "strain", title: "Strain", about: "Every strain sensor, as a grid or on the car", component: StrainView },
  { type: "gauges", title: "Gauges", about: "RPM, speed, pedals, temps, batteries", slots: GAUGE_SLOTS, component: GaugesView },
  { type: "gps", title: "GPS trace", about: "Where the car went, colored by speed", slots: GPS_SLOTS, component: GpsView },
];

type TabId = string | "session" | "events";

const LAYOUT_KEY = "lbr-telemetry.layout.v1";

function loadLayout(): { tabs: GraphTab[]; active: TabId } {
  try {
    const raw = localStorage.getItem(LAYOUT_KEY);
    if (raw) {
      const v = JSON.parse(raw);
      if (Array.isArray(v.tabs) && v.tabs.length) return v;
    }
  } catch {
    // A missing or unreadable layout just starts fresh.
  }
  return { tabs: [{ id: "g1", title: "Graph 1", series: [], stats: false }], active: "g1" };
}

let tabCounter = Date.now();

export default function App() {
  const [summary, setSummary] = useState<SessionSummary | null>(null);
  const [revision, setRevision] = useState(0);
  const [{ tabs, active }, setLayout] = useState(loadLayout);
  const [connectOpen, setConnectOpen] = useState(false);
  const modalOpen = useRef(false);
  modalOpen.current = connectOpen;
  const [loading, setLoading] = useState<{ label: string; fraction: number } | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [liveStatus, setLiveStatus] = useState<LiveStatus | null>(null);
  const [renaming, setRenaming] = useState<string | null>(null);
  const [addMenu, setAddMenu] = useState(false);
  const summaryRef = useRef(summary);
  summaryRef.current = summary;

  useEffect(() => {
    try {
      localStorage.setItem(LAYOUT_KEY, JSON.stringify({ tabs, active }));
    } catch {
      // Storage can be unavailable; the layout then lasts for this run only.
    }
  }, [tabs, active]);

  const channels = summary?.channels ?? [];
  const channelMap = useMemo(() => new Map<string, ChannelInfo>(channels.map((c) => [c.id, c])), [channels]);
  const activeTab = tabs.find((t) => t.id === active);
  const plotted = useMemo(() => new Set(activeTab?.series.map((s) => s.id) ?? []), [activeTab]);

  const install = useCallback((s: SessionSummary) => {
    setSummary(s);
    setRevision((r) => r + 1);
    const full: Range | null = s.time_range;
    time.set({
      full,
      view: full ? (s.live ? [full[1] - 30e6, full[1]] : full) : null,
      cursor: null,
      hover: null,
      playing: false,
      follow: true,
    });
  }, []);

  const report = (e: unknown) => setError(String(e).replace(/^Error: /, ""));
  useEffect(() => {
    if (!error) return;
    const t = setTimeout(() => setError(null), 12000);
    return () => clearTimeout(t);
  }, [error]);

  // One load at a time: a second Ctrl+O or file drop during a load is ignored.
  const busy = useRef(false);
  // Opening a log stops any live link first; if the open then fails or is
  // cancelled, show what the backend holds now instead of a dead live view.
  const resync = useCallback(async () => {
    const s = await backend.summary();
    setSummary(s ? { ...s } : null);
    setRevision((r) => r + 1);
    if (s && !s.live) time.set({ follow: false });
  }, []);

  const openPath = useCallback(
    async (path: string) => {
      if (busy.current) return;
      busy.current = true;
      const name = path.split(/[\\/]/).pop() ?? path;
      setLoading({ label: name, fraction: 0 });
      try {
        install(await backend.openLog(path, (fraction) => setLoading({ label: name, fraction })));
        setLiveStatus(null);
      } catch (e) {
        if (!String(e).includes("cancelled")) report(e);
        await resync();
      } finally {
        busy.current = false;
        setLoading(null);
      }
    },
    [install, resync],
  );

  const openLog = useCallback(async () => {
    const path = await backend.pickLogFile();
    if (path) await openPath(path);
  }, [openPath]);

  const openDemo = useCallback(async () => {
    if (busy.current) return;
    busy.current = true;
    setLoading({ label: "Generating a 10 minute demo session", fraction: 0.5 });
    try {
      install(await backend.openDemo(600));
      setLiveStatus(null);
      // A useful starting graph for the demo, if the active one is empty.
      setLayout((l) => ({
        ...l,
        tabs: l.tabs.map((t) =>
          t.id === l.active && t.series.length === 0
            ? {
                ...t,
                series: [
                  { id: "powertrain/ENGINE_RPM", axis: "left", color: SERIES_COLORS[0] },
                  { id: "powertrain/CVT_RPM", axis: "left", color: SERIES_COLORS[1] },
                  { id: "driver_input/GAS_PEDAL", axis: "right", color: SERIES_COLORS[2] },
                  { id: "driver_input/BRAKE_PEDAL", axis: "right", color: SERIES_COLORS[3] },
                ],
              }
            : t,
        ),
      }));
    } catch (e) {
      report(e);
      await resync();
    } finally {
      busy.current = false;
      setLoading(null);
    }
  }, [install, resync]);

  const connect = useCallback(
    async (spec: LiveSpec, recordPath: string | null) => {
      install(await backend.connect(spec, recordPath));
    },
    [install],
  );

  const disconnect = useCallback(async () => {
    const st = await backend.disconnect();
    setLiveStatus(st);
    const s = await backend.summary();
    if (s) {
      setSummary({ ...s, live: false });
      setRevision((r) => r + 1);
      time.set({ full: s.time_range, follow: false });
    }
  }, []);

  const exportCsv = useCallback(async () => {
    const base = (summaryRef.current?.source.split(/[\\/]/).pop() ?? "session").replace(/\.[^.]+$/, "");
    const dest = await backend.pickSavePath(`${base}.csv`, "csv");
    if (!dest) return;
    try {
      await backend.exportCsv(dest);
    } catch (e) {
      report(e);
    }
  }, []);

  // Live: poll the backend, extend the time range, follow the newest data.
  useEffect(() => {
    if (!summary?.live) return;
    let stop = false;
    let lastRev = -1;
    let lastChannels = summary.channels.length;
    let lastSummary = performance.now();
    const tick = async () => {
      if (stop) return;
      try {
        const p = await backend.poll();
        setLiveStatus(p.status);
        if (p.revision !== lastRev) {
          lastRev = p.revision;
          if (p.channel_count !== lastChannels || performance.now() - lastSummary > 2000) {
            lastChannels = p.channel_count;
            lastSummary = performance.now();
            const s = await backend.summary();
            if (s) setSummary(s);
          }
          const s = time.get();
          const range = p.time_range;
          if (range) {
            if (s.follow) {
              const span = s.view ? s.view[1] - s.view[0] : 30e6;
              time.set({ full: range, view: [range[1] - span, range[1]] });
            } else {
              time.set({ full: range });
            }
          }
          setRevision((r) => r + 1);
        }
        if (p.status && !p.status.connected) {
          stop = true;
          setSummary((s) => (s ? { ...s, live: false } : s));
          if (p.status.error) report(`Live link ended: ${p.status.error}`);
          return;
        }
      } catch (e) {
        report(e);
      }
      if (!stop) setTimeout(tick, 100);
    };
    tick();
    return () => {
      stop = true;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [summary?.live, summary?.source]);

  // Playback: advance the cursor in real time and keep it in view.
  useEffect(() => {
    let last = performance.now();
    let raf = 0;
    const step = (now: number) => {
      const dt = now - last;
      last = now;
      const s = time.get();
      if (s.playing && s.full && s.cursor !== null) {
        let c = s.cursor + dt * 1000 * s.speed;
        let playing = true;
        if (c >= s.full[1]) {
          c = s.full[1];
          playing = false;
        }
        let view = s.view;
        if (view && (c > view[1] || c < view[0])) {
          const span = view[1] - view[0];
          view = clampView([c - span * 0.1, c + span * 0.9], s.full);
        }
        time.set({ cursor: c, playing, view });
      }
      raf = requestAnimationFrame(step);
    };
    raf = requestAnimationFrame(step);
    return () => cancelAnimationFrame(raf);
  }, []);

  // Keyboard shortcuts.
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      const tag = (e.target as HTMLElement).tagName;
      if (tag === "INPUT" || tag === "SELECT" || tag === "TEXTAREA") return;
      if (modalOpen.current || busy.current) return;
      const s = time.get();
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "o") {
        e.preventDefault();
        openLog();
      } else if (e.key === " " && s.full) {
        e.preventDefault();
        const atEnd = s.cursor === null || s.cursor >= s.full[1];
        time.set({ playing: !s.playing, cursor: !s.playing && atEnd ? (s.view?.[0] ?? s.full[0]) : s.cursor, follow: false });
      } else if (e.key.toLowerCase() === "f" && s.full) {
        time.set({ view: s.full });
      } else if (e.key.toLowerCase() === "l" && summaryRef.current?.live) {
        time.set({ follow: !s.follow });
      } else if ((e.key === "ArrowLeft" || e.key === "ArrowRight") && s.full) {
        const dir = e.key === "ArrowLeft" ? -1 : 1;
        const step = (e.shiftKey ? 1e6 : 0.1e6) * dir;
        const c = Math.min(s.full[1], Math.max(s.full[0], (s.cursor ?? s.view?.[0] ?? s.full[0]) + step));
        time.set({ cursor: c, playing: false });
      }
    };
    // A focused button would also act on Space (on key up); the shortcut owns it.
    const onKeyUp = (e: KeyboardEvent) => {
      if (modalOpen.current) return;
      if (e.key === " " && (e.target as HTMLElement).tagName === "BUTTON") e.preventDefault();
    };
    window.addEventListener("keydown", onKey);
    window.addEventListener("keyup", onKeyUp);
    return () => {
      window.removeEventListener("keydown", onKey);
      window.removeEventListener("keyup", onKeyUp);
    };
  }, [openLog]);

  // Drop a log file onto the window to open it.
  useEffect(() => {
    if (!backend.native) return;
    let un: (() => void) | undefined;
    let gone = false;
    import("@tauri-apps/api/webview").then(({ getCurrentWebview }) =>
      getCurrentWebview()
        .onDragDropEvent((e) => {
          if (e.payload.type === "drop" && e.payload.paths.length) openPath(e.payload.paths[0]);
        })
        .then((f) => {
          // Cleanup may already have run (React StrictMode mounts twice).
          if (gone) f();
          else un = f;
        }),
    );
    return () => {
      gone = true;
      un?.();
    };
  }, [openPath]);

  // Tabs and series.
  const updateTab = (id: string, f: (t: GraphTab) => GraphTab) => setLayout((l) => ({ ...l, tabs: l.tabs.map((t) => (t.id === id ? f(t) : t)) }));
  const addSeries = (tabId: string, channel: string, axis: Axis) => {
    const kind = channelMap.get(channel)?.kind;
    if (kind === "text" || kind === "event") {
      setError(`${channel} holds messages, not numbers: see it in the Events tab.`);
      return;
    }
    updateTab(tabId, (t) =>
      t.series.some((s) => s.id === channel)
        ? { ...t, series: t.series.map((s) => (s.id === channel ? { ...s, axis } : s)) }
        : { ...t, series: [...t.series, { id: channel, axis, color: nextColor(t.series.map((s) => s.color)) }] },
    );
  };
  const addTab = (type: ViewType = "line") => {
    const id = `g${++tabCounter}`;
    const def = VIEWS.find((v) => v.type === type)!;
    setAddMenu(false);
    setLayout((l) => {
      const same = l.tabs.filter((t) => (t.type ?? "line") === type).length;
      const title = type === "line" ? `Graph ${same + 1}` : same ? `${def.title} ${same + 1}` : def.title;
      return { tabs: [...l.tabs, { id, title, type, series: [], stats: false, slots: {}, options: {} }], active: id };
    });
  };
  // Clicking a signal: plot it on a line graph, or put it in the slot it fits.
  const onSidebarAdd = (id: string, axis: Axis) => {
    if (!activeTab) return;
    const type = activeTab.type ?? "line";
    if (type === "line") return addSeries(activeTab.id, id, axis);
    const def = VIEWS.find((v) => v.type === type);
    if (!def?.slots) return;
    const k = slotFor(def.slots, id, activeTab.slots ?? {});
    if (k) updateTab(activeTab.id, (t) => ({ ...t, slots: { ...(t.slots ?? {}), [k]: id } }));
    else setError(`${id} does not fit any slot of the ${def.title} view; drag it onto a slot.`);
  };
  const closeTab = (id: string) =>
    setLayout((l) => {
      const rest = l.tabs.filter((t) => t.id !== id);
      const tabs2 = rest.length ? rest : [{ id: `g${++tabCounter}`, title: "Graph 1", series: [], stats: false }];
      return { tabs: tabs2, active: l.active === id ? tabs2[tabs2.length - 1].id : l.active };
    });
  const setActive = (id: TabId) => setLayout((l) => ({ ...l, active: id }));

  const live = !!summary?.live;
  const link = liveStatus?.link ?? summary?.link ?? null;
  const fresh = liveStatus?.last_packet_ms !== null && liveStatus?.last_packet_ms !== undefined && liveStatus.last_packet_ms < 1000;
  const warnings = summary
    ? summary.integrity.corrupt_regions + summary.integrity.malformed_records + (summary.integrity.truncated_tail ? 1 : 0) + (summary.integrity.dropped_records ? 1 : 0) + (link?.lost_packets ? 1 : 0)
    : 0;

  return (
    <div className="app">
      <header className="toolbar">
        <div className="brand">
          <span className="brand-mark">
            <svg viewBox="0 0 1024 1024" width="16" height="16">
              <path d="M180 720 L330 560 L440 620 L560 380 L670 470 L844 250" stroke="#fff" strokeWidth="110" fill="none" strokeLinecap="round" strokeLinejoin="round" />
            </svg>
          </span>
          <span>LBR Telemetry</span>
        </div>
        <button className="btn" onClick={openLog} disabled={!backend.native} title="Open an .lbrlog session log (Ctrl+O)">
          Open log
        </button>
        {live ? (
          <button className="btn danger" onClick={disconnect}>Disconnect</button>
        ) : (
          <button className="btn" onClick={() => setConnectOpen(true)}>Connect</button>
        )}
        <button className="btn ghost" onClick={openDemo} title="Generate a fictional 10 minute session">
          Demo
        </button>
        {summary && !live && backend.native && !summary.source.startsWith("Demo") && (
          <button className="btn ghost" onClick={exportCsv} title="Export as lbr-csv, identical to the firmware's lbr_decode.py csv">
            Export CSV
          </button>
        )}
        <div className="toolbar-spacer" />
        {summary && (
          <div className={`source-pill ${live ? "live" : ""}`} title={summary.source}>
            {live && <span className={`live-dot ${fresh ? "fresh" : "stale"}`} />}
            <span className="source-name">{live ? liveStatus?.label ?? summary.source : summary.source.split(/[\\/]/).pop()}</span>
            {warnings > 0 && (
              <button className="warn-badge" onClick={() => setActive("session")} title="See the integrity report">
                {warnings} issue{warnings > 1 ? "s" : ""}
              </button>
            )}
          </div>
        )}
      </header>

      <div className="main">
        <Sidebar channels={channels} revision={revision} plotted={plotted} onAdd={onSidebarAdd} />
        <section className="workspace">
          <nav className="tabs">
            {tabs.map((t) => (
              <div key={t.id} className={`tab ${active === t.id ? "on" : ""}`} onClick={() => setActive(t.id)} onDoubleClick={() => setRenaming(t.id)}>
                {renaming === t.id ? (
                  <input
                    autoFocus
                    defaultValue={t.title}
                    onBlur={(e) => {
                      updateTab(t.id, (x) => ({ ...x, title: e.target.value || x.title }));
                      setRenaming(null);
                    }}
                    onKeyDown={(e) => e.key === "Enter" && (e.target as HTMLInputElement).blur()}
                  />
                ) : (
                  <span>{t.title}</span>
                )}
                <button
                  className="tab-close"
                  title="Close tab"
                  onClick={(e) => {
                    e.stopPropagation();
                    closeTab(t.id);
                  }}
                >
                  <svg viewBox="0 0 16 16" width="10" height="10"><path d="M4 4l8 8M12 4l-8 8" fill="none" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" /></svg>
                </button>
              </div>
            ))}
            <div className="tab-add-wrap">
              <button className="tab-add" onClick={() => setAddMenu((m) => !m)} title="New tab">
                <svg viewBox="0 0 16 16" width="12" height="12"><path d="M8 3v10M3 8h10" fill="none" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" /></svg>
              </button>
              {addMenu && (
                <>
                  <div className="menu-scrim" onClick={() => setAddMenu(false)} />
                  <div className="menu">
                    {VIEWS.map((v) => (
                      <button key={v.type} className="menu-item" onClick={() => addTab(v.type)}>
                        <strong>{v.title}</strong>
                        <span>{v.about}</span>
                      </button>
                    ))}
                  </div>
                </>
              )}
            </div>
            <div className="tabs-spacer" />
            {summary && activeTab && active === activeTab.id && (activeTab.type ?? "line") === "line" && (
              <label className="tab-toggle" title="Min, max and mean over the visible window">
                <input type="checkbox" checked={activeTab.stats} onChange={(e) => updateTab(activeTab.id, (t) => ({ ...t, stats: e.target.checked }))} />
                Stats
              </label>
            )}
            <div className={`tab fixed ${active === "events" ? "on" : ""}`} onClick={() => setActive("events")}>
              Events
            </div>
            <div className={`tab fixed ${active === "session" ? "on" : ""}`} onClick={() => setActive("session")}>
              Session
            </div>
          </nav>
          <div className="tab-body">
            <ViewBoundary key={active}>
            {!summary && active !== "session" && active !== "events" ? (
              <Welcome onOpen={openLog} onConnect={() => setConnectOpen(true)} onDemo={openDemo} native={backend.native} />
            ) : active === "session" ? (
              <SessionPanel summary={summary} />
            ) : active === "events" ? (
              <EventsPanel channels={channels} revision={revision} />
            ) : activeTab && (activeTab.type ?? "line") !== "line" ? (
              (() => {
                const View = VIEWS.find((v) => v.type === activeTab.type)!.component!;
                return (
                  <View
                    key={activeTab.id}
                    channels={channels}
                    channelMap={channelMap}
                    revision={revision}
                    slots={activeTab.slots ?? {}}
                    options={activeTab.options ?? {}}
                    onSlots={(slots) => updateTab(activeTab.id, (t) => ({ ...t, slots }))}
                    onOptions={(options) => updateTab(activeTab.id, (t) => ({ ...t, options }))}
                  />
                );
              })()
            ) : activeTab ? (
              <LineGraph
                key={activeTab.id}
                series={activeTab.series}
                channels={channelMap}
                revision={revision}
                showStats={activeTab.stats}
                onDrop={(id, axis) => addSeries(activeTab.id, id, axis)}
                onRemove={(id) => updateTab(activeTab.id, (t) => ({ ...t, series: t.series.filter((s) => s.id !== id) }))}
                onAxis={(id, axis) => addSeries(activeTab.id, id, axis)}
              />
            ) : null}
            </ViewBoundary>
          </div>
          <Timeline live={live} />
        </section>
      </div>

      <footer className="statusbar">
        {summary ? (
          <>
            <span>{channels.length} signals</span>
            <span>{formatCount(summary.sample_count)} samples</span>
            {summary.time_range && <span>{formatClock(summary.time_range[1] - summary.time_range[0], 1)}</span>}
            {link && (
              <span className={link.lost_packets || link.rejected_frames ? "warn" : ""}>
                {formatCount(link.packets)} packets, {link.lost_packets} lost, {link.rejected_frames} rejected
              </span>
            )}
            {liveStatus?.recording && (
              <span className={live ? "rec" : ""}>
                {live ? "REC" : "Saved"} {liveStatus.recording.path.split(/[\\/]/).pop()} {formatBytes(liveStatus.recording.bytes)}
              </span>
            )}
          </>
        ) : (
          <span>No session</span>
        )}
        <span className="statusbar-spacer" />
        <span className="muted">Protocol v{summary?.protocol_version ?? 5}</span>
      </footer>

      {loading && (
        <div className="loading">
          <div className="loading-card">
            <div className="loading-title">Reading {loading.label}</div>
            <div className="progress">
              <div className="progress-bar" style={{ width: `${Math.round(loading.fraction * 100)}%` }} />
            </div>
            <button className="btn ghost" onClick={() => backend.cancelLoad()}>Cancel</button>
          </div>
        </div>
      )}
      {error && (
        <div className="toast" role="alert">
          <span>{error}</span>
          <button className="icon-btn" onClick={() => setError(null)} title="Dismiss">
            <svg viewBox="0 0 16 16" width="12" height="12"><path d="M4 4l8 8M12 4l-8 8" fill="none" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round" /></svg>
          </button>
        </div>
      )}
      {connectOpen && <ConnectDialog onClose={() => setConnectOpen(false)} onConnect={connect} onOpenLog={openPath} />}
    </div>
  );
}

function Welcome({ onOpen, onConnect, onDemo, native }: { onOpen: () => void; onConnect: () => void; onDemo: () => void; native: boolean }) {
  return (
    <div className="welcome">
      <h1>Open a session</h1>
      <p className="muted">Read an SD card log, stream from the car, or try a demo.</p>
      <div className="welcome-cards">
        <button className="welcome-card" onClick={onOpen} disabled={!native}>
          <span className="wc-icon"><svg viewBox="0 0 16 16" width="18" height="18"><path d="M2 4.5A1.5 1.5 0 0 1 3.5 3H6l1.5 1.5h5A1.5 1.5 0 0 1 14 6v5.5a1.5 1.5 0 0 1-1.5 1.5h-9A1.5 1.5 0 0 1 2 11.5z" fill="none" stroke="currentColor" strokeWidth="1.4" strokeLinejoin="round" /></svg></span>
          <strong>Open log file</strong>
          <span>.lbrlog from the SD card, a live recording, or a WiFi download. You can also drop a file on the window.</span>
          <kbd>Ctrl+O</kbd>
        </button>
        <button className="welcome-card" onClick={onConnect}>
          <span className="wc-icon"><svg viewBox="0 0 16 16" width="18" height="18"><path d="M3 10a7 7 0 0 1 10 0M5 12a4 4 0 0 1 6 0" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" /><circle cx="8" cy="13.6" r="1" fill="currentColor" /><path d="M1 7.6a10 10 0 0 1 14 0" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" /></svg></span>
          <strong>Connect live</strong>
          <span>USB serial, the car's WiFi, TCP over Ethernet, or UDP.</span>
        </button>
        <button className="welcome-card" onClick={onDemo}>
          <span className="wc-icon"><svg viewBox="0 0 16 16" width="18" height="18"><path d="M2 12l3.5-4 2.5 2 3-5L14 9" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" strokeLinejoin="round" /></svg></span>
          <strong>Demo session</strong>
          <span>10 minutes of fictional data, encoded exactly like the firmware's logs.</span>
        </button>
      </div>
      {!native && <p className="muted small">Browser preview: file and hardware access need the desktop app (npm run tauri dev).</p>}
    </div>
  );
}
