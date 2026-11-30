// Gauges: the numbers a pit crew watches, as dials and bars, each fed by a slot.

import { useEffect, useMemo } from "react";
import { displayUnit, formatValue } from "../lib/format";
import { useReadouts } from "../lib/readouts";
import { autoAssign, dropHandlers, SlotPanel, slotValue, type SlotDef, type ViewProps } from "./slots";
import { theme } from "../lib/theme";

export const GAUGE_SLOTS: SlotDef[] = [
  { key: "rpm", label: "Engine RPM", group: "Powertrain", match: [/\/ENGINE_RPM$/] },
  { key: "cvt", label: "CVT RPM", group: "Powertrain", match: [/\/CVT_RPM$/] },
  { key: "ratio", label: "CVT ratio", group: "Powertrain", match: [/output\/CVT\/Ratio$/] },
  { key: "speed", label: "Speed", group: "Powertrain", match: [/output\/Vehicle\/SpeedKph$/, /\/GPS_SPEED$/] },
  { key: "fuel", label: "Fuel flow", group: "Powertrain", match: [/\/FUEL_FLOW$/] },
  { key: "gas", label: "Gas pedal", group: "Driver", match: [/\/GAS_PEDAL$/] },
  { key: "brake", label: "Brake pedal", group: "Driver", match: [/\/BRAKE_PEDAL$/] },
  { key: "steer", label: "Steering", group: "Driver", match: [/\/STEERING_ANGLE$/] },
  { key: "cvt_temp", label: "CVT temp", group: "Temperatures", match: [/\/TEMP_CVT$/] },
  ...["FL", "FR", "BL", "BR"].map((c) => ({ key: `brake_${c}`, label: `Brake ${c}`, group: "Temperatures", match: [new RegExp(`/TEMP_BRAKE_${c}$`)] })),
  ...["FL", "FR", "BL", "BR"].map((c) => ({ key: `wheel_${c}`, label: `${c} wheel speed`, group: "Wheels", match: [new RegExp(`/WHEEL_SPEED_${c}$`)] })),
  { key: "bat_cockpit", label: "Cockpit battery", group: "Battery", match: [/\/COCKPIT_BATTERY$/] },
];

function Dial({ label, value, unit, min, max, redline, decimals = 0 }: { label: string; value: number | null; unit: string; min: number; max: number; redline?: number; decimals?: number }) {
  const a0 = -225;
  const a1 = 45;
  const ang = (v: number) => a0 + ((Math.max(min, Math.min(max, v)) - min) / (max - min)) * (a1 - a0);
  const pt = (deg: number, r: number) => [Math.cos((deg * Math.PI) / 180) * r, Math.sin((deg * Math.PI) / 180) * r];
  const arc = (from: number, to: number, r: number) => {
    const [x0, y0] = pt(from, r);
    const [x1, y1] = pt(to, r);
    return `M${x0},${y0} A${r},${r} 0 ${to - from > 180 ? 1 : 0} 1 ${x1},${y1}`;
  };
  const ticks = [];
  for (let i = 0; i <= 10; i++) {
    const d = a0 + (i / 10) * (a1 - a0);
    const [x0, y0] = pt(d, 78);
    const [x1, y1] = pt(d, i % 5 === 0 ? 66 : 72);
    ticks.push(<line key={i} x1={x0} y1={y0} x2={x1} y2={y1} stroke={theme.faint} strokeWidth={i % 5 === 0 ? 2 : 1} />);
  }
  const needle = value !== null ? ang(value) : a0;
  const [nx, ny] = pt(needle, 62);
  return (
    <div className="dial">
      <svg viewBox="-90 -90 180 150">
        <path d={arc(a0, a1, 80)} fill="none" stroke={theme.panel3} strokeWidth="8" strokeLinecap="round" />
        {redline !== undefined && <path d={arc(ang(redline), a1, 80)} fill="none" stroke="rgba(255,107,125,0.6)" strokeWidth="8" />}
        {value !== null && <path d={arc(a0, needle, 80)} fill="none" stroke={theme.accent} strokeWidth="8" strokeLinecap="round" />}
        {ticks}
        <line x1="0" y1="0" x2={nx} y2={ny} stroke={value === null ? theme.borderStrong : theme.text} strokeWidth="3" strokeLinecap="round" />
        <circle r="6" fill={theme.text} />
        <text y="38" textAnchor="middle" fontSize="22" fill={theme.text} fontFamily="var(--mono)">
          {value === null ? "--" : value.toFixed(decimals)}
        </text>
        <text y="54" textAnchor="middle" fontSize="11" fill={theme.muted}>{unit}</text>
      </svg>
      <div className="dial-label">{label}</div>
    </div>
  );
}

function Bar({ label, value, unit, min, max, warnBelow, warnAbove, center }: { label: string; value: number | null; unit: string; min: number; max: number; warnBelow?: number; warnAbove?: number; center?: boolean }) {
  const f = value === null ? 0 : (Math.max(min, Math.min(max, value)) - min) / (max - min);
  const warn = value !== null && ((warnBelow !== undefined && value < warnBelow) || (warnAbove !== undefined && value > warnAbove));
  const zero = center ? (0 - min) / (max - min) : 0;
  const left = Math.min(f, zero);
  const width = Math.abs(f - zero);
  return (
    <div className={`gbar ${warn ? "warn" : ""}`}>
      <div className="gbar-head">
        <span>{label}</span>
        <b>{formatValue(value, unit)}</b>
      </div>
      <div className="gbar-track">
        {center && <div className="gbar-zero" style={{ left: `${zero * 100}%` }} />}
        <div className="gbar-fill" style={{ left: `${left * 100}%`, width: `${width * 100}%` }} />
      </div>
    </div>
  );
}

export function GaugesView(props: ViewProps) {
  const { channels, channelMap, revision, slots, onSlots } = props;
  const ids = useMemo(() => [...new Set(Object.values(slots).filter((x): x is string => !!x))], [slots]);
  const readouts = useReadouts(ids, revision);
  const v = (k: string) => slotValue(slots, readouts, k);
  const unit = (k: string, fallback = "") => (slots[k] ? displayUnit(slots[k]!, channelMap.get(slots[k]!)?.unit ?? "") || fallback : fallback);

  useEffect(() => {
    if (Object.keys(slots).length === 0 && channels.length) onSlots(autoAssign(GAUGE_SLOTS, channels, {}));
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [channels.length]);

  const speedUnit = unit("speed");
  const speedMax = speedUnit === "m/s" ? 20 : 70;
  return (
    <div className="view-wrap" {...dropHandlers(GAUGE_SLOTS, props)}>
      <div className="view-main gauges">
        <div className="dial-row">
          <Dial label="Engine" value={v("rpm")} unit="rpm" min={0} max={4500} redline={3800} />
          <Dial label="Speed" value={v("speed")} unit={speedUnit} min={0} max={speedMax} decimals={1} />
          <Dial label="CVT secondary" value={v("cvt")} unit="rpm" min={0} max={5000} />
        </div>
        <div className="gauge-cols">
          <div className="gauge-card">
            <h3>Driver</h3>
            <Bar label="Gas" value={v("gas")} unit="%" min={0} max={100} />
            <Bar label="Brake" value={v("brake")} unit="%" min={0} max={100} />
            <Bar label="Steering" value={v("steer")} unit="deg" min={-45} max={45} center />
          </div>
          <div className="gauge-card">
            <h3>Powertrain</h3>
            <Bar label="CVT ratio" value={v("ratio")} unit="" min={0} max={4} />
            <Bar label="Fuel flow" value={v("fuel")} unit={unit("fuel", "mL/min")} min={0} max={60} />
            <Bar label="CVT temp" value={v("cvt_temp")} unit="degC" min={0} max={130} warnAbove={90} />
          </div>
          <div className="gauge-card">
            <h3>Brake temps</h3>
            <div className="temp-grid">
              {["FL", "FR", "BL", "BR"].map((c) => {
                const t = v(`brake_${c}`);
                const hot = t !== null && t > 300;
                return (
                  <div key={c} className={`temp-cell ${hot ? "hot" : ""}`} style={{ background: t === null ? undefined : `rgba(255,138,61,${Math.min(0.85, Math.max(0.08, t / 400))})` }}>
                    <span>{c}</span>
                    <b>{formatValue(t, "degC")}</b>
                  </div>
                );
              })}
            </div>
          </div>
          <div className="gauge-card">
            <h3>Wheels</h3>
            {["FL", "FR", "BL", "BR"].map((c) => (
              <Bar key={c} label={c} value={v(`wheel_${c}`)} unit={unit(`wheel_${c}`, "rpm")} min={0} max={800} />
            ))}
            <h3>Battery</h3>
            <Bar label="Cockpit" value={v("bat_cockpit")} unit="%" min={0} max={100} warnBelow={20} />
          </div>
        </div>
      </div>
      <SlotPanel slots={GAUGE_SLOTS} values={slots} channels={channelMap} readouts={readouts} onChange={onSlots} onAuto={() => onSlots(autoAssign(GAUGE_SLOTS, channels, slots))} />
    </div>
  );
}
