// 3D car: body attitude, steering, per-wheel acceleration vectors, hub
// articulation, suspension travel (when a travel sensor exists) and brake
// temperature, all at the replay/hover time.

import { useEffect, useMemo, useRef } from "react";
import * as THREE from "three";
import { OrbitControls } from "three/examples/jsm/controls/OrbitControls.js";
import { displayUnit, formatValue } from "../lib/format";
import { useReadouts } from "../lib/readouts";
import { autoAssign, dropHandlers, SlotPanel, slotValue, type SlotDef, type ViewProps } from "./slots";

const CORNERS = ["FL", "FR", "BL", "BR"] as const;
type Corner = (typeof CORNERS)[number];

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
const WHEEL_X = { F: 0.78, B: -0.74 };
const WHEEL_Z = 0.68;
const WHEEL_R = 0.3;
const BODY_Y = 0.62;

function wheelPos(c: Corner): THREE.Vector3 {
  return new THREE.Vector3(c[0] === "F" ? WHEEL_X.F : WHEEL_X.B, WHEEL_R, c[1] === "L" ? -WHEEL_Z : WHEEL_Z);
}

function tempColor(t: number | null): THREE.Color {
  if (t === null) return new THREE.Color("#3a3f4a");
  const cold = new THREE.Color("#4a505c");
  const warm = new THREE.Color("#e8772e");
  const hot = new THREE.Color("#ff3b4e");
  if (t < 150) return cold.lerp(warm, Math.max(0, (t - 60) / 90));
  return warm.lerp(hot, Math.min(1, (t - 150) / 200));
}

interface Scene {
  renderer: THREE.WebGLRenderer;
  scene: THREE.Scene;
  camera: THREE.PerspectiveCamera;
  controls: OrbitControls;
  grid: THREE.Group;
  body: THREE.Group;
  wheels: Record<Corner, { steer: THREE.Group; wheel: THREE.Mesh; rim: THREE.MeshStandardMaterial }>;
  arms: Record<Corner, THREE.Line>;
  vec: Record<Corner, THREE.ArrowHelper>;
  vert: Record<Corner, THREE.ArrowHelper>;
  bodyVec: THREE.ArrowHelper;
  render: () => void;
}

function build(el: HTMLDivElement): Scene {
  const renderer = new THREE.WebGLRenderer({ antialias: true, alpha: false });
  renderer.setPixelRatio(devicePixelRatio);
  renderer.setClearColor("#0f1115");
  el.appendChild(renderer.domElement);
  const scene = new THREE.Scene();
  scene.fog = new THREE.Fog("#0f1115", 9, 22);
  const camera = new THREE.PerspectiveCamera(40, 1, 0.05, 100);
  camera.position.set(-3.6, 2.2, 3.4);
  const controls = new OrbitControls(camera, renderer.domElement);
  controls.target.set(0, 0.45, 0);
  controls.enableDamping = false;
  controls.maxPolarAngle = Math.PI * 0.49;
  controls.minDistance = 1.5;
  controls.maxDistance = 14;

  scene.add(new THREE.HemisphereLight("#cfd8ff", "#1a1d24", 1.4));
  const sun = new THREE.DirectionalLight("#ffffff", 1.6);
  sun.position.set(-3, 6, 2);
  scene.add(sun);

  // Ground: a grid that turns with yaw, plus a north-ish marker.
  const grid = new THREE.Group();
  const g1 = new THREE.GridHelper(40, 40, "#2a3140", "#1c212b");
  grid.add(g1);
  const g5 = new THREE.GridHelper(40, 8, "#3a4354", "#3a4354");
  (g5.material as THREE.Material).opacity = 0.6;
  (g5.material as THREE.Material).transparent = true;
  grid.add(g5);
  scene.add(grid);

  // Body (sprung mass): floor pan, a simple cage and a seat block.
  const body = new THREE.Group();
  body.rotation.order = "YZX";
  body.position.y = BODY_Y;
  const shadow = new THREE.Mesh(
    new THREE.CircleGeometry(1, 48),
    new THREE.MeshBasicMaterial({ color: "#000000", transparent: true, opacity: 0.35 }),
  );
  shadow.rotation.x = -Math.PI / 2;
  shadow.scale.set(1.25, 0.85, 1);
  shadow.position.y = 0.002;
  scene.add(shadow);
  const shell = new THREE.Mesh(
    new THREE.BoxGeometry(1.75, 0.08, 0.86),
    new THREE.MeshStandardMaterial({ color: "#c45f22", metalness: 0.2, roughness: 0.55 }),
  );
  body.add(shell);
  const cageMat = new THREE.LineBasicMaterial({ color: "#d9dee8" });
  const P = (x: number, y: number, z: number) => new THREE.Vector3(x, y, z);
  const cagePts: [THREE.Vector3, THREE.Vector3][] = [];
  const hoop = (x: number, top: number, w: number) => {
    cagePts.push([P(x, 0.09, -0.4), P(x, top, -w)], [P(x, top, -w), P(x, top, w)], [P(x, top, w), P(x, 0.09, 0.4)]);
  };
  hoop(-0.45, 1.0, 0.32);
  hoop(0.25, 0.85, 0.3);
  cagePts.push([P(-0.45, 1.0, -0.32), P(0.25, 0.85, -0.3)], [P(-0.45, 1.0, 0.32), P(0.25, 0.85, 0.3)]);
  cagePts.push([P(0.25, 0.85, -0.3), P(0.85, 0.12, -0.25)], [P(0.25, 0.85, 0.3), P(0.85, 0.12, 0.25)]);
  for (const [a, b] of cagePts) body.add(new THREE.Line(new THREE.BufferGeometry().setFromPoints([a, b]), cageMat));
  const seat = new THREE.Mesh(new THREE.BoxGeometry(0.3, 0.06, 0.38), new THREE.MeshStandardMaterial({ color: "#20242c", roughness: 0.9 }));
  seat.position.set(-0.2, 0.12, 0);
  body.add(seat);
  const back = new THREE.Mesh(new THREE.BoxGeometry(0.06, 0.42, 0.38), new THREE.MeshStandardMaterial({ color: "#20242c", roughness: 0.9 }));
  back.position.set(-0.36, 0.3, 0);
  back.rotation.z = 0.18;
  body.add(seat);
  const engine = new THREE.Mesh(new THREE.BoxGeometry(0.3, 0.26, 0.32), new THREE.MeshStandardMaterial({ color: "#5a6170", metalness: 0.5, roughness: 0.4 }));
  engine.position.set(-0.72, 0.2, 0.12);
  body.add(engine);
  scene.add(body);

  const wheels = {} as Scene["wheels"];
  const arms = {} as Scene["arms"];
  const vec = {} as Scene["vec"];
  const vert = {} as Scene["vert"];
  for (const c of CORNERS) {
    const steer = new THREE.Group();
    steer.position.copy(wheelPos(c));
    const rim = new THREE.MeshStandardMaterial({ color: "#2a2f3a", metalness: 0.4, roughness: 0.5 });
    const tire = new THREE.MeshStandardMaterial({ color: "#16181d", roughness: 0.95 });
    const wheel = new THREE.Mesh(new THREE.CylinderGeometry(WHEEL_R, WHEEL_R, 0.24, 32, 1), [tire, rim, rim]);
    wheel.rotation.x = Math.PI / 2;
    steer.add(wheel);
    scene.add(steer);
    wheels[c] = { steer, wheel, rim };
    const arm = new THREE.Line(new THREE.BufferGeometry().setFromPoints([P(0, 0, 0), P(0, 0, 0)]), new THREE.LineBasicMaterial({ color: "#8b93a5" }));
    scene.add(arm);
    arms[c] = arm;
    const v = new THREE.ArrowHelper(P(1, 0, 0), P(0, 0, 0), 0.01, 0x4fb3ff, 0.08, 0.06);
    v.position.copy(wheelPos(c)).setY(WHEEL_R * 2 + 0.05);
    scene.add(v);
    vec[c] = v;
    const u = new THREE.ArrowHelper(P(0, 1, 0), P(0, 0, 0), 0.01, 0x5fd39a, 0.06, 0.05);
    u.position.copy(wheelPos(c)).setY(WHEEL_R * 2 + 0.05);
    scene.add(u);
    vert[c] = u;
  }
  const bodyVec = new THREE.ArrowHelper(P(1, 0, 0), P(0, 0, 0), 0.01, 0xe8772e, 0.1, 0.07);
  bodyVec.position.set(0, 1.25, 0);
  scene.add(bodyVec);

  const render = () => renderer.render(scene, camera);
  controls.addEventListener("change", render);
  return { renderer, scene, camera, controls, grid, body, wheels, arms, vec, vert, bodyVec, render };
}

function setArrow(a: THREE.ArrowHelper, dir: THREE.Vector3, scale: number) {
  const len = dir.length() * scale;
  a.visible = len > 0.01;
  if (!a.visible) return;
  a.setDirection(dir.clone().normalize());
  a.setLength(len, Math.min(0.12, len * 0.35), Math.min(0.08, len * 0.25));
}

export function CarView(props: ViewProps) {
  const { channelMap, revision, slots, onSlots, channels } = props;
  const holder = useRef<HTMLDivElement>(null);
  const sc = useRef<Scene | null>(null);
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
    const s = build(el);
    sc.current = s;
    const resize = () => {
      const w = el.clientWidth;
      const h = el.clientHeight;
      if (!w || !h) return;
      s.renderer.setSize(w, h);
      s.camera.aspect = w / h;
      s.camera.updateProjectionMatrix();
      s.render();
    };
    const ro = new ResizeObserver(resize);
    ro.observe(el);
    resize();
    return () => {
      ro.disconnect();
      s.controls.dispose();
      s.renderer.dispose();
      el.removeChild(s.renderer.domElement);
      sc.current = null;
    };
  }, []);

  // Pose the car for the current readings.
  useEffect(() => {
    const s = sc.current;
    if (!s) return;
    const rad = THREE.MathUtils.degToRad;
    const roll = v("roll") ?? 0;
    const pitch = v("pitch") ?? 0;
    const yaw = v("yaw") ?? 0;
    s.body.rotation.set(rad(roll), 0, -rad(pitch));
    // The camera follows the car; the ground turns the other way.
    s.grid.rotation.y = -rad(yaw);
    const steer = v("steer");
    for (const c of CORNERS) {
      const w = s.wheels[c];
      const art = v(`art_${c}`);
      w.steer.rotation.set(0, 0, 0);
      w.steer.rotation.order = "YXZ";
      if (c[0] === "F" && steer !== null) w.steer.rotation.y = rad(Math.max(-40, Math.min(40, steer)));
      if (art !== null) w.steer.rotation.x = rad(art) * (c[1] === "L" ? -1 : 1);
      w.rim.color.copy(tempColor(v(`temp_${c}`)));
      // Arm from the body mount (moves with roll/pitch) to the hub.
      const mount = new THREE.Vector3(c[0] === "F" ? 0.62 : -0.6, -0.02, c[1] === "L" ? -0.38 : 0.38);
      s.body.updateMatrixWorld();
      const m = mount.applyMatrix4(s.body.matrixWorld);
      const hub = wheelPos(c);
      const travel = v(`travel_${c}`);
      (s.arms[c].material as THREE.LineBasicMaterial).color.set(travel !== null ? "#5fd39a" : "#8b93a5");
      s.arms[c].geometry.setFromPoints([m, hub]);
      // Hub acceleration vector (sensor X forward, Y left) and vertical load.
      const ax = v(`ax_${c}`);
      const ay = v(`ay_${c}`);
      const az = v(`az_${c}`);
      setArrow(s.vec[c], new THREE.Vector3(ax ?? 0, 0, -(ay ?? 0)), 0.22);
      setArrow(s.vert[c], new THREE.Vector3(0, az !== null ? az - G : 0, 0), 0.12);
    }
    setArrow(s.bodyVec, new THREE.Vector3(v("ax") ?? 0, 0, -(v("ay") ?? 0)), 0.25);
    s.render();
  });

  const roll = v("roll");
  const pitch = v("pitch");
  const yaw = v("yaw");
  const gx = v("ax");
  const gy = v("ay");
  const speedId = slots.speed;
  const speedUnit = speedId ? displayUnit(speedId, channelMap.get(speedId)?.unit ?? "") : "";

  return (
    <div className="view-wrap" {...dropHandlers(CAR_SLOTS, props)}>
      <div className="view-main">
        <div className="three-holder" ref={holder} />
        <div className="hud hud-tl">
          <div className="hud-row"><span>Roll</span><b>{formatValue(roll, "deg")}</b></div>
          <div className="hud-row"><span>Pitch</span><b>{formatValue(pitch, "deg")}</b></div>
          <div className="hud-row"><span>Yaw</span><b>{formatValue(yaw, "deg")}</b></div>
          <div className="hud-row"><span>Steering</span><b>{formatValue(v("steer"), "deg")}</b></div>
          <div className="hud-row"><span>Speed</span><b>{formatValue(v("speed"), speedUnit)}</b></div>
          <div className="hud-note">Attitude is estimated from the IMUs (sensor X forward, Y left, Z up assumed).</div>
        </div>
        <div className="hud hud-bl">
          <Pedal label="Gas" value={v("gas")} color="#5fd39a" />
          <Pedal label="Brake" value={v("brake")} color="#ff6b8a" />
          <GG x={gx} y={gy} />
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
        <circle key={g} r={(g / 1.5) * r} fill="none" stroke="#2c3240" />
      ))}
      <line x1={-r} x2={r} y1={0} y2={0} stroke="#2c3240" />
      <line y1={-r} y2={r} x1={0} x2={0} stroke="#2c3240" />
      {x !== null && <circle cx={px} cy={py} r={4.5} fill="#e8772e" />}
      <text x={-r} y={r + 2} fontSize="9" fill="#7d8699">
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
