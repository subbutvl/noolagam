import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { api, nf, type CategoryCount } from "../lib/api";
import { groupsChanged } from "../lib/groups";
import { AddToGroup } from "./DetailPanel";
import { isTamil } from "./Cover";

export type Picked = { id: number; kind: string; title: string };

/** "Chapter 2" before "Chapter 10". */
export const natural = (a: string, b: string) => a.localeCompare(b, undefined, { numeric: true, sensitivity: "base" });

/** The words the titles share at the start, for a combined book's name. */
export function commonTitle(titles: string[]): string {
  if (titles.length === 0) return "";
  const words = titles.map((t) => t.split(/\s+/));
  const out: string[] = [];
  for (let i = 0; i < words[0].length; i++) {
    const w = words[0][i];
    if (words.every((x) => x[i]?.toLowerCase() === w.toLowerCase())) out.push(w);
    else break;
  }
  return out
    .join(" ")
    .replace(/[\s\-–—_:,.(]*(chapter|ch|part|disc|track|அத்தியாயம்|பாகம்)?[\s\-–—_:,.]*$/i, "")
    .trim();
}

/** Ordering list with move up and down, then Combine. */
export function CombineAudiobooks({
  items,
  defaultTitle,
  onDone,
  onCancel,
}: {
  items: Picked[];
  defaultTitle?: string;
  onDone: (id: number) => void;
  onCancel: () => void;
}) {
  const [order, setOrder] = useState<Picked[]>(items);
  const [title, setTitle] = useState(defaultTitle || commonTitle(items.map((i) => i.title)) || items[0]?.title || "");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const move = (i: number, d: number) => {
    const j = i + d;
    if (j < 0 || j >= order.length) return;
    const next = [...order];
    [next[i], next[j]] = [next[j], next[i]];
    setOrder(next);
  };
  return (
    <form
      className="combine"
      onSubmit={(e) => {
        e.preventDefault();
        setBusy(true);
        setError(null);
        invoke<number>("combine_audiobooks", { itemIds: order.map((o) => o.id), title })
          .then((id) => {
            groupsChanged();
            onDone(id);
          })
          .catch((err) => {
            setError(String(err));
            setBusy(false);
          });
      }}
    >
      <p className="muted-text">
        These {order.length} files become one audiobook that plays straight through, in this order. Bookmarks, positions and ebook links move with them.
      </p>
      <label className="field">
        <span>Name of the audiobook</span>
        <input className="input" value={title} onChange={(e) => setTitle(e.target.value)} required aria-label="Name of the audiobook" />
      </label>
      <ol className="combine-list">
        {order.map((o, i) => (
          <li key={o.id}>
            <span className="combine-title" lang={isTamil(o.title) ? "ta" : undefined}>
              {o.title}
            </span>
            <button type="button" className="linkbtn" onClick={() => move(i, -1)} disabled={i === 0} aria-label={`Move ${o.title} up`}>
              ↑
            </button>
            <button type="button" className="linkbtn" onClick={() => move(i, 1)} disabled={i === order.length - 1} aria-label={`Move ${o.title} down`}>
              ↓
            </button>
          </li>
        ))}
      </ol>
      {error && <p className="error-text">{error}</p>}
      <div className="add-group-actions">
        <button type="submit" className="btn btn-primary btn-sm" disabled={busy}>
          {busy ? "Combining…" : "Combine into one audiobook"}
        </button>
        <button type="button" className="btn btn-ghost btn-sm" onClick={onCancel} disabled={busy}>
          Cancel
        </button>
      </div>
    </form>
  );
}

function AddToCategory({ itemIds, onDone, onError }: { itemIds: number[]; onDone: () => void; onError: (e: string) => void }) {
  const [cats, setCats] = useState<CategoryCount[]>([]);
  const [choice, setChoice] = useState("");
  const [name, setName] = useState("");
  useEffect(() => {
    api
      .summary()
      .then((s) => setCats(s.categories.filter((c) => c.kind === "category")))
      .catch(() => {});
  }, []);
  return (
    <form
      className="add-group"
      onSubmit={async (e) => {
        e.preventDefault();
        try {
          const id = choice ? Number(choice) : await invoke<number>("create_category", { name });
          await invoke("add_to_category", { categoryId: id, itemIds });
          groupsChanged();
          onDone();
        } catch (err) {
          onError(String(err));
        }
      }}
    >
      <select className="select" value={choice} onChange={(e) => setChoice(e.target.value)} aria-label="Category">
        <option value="">New category…</option>
        {cats.map((c) => (
          <option key={c.id} value={c.id}>
            {c.name}
          </option>
        ))}
      </select>
      {!choice && <input className="input" value={name} onChange={(e) => setName(e.target.value)} placeholder="Category name" aria-label="New category name" required />}
      <div className="add-group-actions">
        <button type="submit" className="btn btn-primary btn-sm">
          {choice ? "Add" : "Create and add"}
        </button>
        <button type="button" className="btn btn-ghost btn-sm" onClick={onDone}>
          Cancel
        </button>
      </div>
    </form>
  );
}

/** Takes the details panel's place while several books are selected. */
export function SelectionPanel({ items, onClear, onCombined }: { items: Picked[]; onClear: () => void; onCombined: (id: number) => void }) {
  const [mode, setMode] = useState<"group" | "category" | "combine" | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [done, setDone] = useState<string | null>(null);
  const allAudio = items.every((i) => i.kind === "audiobook");
  useEffect(() => {
    setDone(null);
    setError(null);
  }, [items.length]);
  const finished = (msg: string) => {
    setMode(null);
    setDone(msg);
  };
  return (
    <aside className="detail selection" aria-label="Selected books">
      <div className="selection-head">
        <h2>{nf.format(items.length)} books selected</h2>
        <button type="button" className="btn btn-ghost btn-sm" onClick={onClear}>
          Clear
        </button>
      </div>
      <p className="muted-text">Ctrl click adds or removes a book. Shift click selects a run of books.</p>
      <ul className="selection-list">
        {[...items].sort((a, b) => natural(a.title, b.title)).map((i) => (
          <li key={i.id} lang={isTamil(i.title) ? "ta" : undefined}>
            {i.title}
          </li>
        ))}
      </ul>
      {mode === null && (
        <div className="actions">
          <button type="button" className="btn btn-primary" onClick={() => setMode("group")}>
            Add to group
          </button>
          <button type="button" className="btn" onClick={() => setMode("category")}>
            Add to category
          </button>
          {allAudio && (
            <button type="button" className="btn" onClick={() => setMode("combine")} title="For an audiobook split into one file per chapter">
              Combine into one audiobook
            </button>
          )}
        </div>
      )}
      {mode === "group" && (
        <AddToGroup
          itemIds={[...items].sort((a, b) => natural(a.title, b.title)).map((i) => i.id)}
          suggestedName={commonTitle(items.map((i) => i.title))}
          onDone={() => finished("Added to the group.")}
          onError={setError}
        />
      )}
      {mode === "category" && <AddToCategory itemIds={items.map((i) => i.id)} onDone={() => finished("Added to the category.")} onError={setError} />}
      {mode === "combine" && (
        <CombineAudiobooks items={[...items].sort((a, b) => natural(a.title, b.title))} onDone={onCombined} onCancel={() => setMode(null)} />
      )}
      {done && <p role="status">{done}</p>}
      {error && <p className="error-text">{error}</p>}
    </aside>
  );
}
