// Slots: named placeholders a view reads its data from. Fill one by dragging
// a signal onto it, or drag a whole group (a node such as corner_fl, or
// derived/chassis) onto the view to fill every slot it matches at once.

import { useState } from "react";
import type { ChannelInfo, Readout } from "../backend";
import { readoutText } from "../components/Sidebar";

export const CHANNEL_MIME = "application/x-lbr-channel";
export const GROUP_MIME = "application/x-lbr-group";

export interface SlotDef {
  key: string;
  label: string;
  /** Section heading in the slot panel. */
  group: string;
  /** Channel id patterns tried in order by Auto and by group drops. */
  match: RegExp[];
  hint?: string;
}

export type SlotMap = Record<string, string | undefined>;

/** Fill empty (or, with `overwrite`, all) slots from channels, by pattern. */
export function autoAssign(slots: SlotDef[], channels: ChannelInfo[], current: SlotMap, overwrite = false, prefix = ""): SlotMap {
  const out: SlotMap = { ...current };
  // A node group also brings its derived signals (corner_fl/ -> derived/corner_fl/).
  const node = prefix.replace(/\/$/, "").split("/").pop() ?? "";
  const inGroup = (id: string) => !prefix || id.startsWith(prefix) || (node !== "" && id.startsWith(`derived/${node}/`));
  const pool = channels.filter((c) => inGroup(c.id) && c.clock === "central");
  for (const s of slots) {
    if (out[s.key] && !overwrite) continue;
    for (const re of s.match) {
      const hit = pool.find((c) => re.test(c.id));
      if (hit) {
        out[s.key] = hit.id;
        break;
      }
    }
  }
  return out;
}

/** The slot a single dropped channel best fits, if any. */
export function slotFor(slots: SlotDef[], id: string, current: SlotMap): string | null {
  const fits = slots.filter((s) => s.match.some((re) => re.test(id)));
  return (fits.find((s) => !current[s.key]) ?? fits[0])?.key ?? null;
}

interface PanelProps {
  slots: SlotDef[];
  values: SlotMap;
  channels: Map<string, ChannelInfo>;
  readouts: Map<string, Readout>;
  onChange: (next: SlotMap) => void;
  onAuto: () => void;
}

export function SlotPanel({ slots, values, channels, readouts, onChange, onAuto }: PanelProps) {
  const [over, setOver] = useState<string | null>(null);
  const [collapsed, setCollapsed] = useState(false);
  const groups = [...new Set(slots.map((s) => s.group))];
  const filled = slots.filter((s) => values[s.key]).length;

  if (collapsed) {
    return (
      <div className="slot-panel collapsed">
        <button className="btn small" onClick={() => setCollapsed(false)} title="Show the data slots">
          Slots {filled}/{slots.length}
        </button>
      </div>
    );
  }

  return (
    <div className="slot-panel">
      <div className="slot-head">
        <strong>Data slots</strong>
        <span className="muted small">{filled}/{slots.length}</span>
        <span className="slot-spacer" />
        <button className="btn small" onClick={onAuto} title="Fill empty slots from the catalog names">Auto</button>
        <button className="btn small ghost" onClick={() => onChange({})} title="Clear every slot">Clear</button>
        <button className="icon-btn" onClick={() => setCollapsed(true)} title="Hide">
          <svg viewBox="0 0 16 16" width="12" height="12"><path d="M10 3l-5 5 5 5" fill="none" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round" /></svg>
        </button>
      </div>
      <p className="slot-tip">Drag a signal onto a slot, or drag a group (like corner_fl) onto the view.</p>
      <div className="slot-list">
        {groups.map((g) => (
          <div key={g} className="slot-group">
            <div className="slot-group-title">{g}</div>
            {slots
              .filter((s) => s.group === g)
              .map((s) => {
                const id = values[s.key];
                const c = id ? channels.get(id) : undefined;
                return (
                  <div
                    key={s.key}
                    className={`slot ${id ? "filled" : ""} ${over === s.key ? "over" : ""} ${id && !c ? "missing" : ""}`}
                    title={s.hint ?? (id ? id : "Empty: drop a signal here")}
                    onDragOver={(e) => {
                      if (!e.dataTransfer.types.includes(CHANNEL_MIME)) return;
                      e.preventDefault();
                      e.stopPropagation();
                      setOver(s.key);
                    }}
                    onDragLeave={() => setOver(null)}
                    onDrop={(e) => {
                      const ch = e.dataTransfer.getData(CHANNEL_MIME);
                      setOver(null);
                      if (!ch) return;
                      e.preventDefault();
                      e.stopPropagation();
                      onChange({ ...values, [s.key]: ch });
                    }}
                  >
                    <span className="slot-label">{s.label}</span>
                    <span className="slot-channel">{id ? (c ? id : `${id} (not in session)`) : "drop a signal"}</span>
                    {c && <span className="slot-value">{readoutText(c, readouts.get(c.id))}</span>}
                    {id && (
                      <button className="icon-btn" title="Clear" onClick={() => onChange({ ...values, [s.key]: undefined })}>
                        <svg viewBox="0 0 16 16" width="10" height="10"><path d="M4 4l8 8M12 4l-8 8" fill="none" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" /></svg>
                      </button>
                    )}
                  </div>
                );
              })}
          </div>
        ))}
      </div>
    </div>
  );
}

/** Numeric reading of a slot at the readout time (null when missing/unavailable). */
export function slotValue(values: SlotMap, readouts: Map<string, Readout>, key: string): number | null {
  const id = values[key];
  if (!id) return null;
  const r = readouts.get(id);
  return r && r.available ? r.value : null;
}

/** Common props every slot view receives. */
export interface ViewProps {
  channels: ChannelInfo[];
  channelMap: Map<string, ChannelInfo>;
  revision: number;
  slots: SlotMap;
  options: Record<string, unknown>;
  onSlots: (next: SlotMap) => void;
  onOptions: (next: Record<string, unknown>) => void;
}

/** Make a view element accept group drops (fills its slots) and channel drops. */
export function dropHandlers(slots: SlotDef[], props: ViewProps) {
  return {
    onDragOver: (e: React.DragEvent) => {
      if (e.dataTransfer.types.includes(GROUP_MIME) || e.dataTransfer.types.includes(CHANNEL_MIME)) e.preventDefault();
    },
    onDrop: (e: React.DragEvent) => {
      const group = e.dataTransfer.getData(GROUP_MIME);
      const ch = e.dataTransfer.getData(CHANNEL_MIME);
      if (group) {
        e.preventDefault();
        props.onSlots(autoAssign(slots, props.channels, props.slots, true, group));
      } else if (ch) {
        const k = slotFor(slots, ch, props.slots);
        if (k) {
          e.preventDefault();
          props.onSlots({ ...props.slots, [k]: ch });
        }
      }
    },
  };
}
