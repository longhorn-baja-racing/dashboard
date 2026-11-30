// 3D car: body attitude, steering, per-wheel acceleration vectors, hub
// articulation, suspension travel (from a shock position sensor per corner,
// when a log has one; the 2027 car has none) and brake temperature, all at the replay/hover time.

import { useEffect, useMemo, useRef, useState } from "react";
import { displayUnit, formatValue } from "../lib/format";
import { readoutTime, time } from "../lib/store";
import { SeriesCache, upper } from "../lib/seriesCache";
import { theme } from "../lib/theme";
import type { Readout } from "../backend";
import { CarScene, CORNERS, WHEELBASE, type CameraPreset, type Pose } from "./car3d";
import { autoAssign, dropHandlers, SlotPanel, type SlotDef, type ViewProps } from "./slots";


export const CAR_SLOTS: SlotDef[] = [
  { key: "roll", label: "Roll", group: "Body", match: [/^derived\/chassis\/roll$/], hint: "Degrees, right side down positive" },
  { key: "pitch", label: "Pitch", group: "Body", match: [/^derived\/chassis\/pitch$/], hint: "Degrees, nose down positive" },
  { key: "yaw", label: "Yaw", group: "Body", match: [/^derived\/chassis\/yaw$/, /\/GPS_COURSE$/], hint: "Degrees; turns the ground under the car" },
  { key: "ax", label: "Accel X (fwd)", group: "Body", match: [/\/IMU_CH_ACCEL_X$/] },
  { key: "ay", label: "Accel Y (left)", group: "Body", match: [/\/IMU_CH_ACCEL_Y$/] },
  { key: "steer", label: "Steering", group: "Driver", match: [/\/STEERING_ANGLE$/] },
  { key: "gas", label: "Gas pedal", group: "Driver", match: [/\/GAS_PEDAL$/] },
  { key: "brake", label: "Brake pedal", group: "Driver", match: [/\/BRAKE_PEDAL$/] },
  { key: "speed", label: "Speed", group: "Driver", match: [/output\/Vehicle\/SpeedKph$/, /\/GPS_SPEED$/] },
  ...CORNERS.flatMap((c): SlotDef[] => {
    const lc = c.toLowerCase();
    const g = `${c} corner`;
    return [
      { key: `travel_${c}`, label: "Travel", group: g, match: [new RegExp(`(TRAVEL|SHOCK|SUSP|DAMPER)[^/]*${c}`, "i"), new RegExp(`${c}[^/]*(TRAVEL|SHOCK|SUSP|DAMPER)`, "i")], hint: "Suspension travel, compression positive, shown in mm (a signal in meters is converted). The 2027 car has no travel sensor; older logs have SHOCK_POS." },
      { key: `art_${c}`, label: "Articulation", group: g, match: [new RegExp(`^derived/corner_${lc}/roll_rel$`)], hint: "Hub roll relative to the chassis (estimate from the IMUs)" },
      { key: `ax_${c}`, label: "Hub accel X", group: g, match: [new RegExp(`/IMU_${c}_ACCEL_X$`)] },
      { key: `ay_${c}`, label: "Hub accel Y", group: g, match: [new RegExp(`/IMU_${c}_ACCEL_Y$`)] },
      { key: `az_${c}`, label: "Hub accel Z", group: g, match: [new RegExp(`/IMU_${c}_ACCEL_Z$`)] },
      { key: `temp_${c}`, label: "Brake temp", group: g, match: [new RegExp(`/TEMP_BRAKE_${c}$`)] },
    ];
  }),
];

const G = 9.80665;

/** Factor that turns a travel signal in `unit` into millimeters. */
function mmFactor(unit: string | undefined): number {
  if (unit === "m" || unit === "meter") return 1000;
  if (unit === "cm") return 10;
  return 1;
}

/** derived/terrain/* (lbr-core terrain.rs), in this order. */
const TERRAIN = ["x", "y", "z", "heading", "distance", "bump_left", "bump_right"].map((k) => `derived/terrain/${k}`);
const [TX, TY, TZ, TH, TD, TBL, TBR] = TERRAIN;

/** The terrain stretch the ribbon shows, rebased on `origin`. */
interface Stretch {
  version: number;
  origin: { x: number; y: number; z: number };
  t: Float64Array;
  dist: Float64Array;
  z: Float64Array;
  bumpL: Float64Array;
  bumpR: Float64Array;
}

function scale(v: number | null, f: number | undefined): number | null {
  return v === null ? null : v * (f ?? 1);
}

/** Linear interpolation of `v` at `x` over ascending `xs`. */
function interp(xs: Float64Array, v: Float64Array, x: number): number | null {
  if (!xs.length) return null;
  const i = upper(xs, x);
  if (i === 0) return Number.isFinite(v[0]) ? v[0] : null;
  if (i >= xs.length) return Number.isFinite(v[xs.length - 1]) ? v[xs.length - 1] : null;
  const x0 = xs[i - 1];
  const x1 = xs[i];
  const f = x1 > x0 ? (x - x0) / (x1 - x0) : 0;
  const r = v[i - 1] + (v[i] - v[i - 1]) * f;
  return Number.isFinite(r) ? r : null;
}

interface Hud {
  values: Record<string, number | null>;
  readouts: Map<string, Readout>;
  terrain: boolean;
}

export function CarView(props: ViewProps) {
  const { channelMap, revision, slots, onSlots, channels } = props;
  const holder = useRef<HTMLDivElement>(null);
  const sc = useRef<CarScene | null>(null);
  const [preset, setPreset] = useState<CameraPreset>("chase");
  const [hud, setHud] = useState<Hud>({ values: {}, readouts: new Map(), terrain: false });
  const ids = useMemo(() => [...new Set(Object.values(slots).filter((x): x is string => !!x))], [slots]);
  const hasTerrain = TERRAIN.every((id) => channelMap.has(id));

  // Local caches: a few seconds of every slot signal, and a longer stretch
  // of terrain, so each frame samples memory instead of asking the backend.
  const poseCache = useMemo(() => new SeriesCache(3e6, 6e6, 1500), []);
  const terrainCache = useMemo(() => new SeriesCache(15e6, 20e6, 1400), []);
  // Travel is drawn in mm; the shock position sensors report meters.
  const travelMm = useMemo(() => {
    const out: Record<string, number> = {};
    for (const c of CORNERS) {
      const id = slots[`travel_${c}`];
      out[`travel_${c}`] = mmFactor(id ? channelMap.get(id)?.unit : undefined);
    }
    return out;
  }, [slots, channelMap]);
  const live = useRef({ slots, revision, hasTerrain, travelMm });
  const redraw = useRef<() => void>(() => {});
  live.current = { slots, revision, hasTerrain, travelMm };

  // First open: fill the slots from the catalog.
  useEffect(() => {
    if (Object.keys(slots).length === 0 && channels.length) onSlots(autoAssign(CAR_SLOTS, channels, {}));
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [channels.length]);

  useEffect(() => poseCache.setIds(ids), [ids, poseCache]);
  useEffect(() => terrainCache.setIds(hasTerrain ? TERRAIN : []), [hasTerrain, terrainCache]);

  useEffect(() => {
    const el = holder.current!;
    const s = new CarScene(el);
    sc.current = s;
    const ro = new ResizeObserver(() => s.resize());
    ro.observe(el);
    s.resize();

    let stretch: Stretch | null = null;
    let frame = 0;
    let lastHud = 0;
    let hudTimer = 0;

    // Rebuild the ribbon when a new terrain stretch arrives.
    const rebuild = (t: number) => {
      const get = (id: string) => terrainCache.get(id);
      const x = get(TX);
      const y = get(TY);
      const z = get(TZ);
      const h = get(TH);
      const d = get(TD);
      const bl = get(TBL);
      const br = get(TBR);
      if (!x || !y || !z || !h || !d || !bl || !br || x.t.length < 2) {
        stretch = null;
        s.setTerrain(null);
        return;
      }
      // Rebase on the car's position now, so 32-bit GPU floats stay precise.
      const origin = {
        x: terrainCache.lerp(TX, t) ?? x.v[0],
        y: terrainCache.lerp(TY, t) ?? y.v[0],
        z: terrainCache.lerp(TZ, t) ?? z.v[0],
      };
      const shift = stretch
        ? { dx: origin.x - stretch.origin.x, dy: origin.y - stretch.origin.y, dz: origin.z - stretch.origin.z }
        : undefined;
      const rx = x.v.map((v) => v - origin.x);
      const ry = y.v.map((v) => v - origin.y);
      const rz = z.v.map((v) => v - origin.z);
      stretch = { version: terrainCache.version, origin, t: x.t, dist: d.v, z: rz, bumpL: bl.v, bumpR: br.v };
      s.setTerrain({ x: rx, y: ry, z: rz, heading: h.v, bumpL: bl.v, bumpR: br.v }, shift);
    };

    const draw = () => {
      frame = 0;
      const { slots: sl, revision: rev, hasTerrain: ht, travelMm: mm } = live.current;
      const t = readoutTime(time.get());
      if (t === null) return;
      poseCache.ensure(t, rev);
      if (ht) terrainCache.ensure(t, rev);
      if (ht && (!stretch || stretch.version !== terrainCache.version)) rebuild(t);

      const at = (k: string) => poseCache.at(sl[k], t);
      const smooth = (k: string) => poseCache.lerp(sl[k], t);
      // Terrain: where the car is, and the ground under each wheel. The
      // fronts sit on the bump they measure now; the rears on what the
      // fronts crossed a wheelbase back along the path.
      let position: Pose["position"] = null;
      let heading = smooth("yaw");
      const ground = { FL: 0, FR: 0, BL: 0, BR: 0 };
      if (stretch) {
        const st = stretch;
        const px = terrainCache.lerp(TX, t);
        const py = terrainCache.lerp(TY, t);
        const pz = terrainCache.lerp(TZ, t);
        const s0 = terrainCache.lerp(TD, t);
        const hd = terrainCache.lerp(TH, t);
        if (px !== null && py !== null && pz !== null && s0 !== null) {
          position = { x: px - st.origin.x, y: py - st.origin.y, z: pz - st.origin.z };
          heading = hd;
          const zr = interp(st.dist, st.z, s0 - WHEELBASE) ?? position.z;
          ground.FL = terrainCache.lerp(TBL, t) ?? 0;
          ground.FR = terrainCache.lerp(TBR, t) ?? 0;
          ground.BL = zr - position.z + (interp(st.dist, st.bumpL, s0 - WHEELBASE) ?? 0);
          ground.BR = zr - position.z + (interp(st.dist, st.bumpR, s0 - WHEELBASE) ?? 0);
        }
      }
      // GPS course is a compass heading (clockwise); yaw is counter-clockwise.
      if (!stretch && heading !== null && /GPS_COURSE$/.test(sl.yaw ?? "")) heading = -heading;
      const corners = {} as Pose["corners"];
      for (const c of CORNERS) {
        corners[c] = {
          travel: scale(smooth(`travel_${c}`), mm[`travel_${c}`]),
          art: smooth(`art_${c}`),
          ax: smooth(`ax_${c}`),
          ay: smooth(`ay_${c}`),
          az: smooth(`az_${c}`),
          temp: at(`temp_${c}`),
          ground: ground[c],
        };
      }
      s.pose({
        roll: smooth("roll"),
        pitch: smooth("pitch"),
        yaw: heading,
        steer: smooth("steer"),
        bodyAccel: [smooth("ax"), smooth("ay")],
        corners,
        position,
      });

      // Text updates about ten times a second are plenty; a skipped one is
      // caught up shortly after, so a paused view still settles.
      const now = performance.now();
      if (now - lastHud <= 100) {
        clearTimeout(hudTimer);
        hudTimer = window.setTimeout(schedule, 110 - (now - lastHud));
      } else {
        lastHud = now;
        const values: Record<string, number | null> = {};
        const readouts = new Map<string, Readout>();
        for (const k of Object.keys(sl)) {
          const id = sl[k];
          const v = at(k);
          values[k] = k in mm ? scale(v, mm[k]) : v;
          // The slot panel shows the signal in its own unit.
          if (id) readouts.set(id, { id, t_us: t, value: v, label: null, available: v !== null });
        }
        setHud({ values, readouts, terrain: !!stretch });
      }
    };
    const schedule = () => {
      if (!frame) frame = requestAnimationFrame(draw);
    };
    redraw.current = schedule;
    const unsub = time.subscribe(schedule);
    poseCache.onUpdate = schedule;
    terrainCache.onUpdate = schedule;
    schedule();
    return () => {
      cancelAnimationFrame(frame);
      clearTimeout(hudTimer);
      unsub();
      poseCache.onUpdate = null;
      terrainCache.onUpdate = null;
      ro.disconnect();
      s.dispose();
      sc.current = null;
    };
  }, [poseCache, terrainCache]);

  // Slots or data changed: draw again with them.
  useEffect(() => {
    const t = readoutTime(time.get());
    if (t !== null) {
      poseCache.ensure(t, revision);
      if (hasTerrain) terrainCache.ensure(t, revision);
    }
    redraw.current();
  }, [slots, revision, hasTerrain, poseCache, terrainCache]);

  const v = (k: string) => hud.values[k] ?? null;
  const speedId = slots.speed;
  const speedUnit = speedId ? displayUnit(speedId, channelMap.get(speedId)?.unit ?? "") : "";
  const presets: [CameraPreset, string][] = [
    ["chase", "Chase"],
    ["iso", "3/4"],
    ["side", "Side"],
    ["front", "Front"],
    ["top", "Top"],
  ];

  return (
    <div className="view-wrap" {...dropHandlers(CAR_SLOTS, props)}>
      <div className="view-main">
        <div className="three-holder" ref={holder} />
        <div className="view-buttons">
          {presets.map(([k, label]) => (
            <button
              key={k}
              className={preset === k ? "on" : ""}
              onClick={() => {
                setPreset(k);
                sc.current?.view(k);
              }}
            >
              {label}
            </button>
          ))}
        </div>
        <div className="hud hud-tl">
          <div className="hud-row"><span>Roll</span><b>{formatValue(v("roll"), "deg")}</b></div>
          <div className="hud-row"><span>Pitch</span><b>{formatValue(v("pitch"), "deg")}</b></div>
          <div className="hud-row"><span>Yaw</span><b>{formatValue(v("yaw"), "deg")}</b></div>
          <div className="hud-row"><span>Steering</span><b>{formatValue(v("steer"), "deg")}</b></div>
          <div className="hud-row"><span>Speed</span><b>{formatValue(v("speed"), speedUnit)}</b></div>
          <div className="hud-legend">
            <span><i style={{ background: theme.blue }} />hub accel</span>
            <span><i style={{ background: theme.green }} />vertical</span>
            <span><i style={{ background: theme.accent }} />body accel</span>
          </div>
          <div className="hud-note">
            {hud.terrain
              ? "Ground is a rough estimate: path from speed and yaw, slope from pitch, bumps from the front hub accelerometers."
              : "No terrain estimate (needs the chassis attitude, from the orientation quaternion or IMU, and a speed signal)."}{" "}
            Attitude assumes sensor X forward, Y left, Z up.
          </div>
        </div>
        <div className="hud hud-bl">
          <Pedal label="Gas" value={v("gas")} color={theme.green} />
          <Pedal label="Brake" value={v("brake")} color={theme.red} />
          <GG x={v("ax")} y={v("ay")} />
        </div>
        <div className="hud hud-br corners">
          {CORNERS.map((c) => (
            <CornerCard key={c} corner={c} travel={v(`travel_${c}`)} art={v(`art_${c}`)} az={v(`az_${c}`)} temp={v(`temp_${c}`)} hasTravel={!!slots[`travel_${c}`]} />
          ))}
        </div>
      </div>
      <SlotPanel slots={CAR_SLOTS} values={slots} channels={channelMap} readouts={hud.readouts} onChange={onSlots} onAuto={() => onSlots(autoAssign(CAR_SLOTS, channels, slots))} />
    </div>
  );
}

function Pedal({ label, value, color }: { label: string; value: number | null; color: string }) {
  const pct = value === null ? 0 : Math.max(0, Math.min(100, value));
  return (
    <div className="pedal" title={`${label}: ${formatValue(value, "%")}`}>
      <div className="pedal-track">
        <div className="pedal-fill" style={{ height: `${pct}%`, background: color }} />
      </div>
      <span>{label}</span>
    </div>
  );
}

/** Friction-circle plot of chassis acceleration, in g. */
function GG({ x, y }: { x: number | null; y: number | null }) {
  const r = 46;
  const gxv = (x ?? 0) / G;
  const gyv = (y ?? 0) / G;
  const px = Math.max(-1.5, Math.min(1.5, -gyv)) * (r / 1.5);
  const py = Math.max(-1.5, Math.min(1.5, -gxv)) * (r / 1.5);
  return (
    <svg className="gg" viewBox={`${-r - 4} ${-r - 4} ${2 * r + 8} ${2 * r + 8}`} width={2 * r + 8} height={2 * r + 8}>
      {[0.5, 1, 1.5].map((g) => (
        <circle key={g} r={(g / 1.5) * r} fill="none" stroke={theme.borderStrong} />
      ))}
      <line x1={-r} x2={r} y1={0} y2={0} stroke={theme.borderStrong} />
      <line y1={-r} y2={r} x1={0} x2={0} stroke={theme.borderStrong} />
      {x !== null && <circle cx={px} cy={py} r={4.5} fill={theme.accent} />}
      <text x={-r} y={r + 2} fontSize="9" fill={theme.muted}>
        {x !== null ? `${Math.hypot(gxv, gyv).toFixed(2)} g` : "g-g"}
      </text>
    </svg>
  );
}

function CornerCard({ corner, travel, art, az, temp, hasTravel }: { corner: string; travel: number | null; art: number | null; az: number | null; temp: number | null; hasTravel: boolean }) {
  return (
    <div className="corner-card">
      <div className="corner-name">{corner}</div>
      <div className="corner-travel" title={hasTravel ? "Suspension travel" : "No travel sensor assigned"}>
        <div className="corner-travel-fill" style={{ height: `${travel === null ? 0 : Math.max(0, Math.min(100, (travel / 250) * 100))}%` }} />
      </div>
      <div className="corner-stats">
        <span>{hasTravel ? formatValue(travel, "mm") : "no travel sensor"}</span>
        <span>art {formatValue(art, "deg")}</span>
        <span>vert {az !== null ? `${((az - G) / G).toFixed(2)} g` : "--"}</span>
        <span>brake {formatValue(temp, "degC")}</span>
      </div>
    </div>
  );
}
