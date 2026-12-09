import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { openUrl } from "@tauri-apps/plugin-opener";

export type AdaptType = "movie" | "tv" | "web" | "play";
export type Adaptation = { id: number; itemId: number; title: string; type: AdaptType; year: number | null; language: string | null; url: string | null };

const TYPE_LABEL: Record<AdaptType, string> = { movie: "Movie", tv: "TV series", web: "Web series", play: "Play" };

export const adaptApi = {
  list: (itemId: number) => invoke<Adaptation[]>("list_adaptations", { itemId }),
  save: (adaptation: Adaptation) => invoke<number>("save_adaptation", { adaptation }),
  remove: (id: number) => invoke<void>("delete_adaptation", { id }),
};

const blank = (itemId: number, title: string): Adaptation => ({ id: 0, itemId, title, type: "movie", year: null, language: null, url: null });

/** The details panel's "Adapted to screen" section. */
export function Adaptations({ itemId, bookTitle, onChanged }: { itemId: number; bookTitle: string; onChanged: () => void }) {
  const [list, setList] = useState<Adaptation[]>([]);
  const [form, setForm] = useState<Adaptation | null>(null);
  const [error, setError] = useState<string | null>(null);
  const load = () =>
    adaptApi
      .list(itemId)
      .then(setList)
      .catch((e) => setError(String(e)));
  useEffect(() => {
    setForm(null);
    setError(null);
    load();
  }, [itemId]);

  const save = async () => {
    if (!form) return;
    try {
      await adaptApi.save(form);
      setForm(null);
      setError(null);
      await load();
      onChanged();
    } catch (e) {
      setError(String(e));
    }
  };
  const google = (a: Adaptation) =>
    openUrl(`https://www.google.com/search?q=${encodeURIComponent(`"${a.title}" ${a.year ?? ""} ${TYPE_LABEL[a.type]}`)}`);

  return (
    <section className="adapt" aria-label="Adapted to screen">
      <div className="adapt-head">
        <h3>Adapted to screen{list.length ? ` · ${list.length}` : ""}</h3>
        {!form && (
          <button type="button" className="linkbtn" onClick={() => setForm(blank(itemId, bookTitle))}>
            Add
          </button>
        )}
      </div>
      {list.length > 0 && (
        <ul className="adapt-list">
          {list.map((a) => (
            <li key={a.id} className="adapt-item">
              <strong>{a.title}</strong>
              <span className="adapt-meta">{[TYPE_LABEL[a.type], a.year, a.language].filter(Boolean).join(" · ")}</span>
              <span className="adapt-links">
                {a.url && (
                  <button type="button" className="linkbtn" onClick={() => openUrl(a.url!)}>
                    Open link
                  </button>
                )}
                <button type="button" className="linkbtn" onClick={() => google(a)}>
                  Search on Google
                </button>
                <button type="button" className="linkbtn" onClick={() => setForm(a)}>
                  Edit
                </button>
                <button
                  type="button"
                  className="linkbtn"
                  onClick={() =>
                    adaptApi
                      .remove(a.id)
                      .then(load)
                      .then(onChanged)
                      .catch((e) => setError(String(e)))
                  }
                >
                  Remove
                </button>
              </span>
            </li>
          ))}
        </ul>
      )}
      {form && (
        <form
          className="adapt-form"
          onSubmit={(e) => {
            e.preventDefault();
            save();
          }}
        >
          <input className="input wide" value={form.title} onChange={(e) => setForm({ ...form, title: e.target.value })} placeholder="Title" aria-label="Adaptation title" required />
          <select className="select" value={form.type} onChange={(e) => setForm({ ...form, type: e.target.value as AdaptType })} aria-label="Type">
            {(Object.keys(TYPE_LABEL) as AdaptType[]).map((t) => (
              <option key={t} value={t}>
                {TYPE_LABEL[t]}
              </option>
            ))}
          </select>
          <input
            className="input"
            inputMode="numeric"
            value={form.year ?? ""}
            onChange={(e) => {
              const v = e.target.value.replace(/\D/g, "").slice(0, 4);
              setForm({ ...form, year: v ? Number(v) : null });
            }}
            placeholder="Year"
            aria-label="Year"
          />
          <input className="input" value={form.language ?? ""} onChange={(e) => setForm({ ...form, language: e.target.value })} placeholder="Language" aria-label="Language" />
          <input className="input" value={form.url ?? ""} onChange={(e) => setForm({ ...form, url: e.target.value })} placeholder="Link (optional)" aria-label="Link" />
          <div className="add-group-actions wide">
            <button type="submit" className="btn btn-primary btn-sm">
              Save
            </button>
            <button type="button" className="btn btn-ghost btn-sm" onClick={() => setForm(null)}>
              Cancel
            </button>
          </div>
        </form>
      )}
      {error && <p className="error-text">{error}</p>}
    </section>
  );
}
