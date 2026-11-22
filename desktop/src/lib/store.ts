import { useSyncExternalStore } from "react";

/** A tiny observable store, so fast-changing state (cursor, view window)
 *  only re-renders the components that read it. */
export interface Store<T> {
  get(): T;
  set(patch: Partial<T> | ((s: T) => Partial<T>)): void;
  subscribe(listener: () => void): () => void;
}

export function createStore<T extends object>(initial: T): Store<T> {
  let state = initial;
  const listeners = new Set<() => void>();
  return {
    get: () => state,
    set(patch) {
      const p = typeof patch === "function" ? patch(state) : patch;
      let changed = false;
      for (const k in p) {
        if (!Object.is((state as Record<string, unknown>)[k], (p as Record<string, unknown>)[k])) {
          changed = true;
          break;
        }
      }
      if (!changed) return;
      state = { ...state, ...p };
      listeners.forEach((l) => l());
    },
    subscribe(l) {
      listeners.add(l);
      return () => listeners.delete(l);
    },
  };
}

/** Read a slice of a store; the selector must return a primitive or a stable reference. */
export function useStore<T, U>(store: Store<T>, select: (s: T) => U): U {
  return useSyncExternalStore(store.subscribe, () => select(store.get()));
}

export type Range = readonly [number, number];

export interface TimeState {
  /** Whole session on the shared clock, microseconds. */
  full: Range | null;
  /** Visible window, microseconds. */
  view: Range | null;
  /** Selected time (playback position), microseconds. */
  cursor: number | null;
  /** Time under the mouse in any graph, microseconds. */
  hover: number | null;
  playing: boolean;
  speed: number;
  /** Keep the view pinned to the newest live data. */
  follow: boolean;
}

export const time = createStore<TimeState>({
  full: null,
  view: null,
  cursor: null,
  hover: null,
  playing: false,
  speed: 1,
  follow: true,
});

/** The time readouts should show: hover, else the cursor, else the view's end. */
export function readoutTime(s: TimeState): number | null {
  return s.hover ?? s.cursor ?? (s.view ? s.view[1] : null);
}

export function clampView(view: Range, full: Range | null, minSpan = 1000): Range {
  let [a, b] = view;
  if (b - a < minSpan) {
    const m = (a + b) / 2;
    a = m - minSpan / 2;
    b = m + minSpan / 2;
  }
  if (!full) return [a, b];
  const span = Math.min(b - a, Math.max(full[1] - full[0], minSpan));
  if (a < full[0]) {
    a = full[0];
    b = a + span;
  }
  if (b > full[1]) {
    b = full[1];
    a = b - span;
  }
  return [a, b];
}
