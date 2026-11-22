// 3D car: body attitude, steering, per-wheel acceleration vectors, hub
// articulation, suspension travel (when a travel sensor exists) and brake
// temperature, all at the replay/hover time.

import { useEffect, useMemo, useRef, useState } from "react";
import { displayUnit, formatValue } from "../lib/format";
import { useReadouts } from "../lib/readouts";
import { theme } from "../lib/theme";
import { CarScene, CORNERS, type CameraPreset, type Pose } from "./car3d";
import { autoAssign, dropHandlers, SlotPanel, slotValue, type SlotDef, type ViewProps } from "./slots";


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
      { key: `travel_${c}`, label: "Travel", group: g, match: [new RegExp(`(TRAVEL|SHOCK|SUSP|DAMPER)[^/]*${c}`, "i"), new RegExp(`${c}[^/]*(TRAVEL|SHOCK|SUSP|DAMPER)`, "i")], hint: "Suspension travel, mm, compression positive. No travel sensor is in the catalog yet." },
      { key: `art_${c}`, label: "Articulation", group: g, match: [new RegExp(`^derived/corner_${lc}/roll_rel$`)], hint: "Hub roll relative to the chassis (estimate from the IMUs)" },
      { key: `ax_${c}`, label: "Hub accel X", group: g, match: [new RegExp(`/IMU_${c}_ACCEL_X$`)] },
      { key: `ay_${c}`, label: "Hub accel Y", group: g, match: [new RegExp(`/IMU_${c}_ACCEL_Y$`)] },
      { key: `az_${c}`, label: "Hub accel Z", group: g, match: [new RegExp(`/IMU_${c}_ACCEL_Z$`)] },
      { key: `temp_${c}`, label: "Brake temp", group: g, match: [new RegExp(`/TEMP_BRAKE_${c}$`)] },
    ];
  }),
];

const G = 9.80665;

export function CarView(props: ViewProps) {
  const { channelMap, revision, slots, onSlots, channels } = props;
  const holder = useRef<HTMLDivElement>(null);
  const sc = useRef<CarScene | null>(null);
  const [preset, setPreset] = useState<CameraPreset>("chase");
  const ids = useMemo(() => [...new Set(Object.values(slots).filter((x): x is string => !!x))], [slots]);
  const readouts = useReadouts(ids, revision);
  const v = (k: string) => slotValue(slots, readouts, k);

  // First open: fill the slots from the catalog.
  useEffect(() => {
    if (Object.keys(slots).length === 0 && channels.length) onSlots(autoAssign(CAR_SLOTS, channels, {}));
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [channels.length]);

  useEffect(() => {
    const el = holder.current!;
    const s = new CarScene(el);
    sc.current = s;
    const ro = new ResizeObserver(() => s.resize());
    ro.observe(el);
    s.resize();
    return () => {
      ro.disconnect();
      s.dispose();
      sc.current = null;
    };
  }, []);

  // Pose the car whenever the readings change.
  useEffect(() => {
    const corners = {} as Pose["corners"];
    for (const c of CORNERS) {
      corners[c] = { travel: v(`travel_${c}`), art: v(`art_${c}`), ax: v(`ax_${c}`), ay: v(`ay_${c}`), az: v(`az_${c}`), temp: v(`temp_${c}`) };
    }
    // The yaw slot may hold GPS_COURSE, a compass heading that grows clockwise.
    const yawRaw = v("yaw");
    const yaw = yawRaw !== null && /GPS_COURSE$/.test(slots.yaw ?? "") ? -yawRaw : yawRaw;
    sc.current?.pose({ roll: v("roll"), pitch: v("pitch"), yaw, steer: v("steer"), bodyAccel: [v("ax"), v("ay")], corners });
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [readouts, slots]);

  const roll = v("roll");
  const pitch = v("pitch");
  const yaw = v("yaw");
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
          <div className="hud-row"><span>Roll</span><b>{formatValue(roll, "deg")}</b></div>
          <div className="hud-row"><span>Pitch</span><b>{formatValue(pitch, "deg")}</b></div>
          <div className="hud-row"><span>Yaw</span><b>{formatValue(yaw, "deg")}</b></div>
          <div className="hud-row"><span>Steering</span><b>{formatValue(v("steer"), "deg")}</b></div>
          <div className="hud-row"><span>Speed</span><b>{formatValue(v("speed"), speedUnit)}</b></div>
          <div className="hud-legend">
            <span><i style={{ background: theme.blue }} />hub accel</span>
            <span><i style={{ background: theme.green }} />vertical</span>
            <span><i style={{ background: theme.accent }} />body accel</span>
          </div>
          <div className="hud-note">Attitude is estimated from the IMUs (sensor X forward, Y left, Z up assumed).</div>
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
      <SlotPanel slots={CAR_SLOTS} values={slots} channels={channelMap} readouts={readouts} onChange={onSlots} onAuto={() => onSlots(autoAssign(CAR_SLOTS, channels, slots))} />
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
