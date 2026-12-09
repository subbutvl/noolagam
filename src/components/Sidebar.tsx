import type { Summary, View } from "../lib/api";
import { nf } from "../lib/api";

export type Screen = { kind: "library"; view: View } | { kind: "settings" };

type Props = { screen: Screen; summary: Summary | null; onNavigate: (s: Screen) => void };

export function Sidebar({ screen, summary, onNavigate }: Props) {
  const item = (label: string, target: Screen, count?: number) => {
    const active =
      screen.kind === target.kind && (target.kind !== "library" || (screen.kind === "library" && screen.view === target.view));
    return (
      <button
        key={label}
        type="button"
        className="nav-item"
        aria-current={active ? "page" : undefined}
        onClick={() => onNavigate(target)}
      >
        <span>{label}</span>
        {count !== undefined && <span className="nav-count">{nf.format(count)}</span>}
      </button>
    );
  };
  const s = summary;
  return (
    <nav className="sidebar" aria-label="Library">
      <div className="brand">
        <div className="brand-mark" aria-hidden="true">நூ</div>
        <div>
          <div className="brand-name">Noolagam</div>
          <div className="brand-sub" lang="ta">நூலகம்</div>
        </div>
      </div>

      <div className="nav-section">
        <div className="nav-title">Library</div>
        {item("All books", { kind: "library", view: "all" }, s?.total)}
        {item("Continue reading", { kind: "library", view: "reading" })}
        {item("Ebooks", { kind: "library", view: "ebook" }, s?.ebooks)}
        {item("Comics", { kind: "library", view: "comic" }, s?.comics)}
        {item("Audiobooks", { kind: "library", view: "audiobook" }, s?.audiobooks)}
      </div>

      <div className="nav-section">
        <div className="nav-title">Tools</div>
        {item("Missing", { kind: "library", view: "missing" }, s?.missing)}
        {item("Settings", { kind: "settings" })}
      </div>

      {s && s.roots.length > 0 && (
        <div className="drives" aria-label="Library folders">
          <div className="nav-title" style={{ padding: 0 }}>Folders</div>
          {s.roots.map((r) => (
            <div key={r.id} className="drive" title={r.path}>
              <span className={`dot${r.online ? " on" : ""}`} aria-hidden="true" />
              <span className="drive-name">
                {r.label ?? r.path}
                {r.volumeLabel ? ` (${r.volumeLabel})` : ""}
              </span>
              <span className="drive-state">{r.online ? "Online" : "Offline"}</span>
            </div>
          ))}
        </div>
      )}
    </nav>
  );
}
