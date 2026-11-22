import type { SessionSummary } from "../backend";
import { resetReason } from "../lib/firmware";
import { formatBytes, formatClock, formatCount, formatFirmware } from "../lib/format";

interface Check {
  ok: boolean;
  text: string;
}

function checks(s: SessionSummary): Check[] {
  const i = s.integrity;
  const out: Check[] = [];
  out.push(
    i.catalog_checked
      ? { ok: true, text: `Signal catalog ${s.catalog_hash} matches the log` }
      : { ok: false, text: "Signal catalog not checked (no SESSION record)" },
  );
  if (!s.live) {
    out.push(i.end_record ? { ok: true, text: "Log closed cleanly (END record)" } : { ok: false, text: "No END record: the log was not closed cleanly (power loss?)" });
  }
  out.push(
    i.corrupt_regions
      ? { ok: false, text: `${i.corrupt_regions} corrupt region(s), ${formatBytes(i.skipped_bytes)} skipped` }
      : { ok: true, text: "No corrupt regions" },
  );
  if (i.truncated_tail) out.push({ ok: false, text: `Incomplete record at the end (${i.truncated_tail} bytes ignored)` });
  if (i.dropped_records) out.push({ ok: false, text: `The logger dropped ${i.dropped_records} record(s) (${formatBytes(i.dropped_bytes)}) while writing` });
  if (i.malformed_records) out.push({ ok: false, text: `${i.malformed_records} record(s) with a valid CRC but undecodable content` });
  if (i.unknown_records) out.push({ ok: true, text: `${i.unknown_records} record(s) of a type this app does not know (skipped by length)` });
  if (s.link) {
    const l = s.link;
    out.push(l.lost_packets ? { ok: false, text: `${l.lost_packets} packet(s) lost on the link` } : { ok: true, text: "No packets lost on the link" });
    if (l.rejected_frames) out.push({ ok: false, text: `${l.rejected_frames} rejected frame(s)${l.last_error ? `: ${l.last_error}` : ""}` });
  }
  for (const n of i.notes) out.push({ ok: true, text: n });
  return out;
}

export function SessionPanel({ summary }: { summary: SessionSummary | null }) {
  if (!summary) return <div className="panel-empty">No session open.</div>;
  const m = summary.meta;
  const span = summary.time_range ? summary.time_range[1] - summary.time_range[0] : 0;
  return (
    <div className="session-panel">
      <section className="card">
        <h3>Source</h3>
        <dl>
          <dt>From</dt>
          <dd className="mono">{summary.source}</dd>
          <dt>Duration</dt>
          <dd>{formatClock(span, 1)}</dd>
          <dt>Signals</dt>
          <dd>{summary.channels.length}</dd>
          <dt>Samples</dt>
          <dd>{formatCount(summary.sample_count)}</dd>
          <dt>Records</dt>
          <dd>{formatCount(summary.integrity.records)}</dd>
          <dt>Protocol</dt>
          <dd>v{summary.protocol_version}, catalog {summary.catalog_hash}</dd>
        </dl>
      </section>
      <section className="card">
        <h3>Integrity</h3>
        <ul className="checks">
          {checks(summary).map((c, i) => (
            <li key={i} className={c.ok ? "ok" : "warn"}>
              <span className="check-icon">{c.ok ? "OK" : "!"}</span>
              {c.text}
            </li>
          ))}
        </ul>
        {summary.integrity.regions.length > 0 && (
          <details>
            <summary>Skipped regions</summary>
            <ul className="mono small">
              {summary.integrity.regions.map(([o, n]) => (
                <li key={o}>offset {o}: {n} bytes</li>
              ))}
            </ul>
          </details>
        )}
      </section>
      {m && (
        <section className="card">
          <h3>Session record</h3>
          <dl>
            <dt>Logger</dt>
            <dd>{m.logger}</dd>
            <dt>Firmware</dt>
            <dd>{formatFirmware(m.fw_version)}</dd>
            <dt>Boot count</dt>
            <dd>{m.boot_count}</dd>
            <dt>Reset reason</dt>
            <dd>{resetReason(m.reset_reason)}</dd>
            <dt>Start time</dt>
            <dd>{formatClock(m.start_time_us)} after Central boot</dd>
            <dt>Config CRC</dt>
            <dd className="mono">{m.config_crc.toString(16).padStart(8, "0")}</dd>
          </dl>
          {m.config.length > 0 && (
            <>
              <h4>Configuration</h4>
              <table className="kv">
                <tbody>
                  {m.config.map(([k, v], i) => (
                    <tr key={i}>
                      <td className="mono">{k}</td>
                      <td className="mono">{v}</td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </>
          )}
        </section>
      )}
    </div>
  );
}
