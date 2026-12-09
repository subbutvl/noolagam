import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { api, type ItemDetail } from "../lib/api";

const LABEL: Record<string, string> = {
  title: "title",
  authors: "authors",
  narrators: "narrators",
  series: "series",
  language: "language",
  publisher: "publisher",
  published: "published date",
  description: "description",
  categories: "categories",
  tags: "tags",
};
const split = (s: string) =>
  s
    .split(/[,;]/)
    .map((x) => x.trim())
    .filter(Boolean);

type Props = { item: ItemDetail; onClose: () => void; onSaved: () => void };

export function EditDetails({ item, onClose, onSaved }: Props) {
  const [f, setF] = useState({
    title: item.title,
    authors: item.authors.join(", "),
    narrators: item.narrators.join(", "),
    series: item.series ?? "",
    seriesIndex: item.seriesIndex != null ? String(item.seriesIndex) : "",
    language: item.language ?? "",
    publisher: item.publisher ?? "",
    published: item.published ?? "",
    description: item.description ?? "",
    tags: item.tags.join(", "),
  });
  const [cats, setCats] = useState<string[]>(item.categories);
  const [allCats, setAllCats] = useState<string[]>([]);
  const [newCat, setNewCat] = useState("");
  const [edited, setEdited] = useState<string[]>([]);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const set = (p: Partial<typeof f>) => {
    setF({ ...f, ...p });
    setError(null);
  };

  useEffect(() => {
    api
      .summary()
      .then((s) => setAllCats(s.categories.filter((c) => c.kind === "category").map((c) => c.name)))
      .catch(() => {});
    invoke<string[]>("get_edited_fields", { itemId: item.id })
      .then(setEdited)
      .catch(() => {});
  }, [item.id]);

  useEffect(() => {
    const k = (e: KeyboardEvent) => e.key === "Escape" && !busy && onClose();
    window.addEventListener("keydown", k);
    return () => window.removeEventListener("keydown", k);
  }, [busy, onClose]);

  const done = () => {
    window.dispatchEvent(new Event("groups-changed"));
    onSaved();
  };

  const submit = async (e: React.FormEvent) => {
    e.preventDefault();
    const idx = f.seriesIndex.trim() ? Number(f.seriesIndex.replace(",", ".")) : null;
    if (idx !== null && Number.isNaN(idx)) {
      setError("The series number must be a number, like 2 or 2.5.");
      return;
    }
    setBusy(true);
    setError(null);
    try {
      await invoke<string[]>("save_item_edit", {
        itemId: item.id,
        edit: {
          title: f.title,
          authors: split(f.authors),
          narrators: split(f.narrators),
          series: f.series,
          seriesIndex: idx,
          language: f.language,
          publisher: f.publisher,
          published: f.published,
          description: f.description,
          categories: cats,
          tags: split(f.tags),
        },
      });
      done();
    } catch (err) {
      setError(String(err));
      setBusy(false);
    }
  };

  const revert = async () => {
    setBusy(true);
    setError(null);
    try {
      await invoke("revert_item_edits", { itemId: item.id });
      done();
    } catch (err) {
      setError(String(err));
      setBusy(false);
    }
  };

  const options = Array.from(new Set([...allCats, ...cats])).sort((a, b) => a.localeCompare(b));
  const isAudio = item.kind === "audiobook";

  return (
    <div className="modal-backdrop" role="presentation" onClick={() => !busy && onClose()}>
      <form className="modal edit-modal" role="dialog" aria-modal="true" aria-labelledby="edit-title" onClick={(e) => e.stopPropagation()} onSubmit={submit}>
        <h2 id="edit-title">Edit details</h2>
        <p className="muted-text">Your changes are kept when the folder is scanned again. The book file isn't changed.</p>
        <div className="edit-grid">
          <label className="field wide">
            <span>Title</span>
            <input className="input" value={f.title} onChange={(e) => set({ title: e.target.value })} required autoFocus />
          </label>
          <label className="field wide">
            <span>Authors</span>
            <input className="input" value={f.authors} onChange={(e) => set({ authors: e.target.value })} placeholder="Separate names with commas" />
          </label>
          {isAudio && (
            <label className="field wide">
              <span>Narrators</span>
              <input className="input" value={f.narrators} onChange={(e) => set({ narrators: e.target.value })} placeholder="Separate names with commas" />
            </label>
          )}
          <label className="field">
            <span>Series</span>
            <input className="input" value={f.series} onChange={(e) => set({ series: e.target.value })} />
          </label>
          <label className="field narrow">
            <span>Number</span>
            <input className="input" value={f.seriesIndex} onChange={(e) => set({ seriesIndex: e.target.value })} inputMode="decimal" disabled={!f.series.trim()} />
          </label>
          <label className="field narrow">
            <span>Language</span>
            <input className="input" value={f.language} onChange={(e) => set({ language: e.target.value })} placeholder="ta, en" list="lang-codes" />
          </label>
          <label className="field">
            <span>Publisher</span>
            <input className="input" value={f.publisher} onChange={(e) => set({ publisher: e.target.value })} />
          </label>
          <label className="field narrow">
            <span>Published</span>
            <input className="input" value={f.published} onChange={(e) => set({ published: e.target.value })} placeholder="1955" />
          </label>
          <label className="field wide">
            <span>Description</span>
            <textarea className="input" rows={3} value={f.description} onChange={(e) => set({ description: e.target.value })} />
          </label>
          <fieldset className="field wide edit-cats">
            <legend>Categories</legend>
            <div className="chips">
              {options.map((c) => (
                <label key={c} className="chip-check">
                  <input type="checkbox" checked={cats.includes(c)} onChange={(e) => setCats(e.target.checked ? [...cats, c] : cats.filter((x) => x !== c))} />
                  {c}
                </label>
              ))}
              <input
                className="input input-sm"
                value={newCat}
                onChange={(e) => setNewCat(e.target.value)}
                onKeyDown={(e) => {
                  if (e.key === "Enter") {
                    e.preventDefault();
                    const n = newCat.trim();
                    if (n && !cats.includes(n)) setCats([...cats, n]);
                    setNewCat("");
                  }
                }}
                placeholder="New category, then Enter"
                aria-label="New category"
              />
            </div>
          </fieldset>
          <label className="field wide">
            <span>Tags</span>
            <input className="input" value={f.tags} onChange={(e) => set({ tags: e.target.value })} placeholder="Separate tags with commas" />
          </label>
        </div>
        <datalist id="lang-codes">
          <option value="ta">Tamil</option>
          <option value="en">English</option>
          <option value="hi">Hindi</option>
          <option value="te">Telugu</option>
          <option value="ml">Malayalam</option>
          <option value="kn">Kannada</option>
        </datalist>
        {edited.length > 0 && (
          <p className="muted-text">
            You edited the {edited.map((x) => LABEL[x] ?? x).join(", ")}.{" "}
            <button type="button" className="linkbtn" onClick={revert} disabled={busy}>
              Use the details from the file again
            </button>
          </p>
        )}
        {error && <p className="error-text">{error}</p>}
        <div className="modal-actions">
          <button type="button" className="btn btn-ghost" onClick={onClose} disabled={busy}>
            Cancel
          </button>
          <button type="submit" className="btn btn-primary" disabled={busy}>
            Save
          </button>
        </div>
      </form>
    </div>
  );
}
