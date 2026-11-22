// Display names for firmware enums that the catalog does not carry
// (firmware lbrlib/components/lbr_base/include/lbr/health.h).

export const RESET_REASONS = ["unknown", "power-on", "software", "panic", "watchdog", "brownout", "deep sleep", "external (reset pin)"];

export const NODE_STATES = ["BOOT", "RUN", "DEGRADED", "CONFIG_INVALID", "FAULT"];

export function resetReason(code: number): string {
  return RESET_REASONS[code] ?? `code ${code}`;
}

/** Label for a status value of a known status channel. */
export function statusLabel(channelId: string, value: number): string | null {
  if (channelId.endsWith("/heartbeat/state") || channelId.endsWith("/health/state")) return NODE_STATES[value] ?? null;
  if (channelId.endsWith("/health/reset_reason")) return RESET_REASONS[value] ?? null;
  return null;
}
