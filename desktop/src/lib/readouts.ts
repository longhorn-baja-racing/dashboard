import { useEffect, useRef, useState } from "react";
import { backend, type Readout } from "../backend";
import { readoutTime, time, useStore } from "./store";

/** Readouts of `ids` at the hover/cursor time, refreshed at most once a frame. */
export function useReadouts(ids: string[], revision: number): Map<string, Readout> {
  const t = useStore(time, readoutTime);
  const [map, setMap] = useState<Map<string, Readout>>(new Map());
  const key = ids.join("\n");
  const pending = useRef(false);
  const latest = useRef({ t, key });
  latest.current = { t, key };

  useEffect(() => {
    if (pending.current) return;
    pending.current = true;
    requestAnimationFrame(async () => {
      const { t: when, key: k } = latest.current;
      const list = k ? k.split("\n") : [];
      try {
        if (when === null || list.length === 0) {
          setMap(new Map());
        } else {
          const rs = await backend.readouts(list, when);
          const m = new Map<string, Readout>();
          rs.forEach((r, i) => r && m.set(list[i], r));
          setMap(m);
        }
      } finally {
        pending.current = false;
      }
    });
  }, [t, key, revision]);

  return map;
}
