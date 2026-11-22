// The 3D car scene: a low-poly Baja car (tube frame, panels, wheels with
// brake discs, A-arms and shocks) driving over an estimated terrain ribbon,
// with acceleration vectors. Built once; `pose()` moves things in place
// without allocating, and it renders only when something changed.

import * as THREE from "three";
import { OrbitControls } from "three/examples/jsm/controls/OrbitControls.js";
import { theme } from "../lib/theme";

export const CORNERS = ["FL", "FR", "BL", "BR"] as const;
export type Corner = (typeof CORNERS)[number];

// Car frame: +X forward, +Y up, +Z right. Meters.
const WHEEL_R = 0.29;
const WHEEL_W = 0.2;
const TRACK = 0.68;
const AXLE_X = { F: 0.8, B: -0.76 };
export const WHEELBASE = AXLE_X.F - AXLE_X.B;
export const FRONT_AXLE = AXLE_X.F;
const BODY_Y = 0.6;
const G = 9.80665;

export interface CornerPose {
  travel: number | null;
  art: number | null;
  ax: number | null;
  ay: number | null;
  az: number | null;
  temp: number | null;
  /** Ground height under this wheel relative to the car's reference (m). */
  ground: number;
}

export interface Pose {
  roll: number | null;
  pitch: number | null;
  /** Heading in degrees, counter-clockwise from the path's +x. */
  yaw: number | null;
  steer: number | null;
  bodyAccel: [number | null, number | null];
  corners: Record<Corner, CornerPose>;
  /** Car position on the terrain (rebased meters), when a terrain exists. */
  position: { x: number; y: number; z: number } | null;
}

/** A stretch of estimated terrain: samples along the path (rebased). */
export interface TerrainStrip {
  x: Float64Array;
  y: Float64Array;
  z: Float64Array;
  heading: Float64Array; // degrees
  bumpL: Float64Array;
  bumpR: Float64Array;
}

export type CameraPreset = "chase" | "side" | "front" | "top" | "iso";

const PRESETS: Record<CameraPreset, [number, number, number]> = {
  chase: [-4.2, 1.9, 1.6],
  side: [0, 1.0, 4.6],
  front: [4.4, 1.3, 0],
  top: [0.01, 5.4, 0],
  iso: [-3.2, 2.6, 3.2],
};

function hubLocal(c: Corner, out = new THREE.Vector3()): THREE.Vector3 {
  return out.set(c[0] === "F" ? AXLE_X.F : AXLE_X.B, WHEEL_R, c[1] === "L" ? -TRACK : TRACK);
}

function gradientTexture(stops: [number, string][], w: number, h: number, radial = false): THREE.CanvasTexture {
  const c = document.createElement("canvas");
  c.width = w;
  c.height = h;
  const ctx = c.getContext("2d")!;
  const g = radial ? ctx.createRadialGradient(w / 2, h / 2, 0, w / 2, h / 2, w / 2) : ctx.createLinearGradient(0, 0, 0, h);
  for (const [o, col] of stops) g.addColorStop(o, col);
  ctx.fillStyle = g;
  ctx.fillRect(0, 0, w, h);
  const t = new THREE.CanvasTexture(c);
  t.colorSpace = THREE.SRGBColorSpace;
  return t;
}

const UP = new THREE.Vector3(0, 1, 0);
const tmpM = new THREE.Matrix4();
const tmpQ = new THREE.Quaternion();
const tmpV = new THREE.Vector3();
const tmpS = new THREE.Vector3();

/** Set instance `i` to a unit cylinder stretched from a to b with radius r. */
function setTube(mesh: THREE.InstancedMesh, i: number, a: THREE.Vector3, b: THREE.Vector3, r: number) {
  tmpV.subVectors(b, a);
  const len = tmpV.length();
  tmpQ.setFromUnitVectors(UP, len > 1e-6 ? tmpV.divideScalar(len) : UP);
  tmpS.set(r, Math.max(len, 1e-4), r);
  tmpM.compose(tmpV.addVectors(a, b).multiplyScalar(0.5), tmpQ, tmpS);
  mesh.setMatrixAt(i, tmpM);
}

/** A solid arrow (shaft + head) that can be re-aimed and resized in place. */
class Arrow {
  readonly group = new THREE.Group();
  private shaft: THREE.Mesh;
  private head: THREE.Mesh;
  constructor(color: string, private radius: number) {
    const mat = new THREE.MeshBasicMaterial({ color, transparent: true, opacity: 0.95, depthTest: false });
    this.shaft = new THREE.Mesh(new THREE.CylinderGeometry(1, 1, 1, 10), mat);
    this.head = new THREE.Mesh(new THREE.ConeGeometry(1, 1, 14), mat);
    this.group.add(this.shaft, this.head);
    this.group.renderOrder = 10;
    this.group.visible = false;
  }
  /** Point along `dir` (any length), `scale` meters per unit. Lengths
   *  compress smoothly toward `max`, so hard impacts stay on screen but
   *  still read as big. */
  set(dir: THREE.Vector3, scale: number, max = 0.9) {
    const len = max * Math.tanh((dir.length() * scale) / max);
    this.group.visible = len > 0.02;
    if (!this.group.visible) return;
    const head = Math.min(0.12, len * 0.4);
    this.group.quaternion.setFromUnitVectors(UP, tmpV.copy(dir).normalize());
    this.shaft.scale.set(this.radius, len - head, this.radius);
    this.shaft.position.set(0, (len - head) / 2, 0);
    this.head.scale.set(this.radius * 2.6, head, this.radius * 2.6);
    this.head.position.set(0, len - head / 2, 0);
  }
}

/** Ribbon cross-section: lateral offsets (left positive), how much of the
 *  wheel bump each row carries, and a shade (darker in the tire tracks). */
const RIBBON = [
  { lat: 3.6, k: 0, shade: 0.55 },
  { lat: 2.0, k: 0.15, shade: 0.85 },
  { lat: 1.0, k: 0.6, shade: 1 },
  { lat: TRACK, k: 1, shade: 0.62 },
  { lat: 0.3, k: 0.8, shade: 1.02 },
  { lat: 0, k: 0.5, shade: 1.05 },
  { lat: -0.3, k: 0.8, shade: 1.02 },
  { lat: -TRACK, k: 1, shade: 0.62 },
  { lat: -1.0, k: 0.6, shade: 1 },
  { lat: -2.0, k: 0.15, shade: 0.85 },
  { lat: -3.6, k: 0, shade: 0.55 },
] as const;
const RIBBON_MAX = 1600;

/** The estimated ground along the path: one preallocated mesh updated in place. */
class TerrainRibbon {
  readonly mesh: THREE.Mesh;
  private pos: Float32Array;
  private col: Float32Array;
  private geo = new THREE.BufferGeometry();
  private base = new THREE.Color("#5a5650");
  minY = 0;

  constructor() {
    const rows = RIBBON.length;
    this.pos = new Float32Array(RIBBON_MAX * rows * 3);
    this.col = new Float32Array(RIBBON_MAX * rows * 3);
    const index = new Uint32Array((RIBBON_MAX - 1) * (rows - 1) * 6);
    let o = 0;
    for (let i = 0; i < RIBBON_MAX - 1; i++) {
      for (let r = 0; r < rows - 1; r++) {
        const a = i * rows + r;
        const b = a + rows;
        index.set([a, b, a + 1, a + 1, b, b + 1], o);
        o += 6;
      }
    }
    this.geo.setIndex(new THREE.BufferAttribute(index, 1));
    this.geo.setAttribute("position", new THREE.BufferAttribute(this.pos, 3).setUsage(THREE.DynamicDrawUsage));
    this.geo.setAttribute("color", new THREE.BufferAttribute(this.col, 3).setUsage(THREE.DynamicDrawUsage));
    this.geo.setDrawRange(0, 0);
    this.mesh = new THREE.Mesh(
      this.geo,
      new THREE.MeshStandardMaterial({ vertexColors: true, roughness: 0.95, metalness: 0, side: THREE.DoubleSide }),
    );
    this.mesh.frustumCulled = false;
    this.mesh.visible = false;
  }

  /** Rebuild from a strip; samples closer than 8 cm along the path merge. */
  set(strip: TerrainStrip | null) {
    const rows = RIBBON.length;
    if (!strip || strip.x.length < 2) {
      this.geo.setDrawRange(0, 0);
      this.mesh.visible = false;
      return;
    }
    const p = this.pos;
    const c = this.col;
    let n = 0;
    let lx = NaN;
    let ly = NaN;
    let minY = Infinity;
    const step = Math.max(1, Math.ceil(strip.x.length / RIBBON_MAX));
    for (let i = 0; i < strip.x.length && n < RIBBON_MAX; i += step) {
      const x = strip.x[i];
      const y = strip.y[i];
      if (!Number.isFinite(x) || !Number.isFinite(y)) continue;
      if (n > 0 && Math.hypot(x - lx, y - ly) < 0.08) continue;
      lx = x;
      ly = y;
      const h = (strip.heading[i] * Math.PI) / 180;
      const fx = Math.cos(h);
      const fy = Math.sin(h);
      // The bumps were felt by the front wheels: place them at the front axle.
      const ax = x + fx * AXLE_X.F;
      const ay = y + fy * AXLE_X.F;
      const z = Number.isFinite(strip.z[i]) ? strip.z[i] : 0;
      const bl = Number.isFinite(strip.bumpL[i]) ? strip.bumpL[i] : 0;
      const br = Number.isFinite(strip.bumpR[i]) ? strip.bumpR[i] : 0;
      for (let r = 0; r < rows; r++) {
        const row = RIBBON[r];
        const bump = row.lat > 0 ? bl : row.lat < 0 ? br : (bl + br) / 2;
        const height = z + bump * row.k;
        const o = (n * rows + r) * 3;
        // Path frame (x, y left, z up) to three (X, Y up, Z = -y).
        p[o] = ax - fy * row.lat;
        p[o + 1] = height;
        p[o + 2] = -(ay + fx * row.lat);
        minY = Math.min(minY, height);
        // Lighter where the ground is higher, darker in the tire tracks, so
        // bumps read even from above.
        const lift = 1 + Math.max(-0.5, Math.min(0.7, bump * row.k * 7));
        const s = row.shade * lift;
        c[o] = this.base.r * s;
        c[o + 1] = this.base.g * s;
        c[o + 2] = this.base.b * s;
      }
      n++;
    }
    this.mesh.visible = n > 1;
    this.minY = Number.isFinite(minY) ? minY : 0;
    this.geo.setDrawRange(0, Math.max(0, n - 1) * (rows - 1) * 6);
    const pa = this.geo.attributes.position as THREE.BufferAttribute;
    const ca = this.geo.attributes.color as THREE.BufferAttribute;
    pa.clearUpdateRanges();
    ca.clearUpdateRanges();
    pa.addUpdateRange(0, n * rows * 3);
    ca.addUpdateRange(0, n * rows * 3);
    pa.needsUpdate = true;
    ca.needsUpdate = true;
    this.geo.computeVertexNormals();
  }
}

export class CarScene {
  readonly renderer: THREE.WebGLRenderer;
  private scene = new THREE.Scene();
  private camera = new THREE.PerspectiveCamera(38, 1, 0.05, 160);
  private controls: OrbitControls;
  private grid = new THREE.Group();
  private car = new THREE.Group();
  private body = new THREE.Group();
  private steeringWheel = new THREE.Group();
  private wheels = {} as Record<Corner, { steer: THREE.Group; camber: THREE.Group; disc: THREE.MeshStandardMaterial }>;
  private links: THREE.InstancedMesh;
  private shockMat: THREE.MeshStandardMaterial;
  private shocks: THREE.InstancedMesh;
  private vec = {} as Record<Corner, Arrow>;
  private vert = {} as Record<Corner, Arrow>;
  private bodyVec: Arrow;
  private shadow: THREE.Mesh;
  private ribbon = new TerrainRibbon();
  private frame = 0;
  private tween = 0;
  private lastCar = new THREE.Vector3();
  private hasTravel: boolean | null = null;

  constructor(private host: HTMLElement) {
    const r = new THREE.WebGLRenderer({ antialias: true, powerPreference: "high-performance" });
    r.setPixelRatio(Math.min(devicePixelRatio, 2));
    r.outputColorSpace = THREE.SRGBColorSpace;
    r.toneMapping = THREE.ACESFilmicToneMapping;
    r.toneMappingExposure = 1.05;
    host.appendChild(r.domElement);
    this.renderer = r;

    const s = this.scene;
    s.background = gradientTexture([[0, theme.sky[0]], [1, theme.sky[1]]], 4, 256);
    s.fog = new THREE.Fog(theme.sky[1], 16, 46);
    s.add(new THREE.HemisphereLight("#f2f2f4", theme.ground, 1.2));
    const key = new THREE.DirectionalLight("#fff1e0", 2.3);
    key.position.set(3, 6, -2.5);
    s.add(key);
    const fill = new THREE.DirectionalLight("#e8e8ee", 0.6);
    fill.position.set(-4, 3, 4);
    s.add(fill);

    this.controls = new OrbitControls(this.camera, r.domElement);
    this.controls.target.set(0, 0.5, 0);
    this.controls.maxPolarAngle = Math.PI * 0.495;
    this.controls.minDistance = 1.6;
    this.controls.maxDistance = 22;
    this.controls.addEventListener("change", () => this.requestRender());
    this.camera.position.set(...PRESETS.chase);

    // An endless grid: it snaps to the car, so it scrolls past as it drives.
    const fine = new THREE.GridHelper(80, 80, theme.borderStrong, theme.border);
    const coarse = new THREE.GridHelper(80, 16, "#4a4a52", "#4a4a52");
    for (const g of [fine, coarse]) {
      const m = g.material as THREE.LineBasicMaterial;
      m.transparent = true;
      m.opacity = g === coarse ? 0.6 : 0.4;
      m.depthWrite = false;
      this.grid.add(g);
    }
    s.add(this.grid, this.ribbon.mesh);

    this.buildBody();
    const metal = new THREE.MeshStandardMaterial({ color: "#c9d0dc", metalness: 0.6, roughness: 0.35 });
    this.links = new THREE.InstancedMesh(new THREE.CylinderGeometry(1, 1, 1, 8), metal, 8);
    this.links.instanceMatrix.setUsage(THREE.DynamicDrawUsage);
    this.links.frustumCulled = false;
    this.car.add(this.links);
    this.shockMat = new THREE.MeshStandardMaterial({ color: theme.yellow, metalness: 0.3, roughness: 0.4 });
    this.shocks = new THREE.InstancedMesh(new THREE.CylinderGeometry(1, 1, 1, 10), this.shockMat, 4);
    this.shocks.instanceMatrix.setUsage(THREE.DynamicDrawUsage);
    this.shocks.frustumCulled = false;
    this.car.add(this.shocks);
    for (const c of CORNERS) this.buildWheel(c);
    this.bodyVec = new Arrow(theme.accent, 0.022);
    this.car.add(this.bodyVec.group);

    this.shadow = new THREE.Mesh(
      new THREE.PlaneGeometry(2.6, 1.9),
      new THREE.MeshBasicMaterial({
        map: gradientTexture([[0, "rgba(0,0,0,0.55)"], [0.55, "rgba(0,0,0,0.25)"], [1, "rgba(0,0,0,0)"]], 128, 128, true),
        transparent: true,
        depthWrite: false,
      }),
    );
    this.shadow.rotation.x = -Math.PI / 2;
    this.car.add(this.shadow);
    s.add(this.car);
  }

  private buildBody() {
    const b = this.body;
    b.rotation.order = "YZX";
    b.position.y = BODY_Y;
    const V = (x: number, y: number, z: number) => new THREE.Vector3(x, y, z);

    const shape = new THREE.Shape();
    const L = 0.9;
    const W = 0.36;
    const rr = 0.14;
    shape.moveTo(-L + rr, -W);
    shape.lineTo(L - rr * 2, -W * 0.7);
    shape.quadraticCurveTo(L, -W * 0.55, L, 0);
    shape.quadraticCurveTo(L, W * 0.55, L - rr * 2, W * 0.7);
    shape.lineTo(-L + rr, W);
    shape.quadraticCurveTo(-L, W, -L, W - rr);
    shape.lineTo(-L, -W + rr);
    shape.quadraticCurveTo(-L, -W, -L + rr, -W);
    const pan = new THREE.Mesh(
      new THREE.ExtrudeGeometry(shape, { depth: 0.04, bevelEnabled: true, bevelSize: 0.01, bevelThickness: 0.01, bevelSegments: 2 }),
      new THREE.MeshStandardMaterial({ color: "#4a4a52", metalness: 0.5, roughness: 0.5 }),
    );
    pan.rotation.x = Math.PI / 2;
    pan.position.y = -0.02;
    b.add(pan);

    // Tube frame: one instanced mesh for every member.
    const tubes: [THREE.Vector3, THREE.Vector3][] = [];
    const hoop = (x: number, top: number, wTop: number, wBot: number, lean: number) => {
      const a = V(x, 0, -wBot);
      const bb = V(x + lean, top, -wTop);
      const c = V(x + lean, top, wTop);
      const d = V(x, 0, wBot);
      tubes.push([a, bb], [bb, c], [c, d], [a, d]);
      return { tl: bb, tr: c, bl: a, br: d };
    };
    const rear = hoop(-0.42, 1.05, 0.3, 0.36, 0.06);
    const front = hoop(0.2, 0.92, 0.27, 0.33, -0.08);
    tubes.push([rear.tl, front.tl], [rear.tr, front.tr]);
    const nose = { l: V(0.86, 0.06, -0.16), r: V(0.86, 0.06, 0.16), tl: V(0.7, 0.36, -0.18), tr: V(0.7, 0.36, 0.18) };
    tubes.push([front.tl, nose.tl], [front.tr, nose.tr], [nose.tl, nose.tr], [nose.tl, nose.l], [nose.tr, nose.r], [nose.l, nose.r]);
    tubes.push([front.bl, nose.l], [front.br, nose.r]);
    tubes.push([V(-0.42, 0.38, -0.36), V(0.2, 0.36, -0.32)], [V(-0.42, 0.38, 0.36), V(0.2, 0.36, 0.32)]);
    tubes.push([rear.bl, V(-0.9, 0.04, -0.26)], [rear.br, V(-0.9, 0.04, 0.26)], [V(-0.9, 0.04, -0.26), V(-0.9, 0.04, 0.26)]);
    tubes.push([V(-0.38, 0.7, -0.33), V(-0.9, 0.42, -0.24)], [V(-0.38, 0.7, 0.33), V(-0.9, 0.42, 0.24)], [V(-0.9, 0.42, -0.24), V(-0.9, 0.42, 0.24)]);
    tubes.push([V(-0.9, 0.04, -0.26), V(-0.9, 0.42, -0.24)], [V(-0.9, 0.04, 0.26), V(-0.9, 0.42, 0.24)]);
    const frameMat = new THREE.MeshStandardMaterial({ color: theme.frame, metalness: 0.55, roughness: 0.32 });
    const frame = new THREE.InstancedMesh(new THREE.CylinderGeometry(1, 1, 1, 10), frameMat, tubes.length);
    tubes.forEach(([a, c], i) => setTube(frame, i, a, c, 0.022));
    b.add(frame);

    const orange = new THREE.MeshStandardMaterial({ color: theme.body, metalness: 0.15, roughness: 0.45, side: THREE.DoubleSide });
    const noseCone = new THREE.Mesh(new THREE.CylinderGeometry(0.17, 0.32, 0.5, 4, 1), orange);
    noseCone.rotation.set(0, Math.PI / 4, -Math.PI / 2);
    noseCone.scale.set(1, 1, 0.55);
    noseCone.position.set(0.6, 0.18, 0);
    b.add(noseCone);
    for (const side of [-1, 1]) {
      const pod = new THREE.Mesh(new THREE.BoxGeometry(0.58, 0.2, 0.04), orange);
      pod.position.set(-0.1, 0.22, side * 0.35);
      b.add(pod);
    }

    const dark = new THREE.MeshStandardMaterial({ color: "#1f1f23", roughness: 0.85 });
    const seat = new THREE.Mesh(new THREE.BoxGeometry(0.34, 0.07, 0.38), dark);
    seat.position.set(-0.16, 0.08, 0);
    b.add(seat);
    const back = new THREE.Mesh(new THREE.BoxGeometry(0.07, 0.5, 0.38), dark);
    back.position.set(-0.34, 0.32, 0);
    back.rotation.z = 0.2;
    b.add(back);
    this.steeringWheel.add(new THREE.Mesh(new THREE.TorusGeometry(0.13, 0.016, 8, 32), dark));
    this.steeringWheel.position.set(0.18, 0.5, 0);
    this.steeringWheel.rotation.set(0, Math.PI / 2, 0.45, "YZX");
    b.add(this.steeringWheel);
    const engine = new THREE.Mesh(
      new THREE.BoxGeometry(0.3, 0.28, 0.3),
      new THREE.MeshStandardMaterial({ color: "#6a6a72", metalness: 0.6, roughness: 0.35 }),
    );
    engine.position.set(-0.66, 0.2, 0.06);
    b.add(engine);
    const cvt = new THREE.Mesh(
      new THREE.CylinderGeometry(0.15, 0.15, 0.08, 28),
      new THREE.MeshStandardMaterial({ color: "#2b2b30", metalness: 0.3, roughness: 0.6 }),
    );
    cvt.rotation.x = Math.PI / 2;
    cvt.position.set(-0.62, 0.22, -0.18);
    b.add(cvt);
    this.car.add(b);
  }

  private buildWheel(c: Corner) {
    const steer = new THREE.Group();
    hubLocal(c, steer.position);
    const camber = new THREE.Group();
    steer.add(camber);
    // Tire: a lathe of a rounded cross-section, so it reads as a real tire.
    const pts: THREE.Vector2[] = [];
    const hw = WHEEL_W / 2;
    const inner = WHEEL_R * 0.62;
    for (let i = 0; i <= 16; i++) {
      const a = -Math.PI / 2 + (i / 16) * Math.PI;
      pts.push(new THREE.Vector2(WHEEL_R - 0.045 + Math.cos(a) * 0.045, Math.sin(a) * hw));
    }
    pts.unshift(new THREE.Vector2(inner, -hw * 0.9));
    pts.push(new THREE.Vector2(inner, hw * 0.9));
    const tire = new THREE.Mesh(new THREE.LatheGeometry(pts, 40), new THREE.MeshStandardMaterial({ color: theme.tire, roughness: 0.95 }));
    tire.rotation.x = Math.PI / 2;
    camber.add(tire);
    const rim = new THREE.Mesh(
      new THREE.CylinderGeometry(inner, inner, WHEEL_W * 0.8, 28, 1, true),
      new THREE.MeshStandardMaterial({ color: theme.rim, metalness: 0.7, roughness: 0.3, side: THREE.DoubleSide }),
    );
    rim.rotation.x = Math.PI / 2;
    camber.add(rim);
    const face = new THREE.Mesh(
      new THREE.CircleGeometry(inner, 28),
      new THREE.MeshStandardMaterial({ color: "#808088", metalness: 0.7, roughness: 0.35, side: THREE.DoubleSide }),
    );
    face.position.z = (c[1] === "L" ? -1 : 1) * WHEEL_W * 0.3;
    camber.add(face);
    // Brake disc: glows with temperature.
    const disc = new THREE.MeshStandardMaterial({ color: "#8a8a92", metalness: 0.8, roughness: 0.35, emissive: "#000000" });
    const discMesh = new THREE.Mesh(new THREE.CylinderGeometry(inner * 0.78, inner * 0.78, 0.012, 28), disc);
    discMesh.rotation.x = Math.PI / 2;
    discMesh.position.z = (c[1] === "L" ? 1 : -1) * WHEEL_W * 0.32;
    camber.add(discMesh);
    this.car.add(steer);
    this.wheels[c] = { steer, camber, disc };
    const v = new Arrow(theme.blue, 0.016);
    const u = new Arrow(theme.green, 0.014);
    this.car.add(v.group, u.group);
    this.vec[c] = v;
    this.vert[c] = u;
  }

  resize() {
    const w = this.host.clientWidth;
    const h = this.host.clientHeight;
    if (!w || !h) return;
    this.renderer.setSize(w, h);
    this.camera.aspect = w / h;
    this.camera.updateProjectionMatrix();
    this.requestRender();
  }

  requestRender() {
    if (this.frame) return;
    this.frame = requestAnimationFrame(() => {
      this.frame = 0;
      this.renderer.render(this.scene, this.camera);
    });
  }

  /** Ease the camera to a preset around the car, relative to its heading. */
  view(preset: CameraPreset) {
    cancelAnimationFrame(this.tween);
    const from = this.camera.position.clone();
    const fromT = this.controls.target.clone();
    const base = this.car.position.clone();
    const off = new THREE.Vector3(...PRESETS[preset]).applyAxisAngle(UP, this.car.rotation.y);
    const to = base.clone().add(off);
    const toT = base.clone().add(new THREE.Vector3(0, preset === "top" ? 0 : 0.5, 0));
    const t0 = performance.now();
    const step = () => {
      const k = Math.min(1, (performance.now() - t0) / 350);
      const e = 1 - (1 - k) ** 3;
      this.camera.position.lerpVectors(from, to, e);
      this.controls.target.lerpVectors(fromT, toT, e);
      this.controls.update();
      this.requestRender();
      if (k < 1) this.tween = requestAnimationFrame(step);
    };
    step();
  }

  /** Replace the terrain. When the origin was rebased, `shift` (path frame
   *  meters, new minus old) moves the camera along so nothing jumps. */
  setTerrain(strip: TerrainStrip | null, shift?: { dx: number; dy: number; dz: number }) {
    if (shift) {
      const d = tmpV.set(-shift.dx, -shift.dz, shift.dy);
      this.camera.position.add(d);
      this.controls.target.add(d);
      this.lastCar.add(d);
    }
    this.ribbon.set(strip);
    this.requestRender();
  }

  private mountA = new THREE.Vector3();
  private mountB = new THREE.Vector3();
  private hub = new THREE.Vector3();
  private hubA = new THREE.Vector3();
  private hubB = new THREE.Vector3();
  private dir = new THREE.Vector3();
  private shockTop = new THREE.Vector3();
  private shockLow = new THREE.Vector3();
  private delta = new THREE.Vector3();

  pose(p: Pose) {
    const rad = THREE.MathUtils.degToRad;
    // Place the car: on the terrain when there is one; otherwise at the
    // origin with the grid turning under it.
    const yaw = rad(p.yaw ?? 0);
    if (p.position) {
      this.car.position.set(p.position.x, p.position.z, -p.position.y);
      this.car.rotation.set(0, yaw, 0);
      this.grid.rotation.y = 0;
    } else {
      this.car.position.set(0, 0, 0);
      this.car.rotation.set(0, 0, 0);
      this.grid.rotation.y = -yaw;
    }
    // Follow: the camera moves by however far the car moved (orbiting by
    // hand still works; it is relative to the car).
    this.delta.subVectors(this.car.position, this.lastCar);
    if (this.delta.lengthSq() > 0 && this.delta.lengthSq() < 2500) {
      this.camera.position.add(this.delta);
      this.controls.target.add(this.delta);
    }
    this.lastCar.copy(this.car.position);
    // Snap the grid to the car (5 m cells keep it seamless), below the ground.
    const below = p.position ? Math.min(this.ribbon.minY, this.car.position.y) - 0.15 : 0;
    this.grid.position.set(Math.round(this.car.position.x / 5) * 5, below, Math.round(this.car.position.z / 5) * 5);

    // Body: rests on the mean ground under the wheels, plus heave from travel.
    let travelSum = 0;
    let travelN = 0;
    let groundMean = 0;
    for (const c of CORNERS) {
      const k = p.corners[c];
      groundMean += k.ground / 4;
      if (k.travel !== null) {
        travelSum += k.travel;
        travelN++;
      }
    }
    const heave = travelN ? (travelSum / travelN - 90) / 1000 : 0;
    this.body.position.y = BODY_Y + groundMean - heave;
    this.body.rotation.set(rad(p.roll ?? 0), 0, -rad(p.pitch ?? 0));
    this.body.updateMatrix();
    this.shadow.position.y = groundMean + 0.004;
    this.shadow.scale.setScalar(1 - heave * 0.6);
    this.steeringWheel.rotation.x = rad(p.steer ?? 0) * 2;
    if (this.hasTravel !== travelN > 0) {
      this.hasTravel = travelN > 0;
      this.shockMat.color.set(this.hasTravel ? theme.green : theme.yellow);
    }

    CORNERS.forEach((c, i) => {
      const w = this.wheels[c];
      const k = p.corners[c];
      const side = c[1] === "L" ? -1 : 1;
      const hub = hubLocal(c, this.hub);
      hub.y += k.ground;
      w.steer.position.copy(hub);
      // Positive steering turns left, like positive yaw.
      w.steer.rotation.set(0, c[0] === "F" && p.steer !== null ? rad(Math.max(-35, Math.min(35, p.steer))) : 0, 0);
      w.camber.rotation.x = k.art !== null ? rad(k.art) * -side * 0.6 : 0;
      tempColor(k.temp, w.disc);

      // Arms from the body mounts (moving with roll/pitch) to the hub, and
      // the shock from the upper body mount to the lower arm.
      const ax = c[0] === "F" ? AXLE_X.F - 0.12 : AXLE_X.B + 0.1;
      this.mountA.set(ax, -0.02, side * 0.26).applyMatrix4(this.body.matrix);
      this.mountB.set(ax, 0.16, side * 0.24).applyMatrix4(this.body.matrix);
      this.hubA.set(hub.x, hub.y - 0.07, hub.z - side * 0.1);
      this.hubB.set(hub.x, hub.y + 0.09, hub.z - side * 0.11);
      setTube(this.links, i * 2, this.mountA, this.hubA, 0.016);
      setTube(this.links, i * 2 + 1, this.mountB, this.hubB, 0.014);
      this.shockTop.set(ax - 0.05 * Math.sign(ax), 0.42, side * 0.2).applyMatrix4(this.body.matrix);
      this.shockLow.lerpVectors(this.mountA, this.hubA, 0.7);
      setTube(this.shocks, i, this.shockTop, this.shockLow, 0.028);

      // Vectors in the car's frame: hub acceleration (X forward, Y left)
      // and vertical load, above each wheel.
      this.vec[c].group.position.set(hub.x, hub.y + WHEEL_R + 0.08, hub.z);
      this.vert[c].group.position.set(hub.x, hub.y + WHEEL_R + 0.08, hub.z);
      this.vec[c].set(this.dir.set(k.ax ?? 0, 0, -(k.ay ?? 0)), 0.2);
      this.vert[c].set(this.dir.set(0, k.az !== null ? k.az - G : 0, 0), 0.11);
    });
    this.links.instanceMatrix.needsUpdate = true;
    this.shocks.instanceMatrix.needsUpdate = true;
    this.bodyVec.group.position.set(0, BODY_Y + groundMean + 1.25 - heave, 0);
    this.bodyVec.set(this.dir.set(p.bodyAccel[0] ?? 0, 0, -(p.bodyAccel[1] ?? 0)), 0.22);
    this.requestRender();
  }

  dispose() {
    cancelAnimationFrame(this.frame);
    cancelAnimationFrame(this.tween);
    this.controls.dispose();
    this.scene.traverse((o) => {
      const m = o as THREE.Mesh;
      m.geometry?.dispose();
      const mats = Array.isArray(m.material) ? m.material : m.material ? [m.material] : [];
      for (const mat of mats) {
        (mat as THREE.MeshBasicMaterial).map?.dispose();
        mat.dispose();
      }
    });
    (this.scene.background as THREE.Texture | null)?.dispose();
    this.renderer.dispose();
    // Free the GL context now rather than at garbage collection; browsers
    // cap how many can be alive at once.
    this.renderer.forceContextLoss();
    this.renderer.domElement.remove();
  }
}

/** Brake disc color: steel when cool, orange then glowing red when hot. */
const DISC = new THREE.Color("#8a8a92");
const HOT = new THREE.Color("#ff7a2f");
function tempColor(t: number | null, mat: THREE.MeshStandardMaterial) {
  if (t === null || t < 80) {
    mat.color.copy(DISC);
    mat.emissive.setRGB(0, 0, 0);
    return;
  }
  const f = Math.min(1, (t - 80) / 320);
  mat.color.copy(DISC).lerp(HOT, f);
  mat.emissive.setRGB(1, 0.23, 0.12).multiplyScalar(f * 0.9);
}
