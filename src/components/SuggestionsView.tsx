import { useCallback, useEffect, useState } from "react";
import { coverUrl } from "../lib/api";
import { groupsApi, groupsChanged, typeLabel, type GroupSummary, type GroupType } from "../lib/groups";
import { isTamil } from "./Cover";

type Props = { dataDir: string | undefined; onOpenGroup: (id: number, name: string) => void };

/** Suggested groups waiting for Subbu: accept, rename, edit or reject each. */
export function SuggestionsView({ dataDir, onOpenGroup }: Props) {
  const [list, setList] = useState<GroupSummary[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [renaming, setRenaming] = useState<number | null>(null);
  const [name, setName] = useState("");
  const [type, setType] = useState<GroupType>("series");
  const [busy, setBusy] = useState(false);

  const load = useCallback(() => {
    groupsApi
      .list("suggested")
      .then(setList)
      .catch((e) => setError(String(e)));
  }, []);
  useEffect(load, [load]);

  const run = async (f: () => Promise<unknown>) => {
    try {
      setError(null);
      await f();
      groupsChanged();
      load();
    } catch (e) {
      setError(String(e));
    }
  };

  if (!list) return <div className="suggestions" aria-busy="true" />;
  const high = list.filter((g) => g.confidence === "high");

  return (
    <div className="suggestions">
      <div className="suggest-head">
        <p>
          Noolagam found these groups from series details in the books and from titles that end in an issue number or date. Nothing is grouped
          until you accept it.
        </p>
        <div className="group-actions">
          <button
            type="button"
            className="btn btn-sm"
            disabled={busy}
            onClick={() => {
              setBusy(true);
              run(() => groupsApi.suggest()).finally(() => setBusy(false));
            }}
          >
            Look again
          </button>
          {high.length > 0 && (
            <button type="button" className="btn btn-primary btn-sm" onClick={() => run(() => groupsApi.accept(high.map((g) => g.id)))}>
              Accept all {high.length} from series details
            </button>
          )}
        </div>
      </div>
      {error && <p className="error-text">{error}</p>}
      {list.length === 0 && <div className="empty-small">No suggestions waiting. New ones appear after a scan finds books that belong together.</div>}
      <ul className="suggest-list">
        {list.map((g) => (
          <li key={g.id} className="suggest-card">
            <div className="suggest-covers" aria-hidden="true">
              {g.covers.map((c, i) => (
                <span key={i} className="suggest-cover" style={c ? { backgroundImage: `url("${coverUrl(dataDir, c)}")` } : undefined} />
              ))}
            </div>
            <div className="suggest-body">
              {renaming === g.id ? (
                <form
                  className="group-edit"
                  onSubmit={(e) => {
                    e.preventDefault();
                    run(() => groupsApi.update(g.id, name, type)).then(() => setRenaming(null));
                  }}
                >
                  <input className="input" autoFocus value={name} onChange={(e) => setName(e.target.value)} aria-label="Group name" />
                  <select className="select" value={type} onChange={(e) => setType(e.target.value as GroupType)} aria-label="Group type">
                    <option value="series">Series</option>
                    <option value="magazine">Magazine</option>
                  </select>
                  <button type="submit" className="btn btn-primary btn-sm">
                    Save
                  </button>
                  <button type="button" className="btn btn-ghost btn-sm" onClick={() => setRenaming(null)}>
                    Cancel
                  </button>
                </form>
              ) : (
                <h3 lang={isTamil(g.name) ? "ta" : undefined}>{g.name}</h3>
              )}
              <div className="suggest-meta">
                {typeLabel(g.type)} · {g.count} {g.type === "magazine" ? "issues" : "books"} ·{" "}
                {g.confidence === "high" ? "from series details" : "guessed from titles"}
              </div>
              <div className="suggest-titles" title={g.titles.join("\n")}>
                {g.titles.slice(0, 5).join(" · ")}
                {g.count > 5 ? ` · and ${g.count - 5} more` : ""}
              </div>
            </div>
            <div className="suggest-actions">
              <button type="button" className="btn btn-primary btn-sm" onClick={() => run(() => groupsApi.accept([g.id]))}>
                Accept
              </button>
              <button
                type="button"
                className="btn btn-sm"
                onClick={() => {
                  setRenaming(g.id);
                  setName(g.name);
                  setType(g.type);
                }}
              >
                Rename
              </button>
              <button type="button" className="btn btn-sm" onClick={() => onOpenGroup(g.id, g.name)}>
                Edit books
              </button>
              <button type="button" className="btn btn-ghost btn-sm" onClick={() => run(() => groupsApi.remove(g.id))}>
                Reject
              </button>
            </div>
          </li>
        ))}
      </ul>
    </div>
  );
}
