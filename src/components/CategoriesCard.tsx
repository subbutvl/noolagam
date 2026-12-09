import { useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { ask } from "@tauri-apps/plugin-dialog";
import { nf, type CategoryCount } from "../lib/api";

const changed = () => window.dispatchEvent(new Event("groups-changed"));

/** Settings: add, rename and delete your own categories. */
export function CategoriesCard({ categories }: { categories: CategoryCount[] }) {
  const [name, setName] = useState("");
  const [editing, setEditing] = useState<number | null>(null);
  const [draft, setDraft] = useState("");
  const [error, setError] = useState<string | null>(null);
  const run = (p: Promise<unknown>, after?: () => void) =>
    p
      .then(() => {
        setError(null);
        after?.();
        changed();
      })
      .catch((e) => setError(String(e)));
  const list = categories.filter((c) => c.kind === "category");
  return (
    <section className="card" aria-labelledby="s-cats">
      <h2 id="s-cats">Categories</h2>
      <p className="muted-text">Make your own categories, then add books from Edit details, or select several books with Ctrl click.</p>
      <form
        className="row"
        onSubmit={(e) => {
          e.preventDefault();
          run(invoke("create_category", { name }), () => setName(""));
        }}
      >
        <input className="input grow" value={name} onChange={(e) => setName(e.target.value)} placeholder="New category name" aria-label="New category name" required />
        <button type="submit" className="btn btn-primary">
          Add category
        </button>
      </form>
      {error && <p className="error-text">{error}</p>}
      <ul className="backup-list">
        {list.map((c) => (
          <li key={c.id} className="row">
            {editing === c.id ? (
              <form
                className="grow row"
                onSubmit={(e) => {
                  e.preventDefault();
                  run(invoke("rename_category", { id: c.id, name: draft }), () => setEditing(null));
                }}
              >
                <input className="input grow" autoFocus value={draft} onChange={(e) => setDraft(e.target.value)} aria-label={`New name for ${c.name}`} />
                <button type="submit" className="btn btn-sm btn-primary">
                  Save
                </button>
                <button type="button" className="btn btn-sm btn-ghost" onClick={() => setEditing(null)}>
                  Cancel
                </button>
              </form>
            ) : (
              <>
                <div className="grow">
                  {c.name} <span className="muted-text">· {nf.format(c.count)} books</span>
                </div>
                <button
                  type="button"
                  className="linkbtn"
                  onClick={() => {
                    setEditing(c.id);
                    setDraft(c.name);
                  }}
                >
                  Rename
                </button>
                <button
                  type="button"
                  className="linkbtn"
                  onClick={async () => {
                    const yes = await ask(
                      c.count ? `Delete the category "${c.name}"? Its ${c.count} books stay in your library; they just lose this category.` : `Delete the category "${c.name}"?`,
                      { title: "Delete category", kind: "warning", okLabel: "Delete", cancelLabel: "Cancel" },
                    );
                    if (yes) run(invoke("delete_category", { id: c.id }));
                  }}
                >
                  Delete
                </button>
              </>
            )}
          </li>
        ))}
      </ul>
    </section>
  );
}
