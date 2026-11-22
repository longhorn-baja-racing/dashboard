import { memo, useMemo, useState } from "react";
import type { ChannelInfo, Readout } from "../backend";
import { groupColor } from "../lib/colors";
import { statusLabel } from "../lib/firmware";
import { displayUnit, formatCount, formatValue } from "../lib/format";
import { useReadouts } from "../lib/readouts";

interface Node {
  key: string;
  label: string;
  children: Map<string, Node>;
  channel?: ChannelInfo;
}

function buildTree(channels: ChannelInfo[], filter: string): Node {
  const root: Node = { key: "", label: "", children: new Map() };
  const f = filter.trim().toLowerCase();
  for (const c of channels) {
    if (f && !c.id.toLowerCase().includes(f) && !c.description.toLowerCase().includes(f)) continue;
    const [path, clock] = c.id.split("@");
    const parts = path.split("/");
    let node = root;
    parts.forEach((p, i) => {
      const last = i === parts.length - 1;
      const label = last && clock ? `${p} (${clock})` : p;
      const key = last ? c.id : parts.slice(0, i + 1).join("/") + "/";
      let child = node.children.get(label);
      if (!child) {
        child = { key, label, children: new Map() };
        node.children.set(label, child);
      }
      if (last) child.channel = c;
      node = child;
    });
  }
  return root;
}

function sortedChildren(n: Node): Node[] {
  // Groups first, then signals; both alphabetical.
  return [...n.children.values()].sort((a, b) => {
    const ga = a.channel ? 1 : 0;
    const gb = b.channel ? 1 : 0;
    return ga - gb || a.label.localeCompare(b.label, undefined, { numeric: true });
  });
}

export function readoutText(c: ChannelInfo, r: Readout | undefined): string {
  if (!r || r.t_us === null) return "";
  if (!r.available) return r.label ?? "n/a";
  if (c.kind === "event" || c.kind === "text") return r.label ?? "";
  if (c.kind === "boolean") return r.value ? "true" : "false";
  if (c.kind === "status") {
    const named = r.value !== null ? statusLabel(c.id, r.value) : null;
    return named ?? r.label ?? formatValue(r.value);
  }
  return formatValue(r.value, displayUnit(c.id, c.unit));
}

interface Props {
  channels: ChannelInfo[];
  revision: number;
  plotted: Set<string>;
  onAdd: (id: string, axis: "left" | "right") => void;
}

export const Sidebar = memo(function Sidebar({ channels, revision, plotted, onAdd }: Props) {
  const [filter, setFilter] = useState("");
  const [open, setOpen] = useState<Set<string>>(() => new Set());
  const tree = useMemo(() => buildTree(channels, filter), [channels, filter]);
  const searching = filter.trim() !== "";

  // Signals currently visible in the tree get live readouts.
  const visible: string[] = [];
  const rows: { node: Node; depth: number }[] = [];
  const walk = (n: Node, depth: number) => {
    for (const c of sortedChildren(n)) {
      rows.push({ node: c, depth });
      if (c.channel) visible.push(c.channel.id);
      else if (searching || open.has(c.key)) walk(c, depth + 1);
    }
  };
  walk(tree, 0);
  const readouts = useReadouts(visible.slice(0, 300), revision);

  const toggle = (key: string) =>
    setOpen((s) => {
      const n = new Set(s);
      if (n.has(key)) n.delete(key);
      else n.add(key);
      return n;
    });

  return (
    <aside className="sidebar">
      <div className="sidebar-search">
        <input
          type="search"
          placeholder={`Search ${channels.length} signals`}
          value={filter}
          onChange={(e) => setFilter(e.target.value)}
          spellCheck={false}
        />
      </div>
      <div className="tree" role="tree">
        {rows.length === 0 && (
          <div className="tree-empty">{channels.length ? "No signal matches." : "Open a log or connect to see signals."}</div>
        )}
        {rows.map(({ node, depth }) => {
          const c = node.channel;
          if (!c) {
            const isOpen = searching || open.has(node.key);
            return (
              <div
                key={node.key}
                className="tree-row group"
                style={{ paddingLeft: 10 + depth * 14 }}
                onClick={() => toggle(node.key)}
                draggable
                onDragStart={(e) => {
                  e.dataTransfer.setData("application/x-lbr-group", node.key);
                  e.dataTransfer.effectAllowed = "copy";
                }}
                title={`${node.key}\nDrag onto a 3D car, gauges or GPS view to fill its slots from this group.`}
                role="treeitem"
                aria-expanded={isOpen}
              >
                <span className={`chevron ${isOpen ? "open" : ""}`}>&#9656;</span>
                {depth === 0 && <span className="node-dot" style={{ background: groupColor(node.label) }} />}
                <span className="tree-label">{node.label}</span>
                <span className="tree-count">{countLeaves(node)}</span>
              </div>
            );
          }
          const r = readouts.get(c.id);
          const unavailable = r && r.t_us !== null && !r.available;
          return (
            <div
              key={node.key}
              className={`tree-row leaf ${plotted.has(c.id) ? "plotted" : ""}`}
              style={{ paddingLeft: 24 + depth * 14 }}
              draggable
              onDragStart={(e) => {
                e.dataTransfer.setData("application/x-lbr-channel", c.id);
                e.dataTransfer.effectAllowed = "copy";
              }}
              onClick={(e) => onAdd(c.id, e.shiftKey ? "right" : "left")}
              title={`${c.id}${c.description ? `\n${c.description}` : ""}${c.rate_hz ? `\n${c.rate_hz} Hz` : ""}\n${formatCount(c.count)} samples${c.clock === "node" ? "\nNode clock: taken before the node synchronized; not aligned with the shared time base." : ""}\nClick: plot on left axis. Shift+click: right axis. Or drag onto a graph.`}
              role="treeitem"
            >
              <span className={`kind-dot kind-${c.kind}`} />
              <span className="tree-label">{node.label}</span>
              <span className={`tree-value ${unavailable ? "unavailable" : ""}`}>{readoutText(c, r)}</span>
            </div>
          );
        })}
      </div>
    </aside>
  );
});

function countLeaves(n: Node): number {
  let k = n.channel ? 1 : 0;
  n.children.forEach((c) => (k += countLeaves(c)));
  return k;
}
