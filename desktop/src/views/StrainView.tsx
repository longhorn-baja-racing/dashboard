// Strain: every strain channel in the session at the replay/hover time, as a
// color-scaled grid with sparklines, or placed on a top view of the car.
// Scales to any number of sensors (8 on the car today; more as they are added).

import { useEffect, useMemo, useRef, useState } from "react";
import { backend, type ChannelInfo, type Window } from "../backend";
import { formatValue } from "../lib/format";
import { useReadouts } from "../lib/readouts";
import { time, useStore } from "../lib/store";
import type { ViewProps } from "./slots";
import { theme } from "../lib/theme";

export function isStrain(c: ChannelInfo): boolean {
  return c.clock === "central" && (c.unit === "microstrain" || /(STRESS|STRAIN)_?\d/i.test(c.name));
}

/** Blue for compression (negative), red for tension (positive). */
function strainColor(v: number | null, range: number): string {
  if (v === null) return "rgba(217,164,65,0.16)";
  const f = Math.max(-1, Math.min(1, v / range));
  const a = 0.12 + Math.abs(f) * 0.78;
  return f >= 0 ? `rgba(217,102,90,${a})` : `rgba(91,143,209,${a})`;
}

function Spark({ w, range }: { w: Window | undefined; range: number }) {
  if (!w || w.t.length < 2) return <svg className="spark" viewBox="0 0 100 24" preserveAspectRatio="none" />;
  const t0 = w.t[0];
  const span = w.t[w.t.length - 1] - t0 || 1;
  let d = "";
  let pen = false;
  for (let i = 0; i < w.t.length; i++) {
    const v = w.v[i];
    if (Number.isNaN(v)) {
      pen = false;
      continue;
    }
    const x = ((w.t[i] - t0) / span) * 100;
    const y = 12 - Math.max(-1, Math.min(1, v / range)) * 11;
    d += `${pen ? "L" : "M"}${x.toFixed(1)},${y.toFixed(1)}`;
    pen = true;
  }
  return (
    <svg className="spark" viewBox="0 0 100 24" preserveAspectRatio="none">
      <line x1="0" x2="100" y1="12" y2="12" stroke="rgba(255,255,255,0.12)" strokeWidth="0.5" />
      <path d={d} fill="none" stroke={theme.text} strokeWidth="1" vectorEffect="non-scaling-stroke" />
    </svg>
  );
}

export function StrainView(props: ViewProps) {
  const { channels, revision, options, onOptions } = props;
  const sensors = useMemo(
    () => channels.filter(isStrain).sort((a, b) => a.id.localeCompare(b.id, undefined, { numeric: true })),
    [channels],
  );
  const ids = useMemo(() => sensors.map((s) => s.id), [sensors]);
  const readouts = useReadouts(ids, revision);
  const view = useStore(time, (s) => s.view);
  const full = useStore(time, (s) => s.full);
  const [wins, setWins] = useState<Map<string, Window>>(new Map());
  const [sessionMax, setSessionMax] = useState(0);
  const mode = (options.mode as string) ?? "grid";
  const labels = (options.labels as Record<string, string>) ?? {};
  const positions = (options.positions as Record<string, [number, number]>) ?? {};
  const fixedRange = (options.range as number) || 0;
  const range = fixedRange || Math.max(100, sessionMax);

  // Sparklines over the visible window.
  useEffect(() => {
    if (!view || ids.length === 0) return;
    const timer = setTimeout(async () => {
      const ws = await backend.windows(ids, view[0], view[1], 60);
      setWins(new Map(ids.map((id, i) => [id, ws[i]])));
    }, 80);
    return () => clearTimeout(timer);
  }, [view, ids, revision]);

  // Color scale: the largest magnitude in the session (unless fixed).
  useEffect(() => {
    if (!full || ids.length === 0) return;
    backend.stats(ids, full[0], full[1]).then((st) => {
      let m = 0;
      for (const s of st) if (s && s.min !== null && s.max !== null) m = Math.max(m, Math.abs(s.min), Math.abs(s.max));
      setSessionMax(m);
    });
  }, [full, ids, revision]);

  const value = (id: string) => {
    const r = readouts.get(id);
    return r && r.available ? r.value : null;
  };
  const name = (c: ChannelInfo) => labels[c.id] || c.name;
  // window.prompt is unreliable in the desktop webview; edit labels inline.
  const [editing, setEditing] = useState<string | null>(null);
  const rename = (c: ChannelInfo) => setEditing(c.id);
  const saveLabel = (id: string, text: string) => {
    setEditing(null);
    onOptions({ ...options, labels: { ...labels, [id]: text.trim() } });
  };
  const labelEditor = (c: ChannelInfo) => (
    <input
      className="label-edit"
      autoFocus
      defaultValue={labels[c.id] ?? ""}
      placeholder={c.name}
      onClick={(e) => e.stopPropagation()}
      onPointerDown={(e) => e.stopPropagation()}
      onBlur={(e) => saveLabel(c.id, e.target.value)}
      onKeyDown={(e) => {
        if (e.key === "Enter") (e.target as HTMLInputElement).blur();
        if (e.key === "Escape") setEditing(null);
      }}
    />
  );

  if (sensors.length === 0) {
    return <div className="panel-empty">No strain channels in this session (looked for unit microstrain or STRESS_n / STRAIN_n names).</div>;
  }

  return (
    <div className="strain-view">
      <div className="view-toolbar">
        <div className="segmented small">
          <button className={mode === "grid" ? "on" : ""} onClick={() => onOptions({ ...options, mode: "grid" })}>Grid</button>
          <button className={mode === "car" ? "on" : ""} onClick={() => onOptions({ ...options, mode: "car" })}>On car</button>
        </div>
        <span className="muted">{sensors.length} sensors</span>
        <span className="slot-spacer" />
        <label className="row small">
          Scale +/-
          <input
            className="num-input"
            type="number"
            placeholder={`auto ${Math.round(Math.max(100, sessionMax))}`}
            value={fixedRange || ""}
            onChange={(e) => onOptions({ ...options, range: Number(e.target.value) || 0 })}
          />
          microstrain
        </label>
        <div className="legend-scale">
          <span>compression</span>
          <div className="scale-bar" />
          <span>tension</span>
        </div>
      </div>
      {mode === "grid" ? (
        <div className="strain-grid">
          {sensors.map((c) => {
            const v = value(c.id);
            const w = wins.get(c.id);
            let peak = 0;
            if (w) for (const x of w.v) if (!Number.isNaN(x)) peak = Math.max(peak, Math.abs(x));
            const r = readouts.get(c.id);
            return (
              <div key={c.id} className="strain-tile" style={{ background: strainColor(v, range) }} onDoubleClick={() => rename(c)} title={`${c.id}\nDouble-click to label where it is mounted.`}>
                <div className="strain-name">{editing === c.id ? labelEditor(c) : name(c)}</div>
                <div className="strain-value">{r && r.t_us !== null && !r.available ? (r.label ?? "n/a") : formatValue(v)}</div>
                <Spark w={w} range={range} />
                <div className="strain-peak">peak {formatValue(peak)}</div>
              </div>
            );
          })}
        </div>
      ) : (
        <CarPlacement
          sensors={sensors}
          positions={positions}
          value={value}
          range={range}
          name={(c) => (editing === c.id ? labelEditor(c) : name(c))}
          onMove={(id, p) => onOptions({ ...options, positions: { ...positions, [id]: p } })}
          onRename={rename}
        />
      )}
    </div>
  );
}

function CarPlacement({
  sensors,
  positions,
  value,
  range,
  name,
  onMove,
  onRename,
}: {
  sensors: ChannelInfo[];
  positions: Record<string, [number, number]>;
  value: (id: string) => number | null;
  range: number;
  name: (c: ChannelInfo) => React.ReactNode;
  onMove: (id: string, p: [number, number]) => void;
  onRename: (c: ChannelInfo) => void;
}) {
  const box = useRef<HTMLDivElement>(null);
  const [drag, setDrag] = useState<{ id: string; p: [number, number] } | null>(null);
  const unplaced = sensors.filter((s) => !positions[s.id]);

  const start = (id: string) => (e: React.PointerEvent) => {
    e.preventDefault();
    const rect = box.current!.getBoundingClientRect();
    const at = (ev: PointerEvent | React.PointerEvent): [number, number] => [
      Math.max(0, Math.min(1, (ev.clientX - rect.left) / rect.width)),
      Math.max(0, Math.min(1, (ev.clientY - rect.top) / rect.height)),
    ];
    let last = at(e);
    const sx = e.clientX;
    const sy = e.clientY;
    let moved = false;
    const move = (ev: PointerEvent) => {
      if (!moved && Math.hypot(ev.clientX - sx, ev.clientY - sy) < 4) return;
      moved = true;
      last = at(ev);
      setDrag({ id, p: last });
    };
    const up = () => {
      window.removeEventListener("pointermove", move);
      window.removeEventListener("pointerup", up);
      setDrag(null);
      if (moved) onMove(id, last);
    };
    window.addEventListener("pointermove", move);
    window.addEventListener("pointerup", up);
  };

  return (
    <div className="placement">
      <div className="placement-car" ref={box}>
        <svg viewBox="0 0 400 640" preserveAspectRatio="xMidYMid meet" className="car-outline">
          {/* Top view, nose up: frame, cage, wheels. */}
          <rect x="90" y="70" width="220" height="500" rx="70" fill={theme.panel} stroke={theme.borderStrong} strokeWidth="2" />
          <path d="M140 120 L260 120 L285 330 L285 520 L115 520 L115 330 Z" fill="none" stroke={theme.faint} strokeWidth="2" />
          <path d="M140 300 L260 300 M130 420 L270 420" stroke={theme.faint} strokeWidth="2" />
          {[
            [40, 120],
            [310, 120],
            [40, 450],
            [310, 450],
          ].map(([x, y], i) => (
            <rect key={i} x={x} y={y} width="50" height="105" rx="12" fill={theme.panel2} stroke={theme.borderStrong} strokeWidth="2" />
          ))}
          <text x="200" y="50" textAnchor="middle" fill={theme.faint} fontSize="14">FRONT</text>
        </svg>
        {sensors
          .filter((s) => positions[s.id] || drag?.id === s.id)
          .map((s) => {
            const p = drag?.id === s.id ? drag.p : positions[s.id];
            const v = value(s.id);
            return (
              <div
                key={s.id}
                className="strain-pin"
                style={{ left: `${p[0] * 100}%`, top: `${p[1] * 100}%`, background: strainColor(v, range) }}
                onPointerDown={start(s.id)}
                onDoubleClick={() => onRename(s)}
                title={`${s.id}\nDrag to move, double-click to label.`}
              >
                <span className="pin-name">{name(s)}</span>
                <span className="pin-value">{formatValue(v)}</span>
              </div>
            );
          })}
      </div>
      <div className="placement-tray">
        <div className="slot-group-title">Not placed ({unplaced.length})</div>
        <p className="slot-tip">Drag a sensor onto the car where it is mounted.</p>
        {unplaced.map((s) => (
          <div key={s.id} className="tray-item" onPointerDown={start(s.id)} style={{ borderLeftColor: strainColor(value(s.id), range) }}>
            <span>{name(s)}</span>
            <span className="mono">{formatValue(value(s.id))}</span>
          </div>
        ))}
      </div>
    </div>
  );
}
