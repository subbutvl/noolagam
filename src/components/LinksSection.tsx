import { useEffect, useState } from "react";
import { api, coverUrl, type ItemRow } from "../lib/api";
import { linksApi, linksChanged, type Link } from "../lib/links";
import { NO_FILTERS } from "../lib/api";
import { isTamil } from "./Cover";

type Props = { itemId: number; kind: string; title: string; dataDir: string | undefined; onListen: () => void; onSolo: () => void };

/** Ebook and audiobook links in the details panel. */
export function LinksSection({ itemId, kind, title, dataDir, onListen, onSolo }: Props) {
  const [links, setLinks] = useState<Link[]>([]);
  const [picking, setPicking] = useState(false);
  const [q, setQ] = useState("");
  const [results, setResults] = useState<ItemRow[]>([]);
  const [error, setError] = useState<string | null>(null);
  const isAudio = kind === "audiobook";

  const load = () =>
    linksApi
      .forItem(itemId)
      .then(setLinks)
      .catch((e) => setError(String(e)));
  useEffect(() => {
    setPicking(false);
    setError(null);
    load();
  }, [itemId]);

  // Search the other kind of book; start with this book's title.
  useEffect(() => {
    if (!picking) return;
    const t = setTimeout(() => {
      api
        .listItems({
          search: q.trim(),
          sort: "title",
          view: isAudio ? "ebook" : "audiobook",
          categoryId: null,
          filters: NO_FILTERS,
          offset: 0,
          limit: 30,
        })
        .then((p) => setResults(p.items))
        .catch(() => setResults([]));
    }, 150);
    return () => clearTimeout(t);
  }, [picking, q, isAudio]);

  const active = links.filter((l) => l.active);
  const run = (f: () => Promise<unknown>) =>
    f()
      .then(load)
      .then(linksChanged)
      .catch((e) => setError(String(e)));

  return (
    <section className="adapt" aria-label="Read and listen">
      <div className="adapt-head">
        <h3>{isAudio ? "Linked ebook" : "Linked audiobooks"}</h3>
        {!picking && (
          <button
            type="button"
            className="linkbtn"
            onClick={() => {
              setQ(title.replace(/\s*[([].*$/, ""));
              setPicking(true);
            }}
          >
            {isAudio ? "Link an ebook" : "Link an audiobook"}
          </button>
        )}
      </div>
      {active.length > 0 && (
        <>
          <ul className="link-list">
            {active.map((l) => {
              const other = isAudio ? l.ebook : l.audio;
              return (
                <li key={l.id} className="link-item">
                  <span className="member-thumb" style={other.cover ? { backgroundImage: `url("${coverUrl(dataDir, other.cover)}")` } : undefined} />
                  <span className="link-text">
                    <span lang={isTamil(other.title) ? "ta" : undefined}>{other.title}</span>
                    <span className="muted">
                      {other.people ? (isAudio ? other.people : `Read by ${other.people}`) : ""}
                      {!other.available ? " · file missing" : ""}
                    </span>
                  </span>
                  <button type="button" className="linkbtn" onClick={() => run(() => linksApi.unlink(l.id))}>
                    Unlink
                  </button>
                </li>
              );
            })}
          </ul>
          <div className="add-group-actions">
            <button type="button" className="btn btn-primary btn-sm" onClick={onListen}>
              Read and listen
            </button>
            <button type="button" className="btn btn-ghost btn-sm" onClick={onSolo}>
              {isAudio ? "Only listen" : "Only read"}
            </button>
          </div>
        </>
      )}
      {picking && (
        <div className="link-pick">
          <input className="input" autoFocus value={q} onChange={(e) => setQ(e.target.value)} placeholder={isAudio ? "Search ebooks" : "Search audiobooks"} aria-label="Search books to link" />
          <ul className="link-results">
            {results.length === 0 && <li className="muted-text" style={{ padding: 6 }}>Nothing found. Try a shorter search.</li>}
            {results.map((r) => (
              <li key={r.id}>
                <button
                  type="button"
                  onClick={() => {
                    setPicking(false);
                    run(() => linksApi.link(itemId, r.id));
                  }}
                >
                  <span lang={isTamil(r.title) ? "ta" : undefined}>{r.title}</span>
                  {r.authors ? <span className="muted-text"> · {r.authors}</span> : null}
                  <span className="muted-text"> · {r.format.toUpperCase()}</span>
                </button>
              </li>
            ))}
          </ul>
          <button type="button" className="btn btn-ghost btn-sm" onClick={() => setPicking(false)}>
            Cancel
          </button>
        </div>
      )}
      {links.some((l) => !l.active) && !picking && <p className="muted-text" style={{ margin: 0 }}>Unlinked books keep their paired bookmarks if you link them again.</p>}
      {error && <p className="error-text">{error}</p>}
    </section>
  );
}
