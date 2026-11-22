// The palette, for code that draws on canvases (uPlot, the timeline, the GPS
// trace, three.js). Keep in step with the CSS variables in styles.css.

export const theme = {
  bg: "#1b1f29",
  bgDeep: "#161a22",
  panel: "#222733",
  panel2: "#2a303d",
  panel3: "#343b4a",
  border: "#323a49",
  borderStrong: "#414a5c",
  text: "#eef1f7",
  text2: "#c6ccd9",
  muted: "#929bb0",
  faint: "#5d677c",
  grid: "rgba(255,255,255,0.07)",
  gridStrong: "rgba(255,255,255,0.12)",
  accent: "#ff8a3d",
  blue: "#5cb8ff",
  green: "#52d69b",
  red: "#ff6b7d",
  yellow: "#ffc857",
  violet: "#b796ff",
  /** 3D scene. */
  sky: ["#3a4458", "#232937"] as const,
  ground: "#2a3040",
  body: "#ff7a2f",
  frame: "#e9edf5",
  tire: "#1d2027",
  rim: "#9aa3b5",
};

export type Theme = typeof theme;
