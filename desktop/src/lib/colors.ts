/** Series colors: distinct on the dark background, in assignment order. */
export const SERIES_COLORS = [
  "#5cb8ff",
  "#ffa04d",
  "#52d69b",
  "#ff6b8a",
  "#b796ff",
  "#ffd45c",
  "#45dbd3",
  "#ff86dc",
  "#a8d86e",
  "#ff9178",
];

export function nextColor(used: string[]): string {
  return SERIES_COLORS.find((c) => !used.includes(c)) ?? SERIES_COLORS[used.length % SERIES_COLORS.length];
}

/** A stable color per sidebar group (node), so groups are easy to tell apart. */
export function groupColor(name: string): string {
  let h = 0;
  for (let i = 0; i < name.length; i++) h = (h * 31 + name.charCodeAt(i)) >>> 0;
  return SERIES_COLORS[h % SERIES_COLORS.length];
}
