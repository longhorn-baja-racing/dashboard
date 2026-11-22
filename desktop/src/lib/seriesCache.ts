// A local cache of several channels around the replay time, so animated
// views can sample values every frame without a backend call per frame.
// It fetches [t - before, t + after] and refetches in the background when
// the time nears an edge or the data changes (live).

import { backend } from "../backend";

interface Series {
  t: Float64Array;
  v: Float64Array;
}

export class SeriesCache {
  private ids: string[] = [];
  private key = "";
  private lo = Infinity;
  private hi = -Infinity;
  private rev = -1;
  private series = new Map<string, Series>();
  private inflight = false;
  private queued: { t: number; rev: number } | null = null;
  /** Bumped after every fetch, so users can rebuild derived geometry. */
  version = 0;
  onUpdate: (() => void) | null = null;

  constructor(
    private before: number,
    private after: number,
    private maxPoints: number,
  ) {}

  setIds(ids: string[]) {
    const key = ids.join("\n");
    if (key === this.key) return;
    this.key = key;
    this.ids = ids;
    this.lo = Infinity;
    this.hi = -Infinity;
  }

  /** Keep `t` well inside the cached span; fetch in the background if not. */
  ensure(t: number, rev: number) {
    if (!this.ids.length || !Number.isFinite(t)) return;
    const span = this.before + this.after;
    const inside = t >= this.lo + this.before * 0.3 && t <= this.hi - this.after * 0.4;
    // New data matters only if it lands in what we show (live: the end).
    const stale = rev !== this.rev && t > this.hi - span * 0.6;
    if (inside && !stale) return;
    if (this.inflight) {
      this.queued = { t, rev };
      return;
    }
    this.inflight = true;
    const ids = this.ids;
    const key = this.key;
    const a = t - this.before;
    const b = t + this.after;
    backend
      .samples(ids, a, b, this.maxPoints)
      .then((ws) => {
        if (key !== this.key) return;
        this.series.clear();
        ws.forEach((w, i) => this.series.set(ids[i], { t: w.t, v: w.v }));
        this.lo = a;
        this.hi = b;
        this.rev = rev;
        this.version++;
        this.onUpdate?.();
      })
      .catch(() => {
        // Keep what we had; the next frame asks again.
      })
      .finally(() => {
        this.inflight = false;
        const q = this.queued;
        this.queued = null;
        if (q) this.ensure(q.t, q.rev);
      });
  }

  get(id: string): Series | undefined {
    return this.series.get(id);
  }

  /** Latest sample at or before t (null when missing or unavailable). */
  at(id: string | undefined, t: number): number | null {
    const s = id ? this.series.get(id) : undefined;
    if (!s || !s.t.length) return null;
    const i = upper(s.t, t) - 1;
    if (i < 0) return null;
    const v = s.v[i];
    return Number.isNaN(v) ? null : v;
  }

  /** Linearly interpolated value at t, for smooth motion between samples. */
  lerp(id: string | undefined, t: number): number | null {
    const s = id ? this.series.get(id) : undefined;
    if (!s || !s.t.length) return null;
    const i = upper(s.t, t);
    if (i === 0) return null;
    if (i >= s.t.length) return Number.isNaN(s.v[s.t.length - 1]) ? null : s.v[s.t.length - 1];
    const t0 = s.t[i - 1];
    const t1 = s.t[i];
    const v0 = s.v[i - 1];
    const v1 = s.v[i];
    if (Number.isNaN(v0)) return null;
    if (Number.isNaN(v1) || t1 <= t0) return v0;
    return v0 + ((v1 - v0) * (t - t0)) / (t1 - t0);
  }
}

/** First index with a[i] > x. */
export function upper(a: Float64Array, x: number): number {
  let lo = 0;
  let hi = a.length;
  while (lo < hi) {
    const m = (lo + hi) >> 1;
    if (a[m] <= x) lo = m + 1;
    else hi = m;
  }
  return lo;
}
