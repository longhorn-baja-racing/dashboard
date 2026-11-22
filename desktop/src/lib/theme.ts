// The palette, for code that draws on canvases (uPlot, the timeline, the GPS
// trace, three.js). Neutral graphite with one orange accent; keep in step
// with the CSS variables in styles.css.

export const theme = {
  chrome: "#161618",
  bg: "#1c1c1f",
  bgDeep: "#141416",
  panel: "#242428",
  panel2: "#2b2b30",
  panel3: "#34343a",
  border: "#2c2c31",
  borderStrong: "#3a3a41",
  text: "#ececee",
  text2: "#b9b9c0",
  muted: "#8a8a93",
  faint: "#5e5e66",
  grid: "rgba(255,255,255,0.06)",
  gridStrong: "rgba(255,255,255,0.11)",
  accent: "#f08a3c",
  /** Data and status hues, used sparingly. */
  blue: "#6ea8e0",
  green: "#6cc58a",
  red: "#e5675f",
  yellow: "#d9a441",
  /** 3D scene: a neutral studio, not a blue sky. */
  sky: ["#38383d", "#1f1f22"] as const,
  ground: "#26262a",
  body: "#e2732b",
  frame: "#d9d9de",
  tire: "#1a1a1d",
  rim: "#a2a2aa",
};

export type Theme = typeof theme;
