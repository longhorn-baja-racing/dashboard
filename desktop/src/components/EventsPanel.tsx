import { useEffect, useMemo, useState } from "react";
import { backend, type ChannelInfo, type EventRow } from "../backend";
import { formatClock } from "../lib/format";
import { clampView, time } from "../lib/store";

interface Props {
  channels: ChannelInfo[];
  revision: number;
}

/** Firmware log lines, events, faults, commands and raw frames in time order. */
export function EventsPanel({ channels, revision }: Props) {
  const [rows, setRows] = useState<EventRow[]>([]);
  const [filter, setFilter] = useState("");
  const ids = useMemo(() => channels.filter((c) => c.kind === "event" || c.kind === "text").map((c) => c.id), [channels]);

  useEffect(() => {
    const full = time.get().full;
    if (!full || ids.length === 0) {
      setRows([]);
      return;
    }
    backend.events(ids, full[0], full[1], 20000).then(setRows);
  }, [ids, revision]);

  const f = filter.trim().toLowerCase();
  const shown = f ? rows.filter((r) => r.label.toLowerCase().includes(f) || r.channel.toLowerCase().includes(f)) : rows;
  const origin = time.get().full?.[0] ?? 0;

  const jump = (t: number) => {
    const s = time.get();
    const span = s.view ? s.view[1] - s.view[0] : 10e6;
    time.set({ cursor: t, playing: false, follow: false, view: clampView([t - span / 2, t + span / 2], s.full) });
  };

  return (
    <div className="events-panel">
      <div className="events-head">
        <input type="search" placeholder={`Filter ${rows.length} events and messages`} value={filter} onChange={(e) => setFilter(e.target.value)} spellCheck={false} />
      </div>
      <div className="events-table">
        {shown.length === 0 && <div className="panel-empty">No events or messages.</div>}
        {shown.map((r, i) => {
          const fault = r.channel.endsWith("/FAULT") || r.label.startsWith("E (") || r.label.startsWith("W (");
          return (
            <div key={i} className={`event-row ${fault ? "fault" : ""}`} onClick={() => jump(r.t_us)} title="Jump to this time">
              <span className="mono muted">{formatClock(r.t_us - origin)}</span>
              <span className="event-channel">{r.channel.replace(/\/(text|EVENT|FAULT)$/, (_, k) => ` ${k.toLowerCase()}`)}</span>
              <span className="event-label mono">
                {r.label}
                {r.value !== null && r.value !== 0 && (r.channel.endsWith("EVENT") || r.channel.endsWith("FAULT")) ? ` (${r.value})` : ""}
              </span>
            </div>
          );
        })}
      </div>
    </div>
  );
}
