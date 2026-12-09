import type { ScanProgress } from "../lib/api";
import { nf } from "../lib/api";

type Props = { progress: ScanProgress | null; scanning: boolean; onCancel: () => void };

export function ScanBanner({ progress: p, scanning, onCancel }: Props) {
  if (!p) return null;
  if (!scanning && p.phase !== "offline" && p.phase !== "error") return null;

  if (p.phase === "offline" || p.phase === "error") {
    return (
      <div className="banner warn" role="status">
        <span style={{ fontWeight: 600 }}>{p.rootLabel}</span>
        <span>{p.message ?? (p.phase === "offline" ? "Drive not connected." : "Scan failed.")}</span>
      </div>
    );
  }

  const pct = (p.phase === "reading" || p.phase === "covers") && p.found > 0 ? Math.round((p.done / p.found) * 100) : null;
  if (p.phase === "covers") {
    return (
      <div className="banner" role="status" aria-live="polite">
        <span style={{ fontWeight: 600 }}>Making covers</span>
        <span>
          {nf.format(p.done)} of {nf.format(p.found)} books
        </span>
        <div className="bar" aria-hidden="true">
          <div style={{ width: `${pct ?? 0}%` }} />
        </div>
        <button type="button" className="btn btn-ghost btn-sm" style={{ color: "inherit", fontWeight: 600 }} onClick={onCancel}>
          Stop
        </button>
      </div>
    );
  }
  const detail =
    p.phase === "discovering"
      ? `Looking for books… ${nf.format(p.found)} found`
      : p.phase === "reading"
        ? `${nf.format(p.done)} of ${nf.format(p.found)} files · ${nf.format(p.new)} new · ${nf.format(p.changed)} changed` +
          (p.moved ? ` · ${nf.format(p.moved)} moved` : "")
        : "Checking drive…";

  return (
    <div className="banner" role="status" aria-live="polite">
      <span style={{ fontWeight: 600 }}>Scanning {p.rootLabel}</span>
      <span>{detail}</span>
      <div className="bar" aria-hidden="true">
        <div style={{ width: pct === null ? "8%" : `${pct}%` }} />
      </div>
      <button type="button" className="btn btn-ghost btn-sm" style={{ color: "inherit", fontWeight: 600 }} onClick={onCancel}>
        Cancel
      </button>
    </div>
  );
}
