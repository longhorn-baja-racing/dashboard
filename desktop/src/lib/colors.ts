/** Series colors: distinct on the dark background, in assignment order. */
export const SERIES_COLORS = [
  "#4fb3ff",
  "#ff9e3d",
  "#5fd39a",
  "#ff6b8a",
  "#b48cff",
  "#ffd84d",
  "#3fd6d6",
  "#ff7ad9",
  "#9ccc65",
  "#ff8a65",
];

export function nextColor(used: string[]): string {
  return SERIES_COLORS.find((c) => !used.includes(c)) ?? SERIES_COLORS[used.length % SERIES_COLORS.length];
}
