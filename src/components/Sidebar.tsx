import { useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import type { CategoryCount, Summary, View } from "../lib/api";
import { nf } from "../lib/api";
import { isTamil } from "./Cover";

export type Screen =
  | { kind: "library"; view: View; category?: { id: number; name: string; kind: "category" | "tag" } }
  | { kind: "group"; id: number; name: string }
  | { kind: "suggestions" }
  | { kind: "duplicates" }
  | { kind: "reports" }
  | { kind: "settings" };

type Props = { screen: Screen; summary: Summary | null; onNavigate: (s: Screen) => void };

export function Sidebar({ screen, summary, onNavigate }: Props) {
  const [adding, setAdding] = useState(false);
  const [newName, setNewName] = useState("");
  const [catError, setCatError] = useState<string | null>(null);
  const addCategory = () => {
    const name = newName.trim();
    if (!name) {
      setAdding(false);
      return;
    }
    invoke<number>("create_category", { name })
      .then((id) => {
        setAdding(false);
        setNewName("");
        setCatError(null);
        window.dispatchEvent(new Event("groups-changed"));
        onNavigate({ kind: "library", view: "all", category: { id, name, kind: "category" } });
      })
      .catch((e) => setCatError(String(e)));
  };
  const isActive = (target: Screen) => {
    if (screen.kind !== target.kind) return false;
    if (screen.kind === "settings" || screen.kind === "suggestions" || screen.kind === "duplicates" || screen.kind === "reports") return true;
    if (screen.kind === "group" || target.kind !== "library") return false;
    return screen.view === target.view && screen.category?.id === target.category?.id;
  };
  const item = (label: string, target: Screen, count?: number) => (
    <button
      key={`${label}-${target.kind === "library" ? target.category?.id ?? target.view : target.kind}`}
      type="button"
      className="nav-item"
      aria-current={isActive(target) ? "page" : undefined}
      onClick={() => onNavigate(target)}
    >
      <span className="nav-label" lang={isTamil(label) ? "ta" : undefined}>
        {label}
      </span>
      {count !== undefined && <span className="nav-count">{nf.format(count)}</span>}
    </button>
  );
  const catItem = (c: CategoryCount) =>
    item(c.kind === "tag" ? `#${c.name}` : c.name, { kind: "library", view: "all", category: c }, c.count);

  const s = summary;
  const categories = s?.categories.filter((c) => c.kind === "category") ?? [];

  return (
    <nav className="sidebar" aria-label="Library">
      <div className="brand">
        <div className="brand-mark" aria-hidden="true">நூ</div>
        <div>
          <div className="brand-name">Noolagam</div>
          <div className="brand-sub" lang="ta">நூலகம்</div>
        </div>
      </div>

      <div className="nav-scroll">
        <div className="nav-section">
          <div className="nav-title">Library</div>
          {item("All books", { kind: "library", view: "all" }, s?.total)}
          {item("Continue reading", { kind: "library", view: "reading" })}
          {item("Ebooks", { kind: "library", view: "ebook" }, s?.ebooks)}
          {item("Comics", { kind: "library", view: "comic" }, s?.comics)}
          {item("Audiobooks", { kind: "library", view: "audiobook" }, s?.audiobooks)}
          {s && s.linked > 0 && item("Read and listen", { kind: "library", view: "linked" }, s.linked)}
          {item("Series", { kind: "library", view: "series" }, s?.series)}
          {s && s.magazines > 0 && item("Magazine groups", { kind: "library", view: "magazines" }, s.magazines)}
        </div>

        <div className="nav-section">
          <div className="nav-title">Categories</div>
          {categories.map(catItem)}
          {adding ? (
            <form
              className="nav-add"
              onSubmit={(e) => {
                e.preventDefault();
                addCategory();
              }}
            >
              <input
                className="input input-sm"
                autoFocus
                value={newName}
                onChange={(e) => {
                  setNewName(e.target.value);
                  setCatError(null);
                }}
                onKeyDown={(e) => e.key === "Escape" && setAdding(false)}
                placeholder="Category name"
                aria-label="New category name"
              />
              {catError && <div className="error-text">{catError}</div>}
            </form>
          ) : (
            <button type="button" className="nav-item nav-more" onClick={() => setAdding(true)}>
              + New category
            </button>
          )}
        </div>

        <div className="nav-section">
          <div className="nav-title">Tools</div>
          {item("Group suggestions", { kind: "suggestions" }, s?.suggestions)}
          {item("Duplicates", { kind: "duplicates" }, s?.duplicates)}
          {item("Missing", { kind: "library", view: "missing" }, s?.missing)}
          {item("Reports", { kind: "reports" })}
          {item("Settings", { kind: "settings" })}
        </div>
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
