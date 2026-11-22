import { useEffect, useRef, useState } from "react";
import { backend, type Readout } from "../backend";
import { readoutTime, time, useStore } from "./store";

/** Readouts of `ids` at the hover/cursor time, refreshed at most once a frame.
 *  Changes that arrive while a request is in flight are not lost: the latest
 *  time and ids are fetched again when it finishes. */
export function useReadouts(ids: string[], revision: number): Map<string, Readout> {
  const t = useStore(time, readoutTime);
  const [map, setMap] = useState<Map<string, Readout>>(new Map());
  const key = ids.join("\n");
  const latest = useRef({ t, key });
  latest.current = { t, key };
  const busy = useRef(false);
  const dirty = useRef(false);
  const alive = useRef(true);

  useEffect(() => {
    alive.current = true;
    return () => {
      alive.current = false;
    };
  }, []);

  useEffect(() => {
    dirty.current = true;
    if (busy.current) return;
    busy.current = true;
    (async () => {
      try {
        while (dirty.current && alive.current) {
          dirty.current = false;
          await new Promise((r) => requestAnimationFrame(r));
          const { t: when, key: k } = latest.current;
          const list = k ? k.split("\n") : [];
          if (when === null || list.length === 0) {
            if (alive.current) setMap(new Map());
            continue;
          }
          const rs = await backend.readouts(list, when);
          const m = new Map<string, Readout>();
          rs.forEach((r, i) => r && m.set(list[i], r));
          if (alive.current) setMap(m);
        }
      } catch {
        // A failed read leaves the last values; the next change retries.
      } finally {
        busy.current = false;
      }
    })();
  }, [t, key, revision]);

  return map;
}
