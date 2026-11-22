/** `m:ss.mmm` (or `h:mm:ss.mmm`) of a microsecond offset. */
export function formatClock(us: number, decimals = 3): string {
  const neg = us < 0;
  const unit = 10 ** decimals;
  let s = Math.round((Math.abs(us) / 1e6) * unit) / unit;
  const h = Math.floor(s / 3600);
  s -= h * 3600;
  const m = Math.floor(s / 60);
  s -= m * 60;
  const sec = s.toFixed(decimals).padStart(decimals ? decimals + 3 : 2, "0");
  const body = h ? `${h}:${String(m).padStart(2, "0")}:${sec}` : `${m}:${sec}`;
  return neg ? `-${body}` : body;
}

/** Axis label for a time offset in seconds, sized to the visible span. */
export function formatAxisTime(seconds: number, spanSeconds: number): string {
  const decimals = spanSeconds < 2 ? 3 : spanSeconds < 20 ? 2 : spanSeconds < 120 ? 1 : 0;
  return formatClock(seconds * 1e6, decimals);
}

export function formatValue(v: number | null | undefined, unit = ""): string {
  if (v === null || v === undefined || Number.isNaN(v)) return "--";
  const a = Math.abs(v);
  let text: string;
  if (a !== 0 && (a >= 1e7 || a < 1e-3)) text = v.toExponential(3);
  else if (Number.isInteger(v)) text = String(v);
  else text = v.toFixed(a >= 1000 ? 0 : a >= 100 ? 1 : a >= 1 ? 2 : 3).replace(/\.?0+$/, "");
  return unit ? `${text} ${unit}` : text;
}

export function formatBytes(n: number): string {
  if (n < 1024) return `${n} B`;
  if (n < 1024 * 1024) return `${(n / 1024).toFixed(1)} KB`;
  if (n < 1024 ** 3) return `${(n / 1024 / 1024).toFixed(1)} MB`;
  return `${(n / 1024 ** 3).toFixed(2)} GB`;
}

export function formatCount(n: number): string {
  if (n < 1000) return String(n);
  if (n < 1e6) return `${(n / 1e3).toFixed(n < 1e4 ? 1 : 0)}k`;
  return `${(n / 1e6).toFixed(n < 1e7 ? 2 : 1)}M`;
}

/** Firmware version word: the raw number and hex (its packing is firmware-defined). */
export function formatFirmware(v: number): string {
  return `${v} (0x${v.toString(16)})`;
}

/** The unit to show for a channel: its catalog unit, or one implied by a
 *  car logic output's name when the firmware declares none (Vehicle/SpeedKph). */
export function displayUnit(id: string, unit: string): string {
  if (unit) return unit;
  if (/Kph$/i.test(id)) return "km/h";
  if (/Mph$/i.test(id)) return "mph";
  return "";
}
