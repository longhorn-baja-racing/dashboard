import { useEffect, useRef } from "react";
import { formatClock } from "../lib/format";
import { clampView, time, useStore } from "../lib/store";
import { theme } from "../lib/theme";

const SPEEDS = [0.1, 0.25, 0.5, 1, 2, 4, 8];

interface Props {
  live: boolean;
}

/** Bottom bar: playback, speed, and a scrubber over the whole session that
 *  shows the visible window (drag it to pan, scroll to zoom). */
export function Timeline({ live }: Props) {
  const full = useStore(time, (s) => s.full);
  const playing = useStore(time, (s) => s.playing);
  const speed = useStore(time, (s) => s.speed);
  const follow = useStore(time, (s) => s.follow);
  const canvas = useRef<HTMLCanvasElement>(null);
  const label = useRef<HTMLSpanElement>(null);

  // Draw on every time change without re-rendering React.
  useEffect(() => {
    const draw = () => {
      const c = canvas.current;
      if (!c) return;
      const s = time.get();
      const dpr = devicePixelRatio;
      const w = c.clientWidth;
      const h = c.clientHeight;
      if (c.width !== w * dpr || c.height !== h * dpr) {
        c.width = w * dpr;
        c.height = h * dpr;
      }
      const ctx = c.getContext("2d")!;
      ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
      ctx.clearRect(0, 0, w, h);
      ctx.fillStyle = theme.bgDeep;
      ctx.fillRect(0, 0, w, h);
      if (label.current) {
        const t = s.hover ?? s.cursor;
        label.current.textContent = s.full
          ? `${t !== null ? formatClock(t - s.full[0]) : "--"} / ${formatClock(s.full[1] - s.full[0])}`
          : "--";
      }
      if (!s.full) return;
      const [f0, f1] = s.full;
      const span = Math.max(1, f1 - f0);
      const x = (t: number) => ((t - f0) / span) * w;
      // Minute ticks.
      ctx.fillStyle = theme.faint;
      ctx.font = "10px system-ui, sans-serif";
      const totalS = span / 1e6;
      const step = [1, 5, 10, 30, 60, 120, 300, 600, 1800, 3600].find((st) => totalS / st < w / 70) ?? 3600;
      for (let sec = 0; sec <= totalS; sec += step) {
        const px = x(f0 + sec * 1e6);
        ctx.fillRect(px, h - 6, 1, 6);
        if (px < w - 40) ctx.fillText(formatClock(sec * 1e6, 0), px + 3, h - 4);
      }
      if (s.view) {
        const a = x(s.view[0]);
        const b = Math.max(a + 2, x(s.view[1]));
        ctx.fillStyle = "rgba(255,255,255,0.07)";
        ctx.fillRect(a, 0, b - a, h);
        ctx.fillStyle = "rgba(255,255,255,0.35)";
        ctx.fillRect(a, 0, 1, h);
        ctx.fillRect(b - 1, 0, 1, h);
      }
      if (s.hover !== null) {
        ctx.fillStyle = "rgba(255,255,255,0.35)";
        ctx.fillRect(x(s.hover), 0, 1, h);
      }
      if (s.cursor !== null) {
        ctx.fillStyle = theme.text;
        ctx.fillRect(x(s.cursor) - 1, 0, 2, h);
      }
    };
    draw();
    const unsub = time.subscribe(() => requestAnimationFrame(draw));
    const ro = new ResizeObserver(draw);
    if (canvas.current) ro.observe(canvas.current);
    return () => {
      unsub();
      ro.disconnect();
    };
  }, []);

  const toTime = (clientX: number) => {
    const s = time.get();
    const r = canvas.current!.getBoundingClientRect();
    if (!s.full) return null;
    const f = Math.min(1, Math.max(0, (clientX - r.left) / r.width));
    return s.full[0] + f * (s.full[1] - s.full[0]);
  };

  const onPointerDown = (e: React.PointerEvent) => {
    const s = time.get();
    const t = toTime(e.clientX);
    if (t === null || !s.full) return;
    (e.target as HTMLElement).setPointerCapture(e.pointerId);
    const inView = !!s.view && e.shiftKey;
    const startView = s.view;
    const startT = t;
    const move = (ev: PointerEvent) => {
      const now = toTime(ev.clientX);
      if (now === null) return;
      if (inView && startView) {
        const d = now - startT;
        time.set({ view: clampView([startView[0] + d, startView[1] + d], time.get().full), follow: false });
      } else {
        time.set({ cursor: now, playing: false });
      }
    };
    if (!inView) move(e.nativeEvent);
    const up = () => {
      window.removeEventListener("pointermove", move);
      window.removeEventListener("pointerup", up);
    };
    window.addEventListener("pointermove", move);
    window.addEventListener("pointerup", up);
  };

  const onWheel = (e: React.WheelEvent) => {
    const s = time.get();
    const t = toTime(e.clientX);
    if (!s.view || t === null) return;
    const f = Math.exp(e.deltaY * 0.002);
    const [a, b] = s.view;
    time.set({ view: clampView([t - (t - a) * f, t + (b - t) * f], s.full) });
  };

  return (
    <div className="timeline">
      <button
        className="tl-btn play"
        title={playing ? "Pause (Space)" : "Play (Space)"}
        disabled={!full}
        onClick={() => {
          const s = time.get();
          if (!s.full) return;
          const atEnd = s.cursor === null || s.cursor >= s.full[1];
          time.set({ playing: !s.playing, cursor: !s.playing && atEnd ? (s.view?.[0] ?? s.full[0]) : s.cursor, follow: false });
        }}
      >
        {playing ? (
          <svg viewBox="0 0 16 16" width="14" height="14"><rect x="3" y="2.5" width="3.5" height="11" rx="1" fill="currentColor" /><rect x="9.5" y="2.5" width="3.5" height="11" rx="1" fill="currentColor" /></svg>
        ) : (
          <svg viewBox="0 0 16 16" width="14" height="14"><path d="M4 2.5v11l9.5-5.5z" fill="currentColor" /></svg>
        )}
      </button>
      <select className="tl-speed" value={speed} onChange={(e) => time.set({ speed: Number(e.target.value) })} title="Playback speed">
        {SPEEDS.map((s) => (
          <option key={s} value={s}>
            {s}x
          </option>
        ))}
      </select>
      <span className="tl-time" ref={label} />
      <canvas className="tl-canvas" ref={canvas} onPointerDown={onPointerDown} onWheel={onWheel} title="Click or drag to set the replay time. Shift+drag pans the visible window; scroll zooms it." />
      <button className="tl-btn" title="Fit the whole session (F)" disabled={!full} onClick={() => full && time.set({ view: full })}>
        <svg viewBox="0 0 16 16" width="14" height="14"><path d="M2 6V2h4M14 6V2h-4M2 10v4h4M14 10v4h-4" fill="none" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round" /></svg>
      </button>
      {live && (
        <button className={`tl-live ${follow ? "on" : ""}`} title="Follow the newest data (L)" onClick={() => time.set({ follow: !follow, playing: false })}>
          <span className="live-dot" /> LIVE
        </button>
      )}
    </div>
  );
}
