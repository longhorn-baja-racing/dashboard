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
