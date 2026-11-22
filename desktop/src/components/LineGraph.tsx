import { useEffect, useRef, useState } from "react";
import uPlot from "uplot";
import "uplot/dist/uPlot.min.css";
import { backend, type ChannelInfo, type Stats, type Window } from "../backend";
import { formatAxisTime, formatValue } from "../lib/format";
import { useReadouts } from "../lib/readouts";
import { clampView, time, type Range } from "../lib/store";
import { readoutText } from "./Sidebar";
import { theme } from "../lib/theme";

export type Axis = "left" | "right";

export interface Series {
  id: string;
  axis: Axis;
  color: string;
}

interface Props {
  series: Series[];
  channels: Map<string, ChannelInfo>;
  revision: number;
  showStats: boolean;
  onDrop: (id: string, axis: Axis) => void;
  onRemove: (id: string) => void;
  onAxis: (id: string, axis: Axis) => void;
}

const MIME = "application/x-lbr-channel";
// Neutral, so it never reads as a data series (one series color is orange).
const CURSOR_COLOR = "rgba(255,255,255,0.85)";

type YData = (number | null | undefined)[];

/** Align windows on one x array (seconds since `origin`). A series' own NaN
 *  samples become null (a gap); x values it lacks become undefined (spanned). */
function sortedWindow(w: Window): Window {
  for (let i = 1; i < w.t.length; i++) {
    if (w.t[i] < w.t[i - 1]) {
      const idx = Array.from(w.t, (_, k) => k).sort((a, b) => w.t[a] - w.t[b]);
      return { t: Float64Array.from(idx, (k) => w.t[k]), v: Float64Array.from(idx, (k) => w.v[k]), decimated: w.decimated };
    }
  }
  return w;
}

function align(input: Window[], origin: number): [number[], ...YData[]] {
  const wins = input.map(sortedWindow);
  let total = 0;
  for (const w of wins) total += w.t.length;
  const all = new Float64Array(total);
  let o = 0;
  for (const w of wins) {
    all.set(w.t, o);
    o += w.t.length;
  }
  all.sort();
  const xs: number[] = [];
  for (let i = 0; i < all.length; i++) if (i === 0 || all[i] !== all[i - 1]) xs.push(all[i]);
  const ys: YData[] = wins.map((w) => {
    const y: YData = new Array(xs.length);
    let k = 0;
    for (let i = 0; i < w.t.length; i++) {
      while (xs[k] < w.t[i]) k++;
      const v = w.v[i];
      y[k] = Number.isNaN(v) ? null : v;
    }
    return y;
  });
  return [xs.map((x) => (x - origin) / 1e6), ...ys];
}

function shortName(c: ChannelInfo | undefined, id: string): string {
  if (!c) return id;
  const [path, clock] = id.split("@");
  const rest = path.split("/").slice(1).join("/");
  return `${c.node}/${rest}${clock ? ` (${clock})` : ""}`;
}

export function LineGraph({ series, channels, revision, showStats, onDrop, onRemove, onAxis }: Props) {
  const wrap = useRef<HTMLDivElement>(null);
  const plotEl = useRef<HTMLDivElement>(null);
  const plot = useRef<uPlot | null>(null);
  const [dropSide, setDropSide] = useState<Axis | null>(null);
  const [stats, setStats] = useState<(Stats | null)[]>([]);
  const ids = series.map((s) => s.id);
  const idKey = ids.join("\n");
  const readouts = useReadouts(ids, revision);
  const hasRight = series.some((s) => s.axis === "right");
  const configKey = series.map((s) => `${s.id}|${s.axis}|${s.color}|${channels.get(s.id)?.kind}`).join(",");

  // (Re)create the plot when the series set or axes change.
  useEffect(() => {
    const el = plotEl.current;
    if (!el) return;
    const origin = () => time.get().full?.[0] ?? 0;
    const stepped = uPlot.paths.stepped!({ align: 1 });
    const axisStyle = {
      stroke: theme.muted,
      grid: { stroke: theme.grid, width: 1 },
      ticks: { stroke: theme.gridStrong, width: 1, size: 4 },
      font: "11px var(--mono)",
      labelFont: "11px var(--sans)",
    };
    const opts: uPlot.Options = {
      width: el.clientWidth || 600,
      height: el.clientHeight || 300,
      pxAlign: 0,
      legend: { show: false },
      cursor: {
        drag: { x: true, y: false, setScale: false },
        points: { size: 6, width: 1.5 },
        focus: { prox: 24 },
      },
      focus: { alpha: 0.35 },
      scales: { x: { time: false }, left: { auto: true }, right: { auto: true } },
      axes: [
        {
          ...axisStyle,
          values: (u, splits) => {
            const span = (u.scales.x.max ?? 1) - (u.scales.x.min ?? 0);
            return splits.map((s) => formatAxisTime(s, span));
          },
          space: 80,
        },
        { ...axisStyle, scale: "left", size: 64, values: (_u, splits) => splits.map((v) => formatValue(v)) },
        ...(hasRight
          ? [{ ...axisStyle, scale: "right", side: 1, size: 64, grid: { show: false }, values: (_u: uPlot, splits: number[]) => splits.map((v) => formatValue(v)) }]
          : []),
      ],
      series: [
        {},
        ...series.map((s) => {
          const kind = channels.get(s.id)?.kind;
          const discrete = kind === "boolean" || kind === "status";
          return {
            label: s.id,
            stroke: s.color,
            width: 1.5,
            scale: s.axis,
            spanGaps: false,
            points: { show: false },
            ...(discrete ? { paths: stepped } : {}),
          } as uPlot.Series;
        }),
      ],
      hooks: {
        setCursor: [
          (u) => {
            const left = u.cursor.left;
            if (left === undefined || left < 0) time.set({ hover: null });
            else time.set({ hover: origin() + u.posToVal(left, "x") * 1e6 });
          },
        ],
        setSelect: [
          (u) => {
            if (u.select.width > 4) {
              const a = origin() + u.posToVal(u.select.left, "x") * 1e6;
              const b = origin() + u.posToVal(u.select.left + u.select.width, "x") * 1e6;
              time.set({ view: clampView([a, b], time.get().full), follow: false });
            }
            u.setSelect({ left: 0, top: 0, width: 0, height: 0 }, false);
          },
        ],
        draw: [
          (u) => {
            const c = time.get().cursor;
            if (c === null) return;
            const x = u.valToPos((c - origin()) / 1e6, "x", true);
            if (x < u.bbox.left || x > u.bbox.left + u.bbox.width) return;
            const ctx = u.ctx;
            ctx.save();
            ctx.strokeStyle = CURSOR_COLOR;
            ctx.lineWidth = 1.5 * devicePixelRatio;
            ctx.beginPath();
            ctx.moveTo(Math.round(x) + 0.5, u.bbox.top);
            ctx.lineTo(Math.round(x) + 0.5, u.bbox.top + u.bbox.height);
            ctx.stroke();
            ctx.restore();
          },
        ],
      },
    };
    const u = new uPlot(opts, [[], ...series.map(() => [])] as unknown as uPlot.AlignedData, el);
    plot.current = u;

    // Wheel: zoom around the mouse; horizontal scroll pans.
    const over = u.over;
    const onWheel = (e: WheelEvent) => {
      e.preventDefault();
      const s = time.get();
      if (!s.view) return;
      const [a, b] = s.view;
      const span = b - a;
      const rect = over.getBoundingClientRect();
      const frac = Math.min(1, Math.max(0, (e.clientX - rect.left) / rect.width));
      if (Math.abs(e.deltaX) > Math.abs(e.deltaY)) {
        const d = (e.deltaX / rect.width) * span;
        time.set({ view: clampView([a + d, b + d], s.full), follow: false });
        return;
      }
      const f = Math.exp(e.deltaY * 0.0015);
      const anchor = a + frac * span;
      time.set({ view: clampView([anchor - (anchor - a) * f, anchor + (b - anchor) * f], s.full) });
    };
    // Click (no drag) selects a time.
    let downX = 0;
    const onDown = (e: MouseEvent) => (downX = e.clientX);
    const onUp = (e: MouseEvent) => {
      if (Math.abs(e.clientX - downX) < 3 && u.cursor.left !== undefined && u.cursor.left >= 0) {
        time.set({ cursor: origin() + u.posToVal(u.cursor.left, "x") * 1e6, playing: false });
      }
    };
    const onDbl = () => {
      const s = time.get();
      if (s.full) time.set({ view: s.full, follow: true });
    };
    over.addEventListener("wheel", onWheel, { passive: false });
    over.addEventListener("mousedown", onDown);
    over.addEventListener("mouseup", onUp);
    over.addEventListener("dblclick", onDbl);

    const ro = new ResizeObserver(() => {
      if (el.clientWidth > 0 && el.clientHeight > 0) u.setSize({ width: el.clientWidth, height: el.clientHeight });
    });
    ro.observe(el);
    return () => {
      ro.disconnect();
      over.removeEventListener("wheel", onWheel);
      u.destroy();
      plot.current = null;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [configKey, hasRight]);

  // Fetch data for the visible window whenever it, the series or the data change.
  useEffect(() => {
    let seq = 0;
    let scheduled = false;
    let lastKey = "";
    const fetchNow = async () => {
      scheduled = false;
      const u = plot.current;
      const s = time.get();
      if (!u || !s.view) return;
      const [a, b] = s.view;
      const origin = s.full?.[0] ?? 0;
      const my = ++seq;
      const list = idKey ? idKey.split("\n") : [];
      const wins = list.length ? await backend.windows(list, a, b, Math.max(200, Math.round(u.width))) : [];
      if (my !== seq || plot.current !== u) return;
      const data = list.length ? align(wins, origin) : [[]];
      u.batch(() => {
        u.setData(data as unknown as uPlot.AlignedData, true);
        u.setScale("x", { min: (a - origin) / 1e6, max: (b - origin) / 1e6 });
      });
    };
    const schedule = () => {
      const s = time.get();
      const key = `${s.view?.[0]},${s.view?.[1]},${s.cursor}`;
      if (key === lastKey) return;
      const viewChanged = key.split(",").slice(0, 2).join() !== lastKey.split(",").slice(0, 2).join();
      lastKey = key;
      if (!viewChanged) {
        plot.current?.redraw(false, false);
        return;
      }
      if (scheduled) return;
      scheduled = true;
      requestAnimationFrame(fetchNow);
    };
    lastKey = "";
    schedule();
    const unsub = time.subscribe(schedule);
    return () => {
      seq++;
      unsub();
    };
  }, [idKey, revision, configKey]);

  // Interval statistics for the visible window.
  useEffect(() => {
    if (!showStats || !idKey) return;
    let timer: number | undefined;
    const run = () => {
      clearTimeout(timer);
      timer = window.setTimeout(async () => {
        const v = time.get().view;
        if (v) setStats(await backend.stats(idKey.split("\n"), v[0], v[1]));
      }, 120);
    };
    run();
    const unsub = time.subscribe(run);
    return () => {
      clearTimeout(timer);
      unsub();
    };
  }, [showStats, idKey, revision]);

  const side = (e: React.DragEvent): Axis => {
    const r = wrap.current!.getBoundingClientRect();
    return e.clientX - r.left < r.width / 2 ? "left" : "right";
  };

  const legend = (axis: Axis) =>
    series
      .map((s, i) => ({ s, i }))
      .filter(({ s }) => s.axis === axis)
      .map(({ s, i }) => {
        const c = channels.get(s.id);
        const r = readouts.get(s.id);
        const st = stats[i];
        return (
          <div className="legend-item" key={s.id} title={s.id}>
            <span className="swatch" style={{ background: s.color }} />
            <span className="legend-name">{shortName(c, s.id)}</span>
            <span className={`legend-value ${r && r.t_us !== null && !r.available ? "unavailable" : ""}`}>
              {c ? readoutText(c, r) : "missing"}
            </span>
            {showStats && st && (
              <span className="legend-stats">
                min {formatValue(st.min)} / max {formatValue(st.max)} / mean {formatValue(st.mean)}
                {st.unavailable ? ` / ${st.unavailable} n/a` : ""}
              </span>
            )}
            <button className="icon-btn" title={axis === "left" ? "Move to right axis" : "Move to left axis"} onClick={() => onAxis(s.id, axis === "left" ? "right" : "left")}>
              <svg viewBox="0 0 16 16" width="12" height="12"><path d="M3 5h9l-2.5-2.5M13 11H4l2.5 2.5" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" strokeLinejoin="round" /></svg>
            </button>
            <button className="icon-btn" title="Remove" onClick={() => onRemove(s.id)}>
              <svg viewBox="0 0 16 16" width="12" height="12"><path d="M4 4l8 8M12 4l-8 8" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" /></svg>
            </button>
          </div>
        );
      });

  return (
    <div
      className="graph"
      ref={wrap}
      onDragOver={(e) => {
        if (!e.dataTransfer.types.includes(MIME)) return;
        e.preventDefault();
        setDropSide(side(e));
      }}
      onDragLeave={() => setDropSide(null)}
      onDrop={(e) => {
        const id = e.dataTransfer.getData(MIME);
        setDropSide(null);
        if (id) onDrop(id, side(e));
      }}
    >
      <div className="legend">
        <div className="legend-col">{legend("left")}</div>
        {hasRight && <div className="legend-col right">{legend("right")}</div>}
      </div>
      <div className="plot" ref={plotEl} />
      {series.length === 0 && (
        <div className="graph-empty">
          <div className="graph-empty-title">Drag signals here</div>
          <div>or click one in the sidebar. Shift+click puts it on the right axis.</div>
          <div className="graph-empty-hints">Scroll to zoom, drag to zoom to a range, double-click to fit, click to set the cursor.</div>
        </div>
      )}
      {dropSide && (
        <div className={`drop-zone ${dropSide}`}>
          <span>{dropSide === "left" ? "Left axis" : "Right axis"}</span>
        </div>
      )}
    </div>
  );
}

export type { Range };
