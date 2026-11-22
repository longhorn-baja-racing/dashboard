// GPS trace: where the car went, colored by speed, with the car at the
// replay/hover time. No map: positions are meters from the first fix.

import { useEffect, useMemo, useRef, useState } from "react";
import { backend, type Window } from "../backend";
import { displayUnit, formatValue } from "../lib/format";
import { useReadouts } from "../lib/readouts";
import { time, useStore } from "../lib/store";
import { autoAssign, dropHandlers, SlotPanel, slotValue, type SlotDef, type ViewProps } from "./slots";
import { theme } from "../lib/theme";

export const GPS_SLOTS: SlotDef[] = [
  { key: "lat", label: "Latitude", group: "Position", match: [/\/GPS_LATITUDE$/] },
  { key: "lon", label: "Longitude", group: "Position", match: [/\/GPS_LONGITUDE$/] },
  { key: "speed", label: "Speed (color)", group: "Motion", match: [/\/GPS_SPEED$/, /output\/Vehicle\/SpeedKph$/] },
  { key: "course", label: "Course (heading)", group: "Motion", match: [/\/GPS_COURSE$/] },
];

interface Track {
  t: Float64Array;
  x: Float64Array;
  y: Float64Array;
  speed: Float64Array | null;
  lat0: number;
  lon0: number;
  scale: number;
}

function speedColor(f: number): string {
  if (!Number.isFinite(f)) return theme.faint;
  // Blue (slow) -> green -> yellow -> red (fast).
  const stops = [
    [79, 179, 255],
    [95, 211, 154],
    [255, 216, 77],
    [255, 92, 108],
  ];
  const x = Math.max(0, Math.min(0.999, f)) * (stops.length - 1);
  const i = Math.floor(x);
  const k = x - i;
  const c = stops[i].map((v, j) => Math.round(v + (stops[i + 1][j] - v) * k));
  return `rgb(${c[0]},${c[1]},${c[2]})`;
}

export function GpsView(props: ViewProps) {
  const { channels, channelMap, revision, slots, onSlots } = props;
  const canvas = useRef<HTMLCanvasElement>(null);
  const [track, setTrack] = useState<Track | null>(null);
  const [cam, setCam] = useState({ cx: 0, cy: 0, ppm: 2 });
  const [, setSize] = useState(0);

  // Redraw when the canvas changes size (window resize, slot panel toggled).
  useEffect(() => {
    const c = canvas.current;
    if (!c) return;
    const ro = new ResizeObserver(() => setSize((n) => n + 1));
    ro.observe(c);
    return () => ro.disconnect();
  }, []);
  const fitted = useRef(false);
  const full = useStore(time, (s) => s.full);
  const viewWin = useStore(time, (s) => s.view);
  const ids = useMemo(() => [...new Set(Object.values(slots).filter((x): x is string => !!x))], [slots]);
  const readouts = useReadouts(ids, revision);
  const v = (k: string) => slotValue(slots, readouts, k);

  useEffect(() => {
    if (Object.keys(slots).length === 0 && channels.length) onSlots(autoAssign(GPS_SLOTS, channels, {}));
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [channels.length]);

  // Whole-session track.
  useEffect(() => {
    const { lat, lon, speed } = slots;
    if (!full || !lat || !lon) {
      setTrack(null);
      return;
    }
    const scale = /1e-?7/.test(channelMap.get(lat)?.unit ?? "") ? 1e-7 : 1;
    const want = [lat, lon, ...(speed ? [speed] : [])];
    backend.samples(want, full[0], full[1], 20000).then((ws: Window[]) => {
      const [wl, wo, ws2] = ws;
      const n = Math.min(wl.t.length, wo.t.length);
      let lat0 = NaN;
      let lon0 = NaN;
      for (let i = 0; i < n; i++) {
        if (!Number.isNaN(wl.v[i]) && !Number.isNaN(wo.v[i])) {
          lat0 = wl.v[i] * scale;
          lon0 = wo.v[i] * scale;
          break;
        }
      }
      if (Number.isNaN(lat0)) return setTrack(null);
      const kx = 111320 * Math.cos((lat0 * Math.PI) / 180);
      const x = new Float64Array(n);
      const y = new Float64Array(n);
      for (let i = 0; i < n; i++) {
        x[i] = (wo.v[i] * scale - lon0) * kx;
        y[i] = (wl.v[i] * scale - lat0) * 110540;
      }
      let sp: Float64Array | null = null;
      if (ws2) {
        // Speed at each track point (nearest earlier sample).
        sp = new Float64Array(n);
        let k = 0;
        for (let i = 0; i < n; i++) {
          while (k + 1 < ws2.t.length && ws2.t[k + 1] <= wl.t[i]) k++;
          sp[i] = ws2.t.length ? ws2.v[k] : NaN;
        }
      }
      setTrack({ t: wl.t.slice(0, n), x, y, speed: sp, lat0, lon0, scale });
    });
  }, [slots, full, revision, channelMap]);

  // A new session gets fitted again.
  useEffect(() => {
    fitted.current = false;
  }, [full?.[0]]);

  // Fit the track once it first appears.
  useEffect(() => {
    if (!track || fitted.current || !canvas.current) return;
    fitted.current = true;
    fit();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [track]);

  const fit = () => {
    const c = canvas.current;
    if (!track || !c) return;
    let x0 = Infinity, x1 = -Infinity, y0 = Infinity, y1 = -Infinity;
    for (let i = 0; i < track.x.length; i++) {
      if (Number.isNaN(track.x[i])) continue;
      x0 = Math.min(x0, track.x[i]); x1 = Math.max(x1, track.x[i]);
      y0 = Math.min(y0, track.y[i]); y1 = Math.max(y1, track.y[i]);
    }
    const ppm = Math.min(c.clientWidth / Math.max(20, x1 - x0), c.clientHeight / Math.max(20, y1 - y0)) * 0.85;
    setCam({ cx: (x0 + x1) / 2, cy: (y0 + y1) / 2, ppm });
  };

  // Draw.
  const lat = v("lat");
  const lon = v("lon");
  const course = v("course");
  useEffect(() => {
    const c = canvas.current;
    if (!c) return;
    const dpr = devicePixelRatio;
    const w = c.clientWidth;
    const h = c.clientHeight;
    c.width = w * dpr;
    c.height = h * dpr;
    const ctx = c.getContext("2d")!;
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    ctx.fillStyle = theme.bg;
    ctx.fillRect(0, 0, w, h);
    const X = (x: number) => w / 2 + (x - cam.cx) * cam.ppm;
    const Y = (y: number) => h / 2 - (y - cam.cy) * cam.ppm;
    // Grid with a spacing that suits the zoom.
    const step = [1, 2, 5, 10, 20, 50, 100, 200, 500, 1000].find((s) => s * cam.ppm > 60) ?? 1000;
    ctx.strokeStyle = theme.grid;
    ctx.lineWidth = 1;
    ctx.beginPath();
    for (let gx = Math.floor((cam.cx - w / 2 / cam.ppm) / step) * step; X(gx) < w; gx += step) {
      ctx.moveTo(Math.round(X(gx)) + 0.5, 0);
      ctx.lineTo(Math.round(X(gx)) + 0.5, h);
    }
    for (let gy = Math.floor((cam.cy - h / 2 / cam.ppm) / step) * step; Y(gy) > 0; gy += step) {
      ctx.moveTo(0, Math.round(Y(gy)) + 0.5);
      ctx.lineTo(w, Math.round(Y(gy)) + 0.5);
    }
    ctx.stroke();
    // Scale bar.
    ctx.fillStyle = theme.muted;
    ctx.fillRect(16, h - 22, step * cam.ppm, 2);
    ctx.font = "11px system-ui";
    ctx.fillText(`${step} m`, 16, h - 28);
    if (!track) return;
    let vmax = 1;
    if (track.speed) for (const s of track.speed) if (!Number.isNaN(s)) vmax = Math.max(vmax, s);
    const inView = (t: number) => !viewWin || (t >= viewWin[0] && t <= viewWin[1]);
    ctx.lineCap = "round";
    for (let i = 1; i < track.x.length; i++) {
      if ([track.x[i], track.x[i - 1], track.y[i], track.y[i - 1]].some(Number.isNaN)) continue;
      const on = inView(track.t[i]);
      ctx.strokeStyle = track.speed ? speedColor(track.speed[i] / vmax) : theme.blue;
      ctx.globalAlpha = on ? 1 : 0.25;
      ctx.lineWidth = on ? 3 : 2;
      ctx.beginPath();
      ctx.moveTo(X(track.x[i - 1]), Y(track.y[i - 1]));
      ctx.lineTo(X(track.x[i]), Y(track.y[i]));
      ctx.stroke();
    }
    ctx.globalAlpha = 1;
    // The car now.
    if (lat !== null && lon !== null) {
      const px = X((lon * track.scale - track.lon0) * 111320 * Math.cos((track.lat0 * Math.PI) / 180));
      const py = Y((lat * track.scale - track.lat0) * 110540);
      ctx.save();
      ctx.translate(px, py);
      if (course !== null) ctx.rotate((course * Math.PI) / 180);
      ctx.fillStyle = theme.accent;
      ctx.strokeStyle = theme.bg;
      ctx.lineWidth = 2;
      ctx.beginPath();
      ctx.moveTo(0, -13);
      ctx.lineTo(8, 9);
      ctx.lineTo(0, 4);
      ctx.lineTo(-8, 9);
      ctx.closePath();
      ctx.fill();
      ctx.stroke();
      ctx.restore();
    }
  });

  // Pan and zoom.
  const onWheel = (e: React.WheelEvent) => {
    const c = canvas.current!;
    const r = c.getBoundingClientRect();
    const mx = e.clientX - r.left - r.width / 2;
    const my = e.clientY - r.top - r.height / 2;
    const f = Math.exp(-e.deltaY * 0.0015);
    setCam((k) => {
      const wx = k.cx + mx / k.ppm;
      const wy = k.cy - my / k.ppm;
      const ppm = Math.max(0.02, Math.min(200, k.ppm * f));
      return { ppm, cx: wx - mx / ppm, cy: wy + my / ppm };
    });
  };
  const onDown = (e: React.PointerEvent) => {
    const sx = e.clientX;
    const sy = e.clientY;
    const start = cam;
    const move = (ev: PointerEvent) => setCam({ ...start, cx: start.cx - (ev.clientX - sx) / start.ppm, cy: start.cy + (ev.clientY - sy) / start.ppm });
    const up = () => {
      window.removeEventListener("pointermove", move);
      window.removeEventListener("pointerup", up);
    };
    window.addEventListener("pointermove", move);
    window.addEventListener("pointerup", up);
  };

  return (
    <div className="view-wrap" {...dropHandlers(GPS_SLOTS, props)}>
      <div className="view-main">
        <canvas className="gps-canvas" ref={canvas} onWheel={onWheel} onPointerDown={onDown} onDoubleClick={fit} />
        <div className="hud hud-tl">
          <div className="hud-row"><span>Speed</span><b>{formatValue(v("speed"), slots.speed ? displayUnit(slots.speed, channelMap.get(slots.speed)?.unit ?? "") : "")}</b></div>
          <div className="hud-row"><span>Course</span><b>{formatValue(course, "deg")}</b></div>
          <div className="hud-note">{track ? "Meters from the first fix. Bright: the visible time window. Double-click to fit." : "Assign latitude and longitude to draw the trace."}</div>
        </div>
      </div>
      <SlotPanel slots={GPS_SLOTS} values={slots} channels={channelMap} readouts={readouts} onChange={onSlots} onAuto={() => onSlots(autoAssign(GPS_SLOTS, channels, slots))} />
    </div>
  );
}
