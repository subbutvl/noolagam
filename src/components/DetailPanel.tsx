import { useEffect, useState } from "react";
import { openUrl } from "@tauri-apps/plugin-opener";
import { api, coverUrl, formatBytes, formatDuration, seriesLabel, type ItemDetail } from "../lib/api";
import { BADGE_LABEL, Cover, isTamil } from "./Cover";
import { colorHex, notesApi, notesAsMarkdown, type Note } from "../lib/notes";
import { formatTime } from "../lib/player";

type Props = { itemId: number; dataDir: string | undefined; refreshKey: number; onClose: () => void; onOpen: (id: number, kind: string, at?: string) => void };

const BADGE_HELP: Record<string, string> = {
  drm: "This book is copy-protected (DRM). Noolagam lists it but can't open it.",
  legacy_tamil: "Uses an old Tamil font, so search inside the book is limited. Searching the library by title still works.",
  image_only: "Scanned pages with no text layer, so the book can't be searched inside.",
  error: "This file couldn't be read. See the error below.",
};

export function DetailPanel({ itemId, dataDir, refreshKey, onClose, onOpen }: Props) {
  const [item, setItem] = useState<ItemDetail | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [notes, setNotes] = useState<Note[]>([]);
  const [copied, setCopied] = useState(false);

  useEffect(() => {
    let alive = true;
    setError(null);
    api
      .getItem(itemId)
      .then((d) => alive && setItem(d))
      .catch((e) => alive && setError(String(e)));
    notesApi
      .list(itemId)
      .then((n) => alive && setNotes(n))
      .catch(() => {});
    setCopied(false);
    const reload = () => notesApi.list(itemId).then((n) => alive && setNotes(n)).catch(() => {});
    window.addEventListener("notes-changed", reload);
    return () => {
      window.removeEventListener("notes-changed", reload);
      alive = false;
    };
  }, [itemId, refreshKey]);

  if (error) return <aside className="detail"><p className="error-text">{error}</p></aside>;
  if (!item || item.id !== itemId) return <aside className="detail" aria-busy="true" />;

  const first = item.files[0];
  const size = item.files.reduce((n, f) => n + f.size, 0);
  const authors = item.authors.join(", ");
  const badges = item.badges.split(",").filter(Boolean);
  const series = seriesLabel(item.series, item.seriesIndex);
  const google = () =>
    openUrl(`https://www.google.com/search?q=${encodeURIComponent(`"${item.title}" ${authors} book`)}`);
  const reveal = () => first && api.revealFile(first.id).catch((e) => setError(String(e)));
  const length =
    item.pagesOrDuration == null
      ? null
      : item.kind === "audiobook"
        ? formatDuration(item.pagesOrDuration)
        : `${item.pagesOrDuration} pages`;

  return (
    <aside className="detail" aria-label="Book details">
      <div style={{ display: "flex", justifyContent: "flex-end", margin: "-12px -12px 0 0" }}>
        <button type="button" className="btn btn-ghost btn-sm" aria-label="Close details" onClick={onClose}>
          ✕
        </button>
      </div>
      <Cover
        src={coverUrl(dataDir, item.cover)}
        item={{
          id: item.id,
          title: item.title,
          authors,
          format: first?.format ?? "",
          status: (first?.status as "ok") ?? "missing",
          badges: "",
          fingerprint: null,
          kind: item.kind as "ebook",
          tracks: item.files.length,
        }}
      />
      <div>
        <h2 lang={isTamil(item.title) ? "ta" : undefined}>{item.title}</h2>
        {authors && <div className="authors">{authors}</div>}
        {item.narrators.length > 0 && <div className="authors">Narrated by {item.narrators.join(", ")}</div>}
      </div>
      {series && <div className="series">Series: {series}</div>}
      {(item.categories.length > 0 || item.tags.length > 0) && (
        <div className="chips">
          {item.categories.map((c) => (
            <span key={`c-${c}`} className="chip cat">{c}</span>
          ))}
          {item.tags.map((t) => (
            <span key={`t-${t}`} className="chip">#{t}</span>
          ))}
        </div>
      )}
      {badges.map((b) => (
        <p key={b} className="note">
          <span className={`badge ${BADGE_LABEL[b]?.[1] ?? ""}`}>{BADGE_LABEL[b]?.[0] ?? b}</span> {BADGE_HELP[b]}
        </p>
      ))}
      {item.description && <p className="desc">{item.description}</p>}
      <dl className="meta">
        <dt>Format</dt>
        <dd>
          {first?.format.toUpperCase()} · {formatBytes(size)}
          {item.files.length > 1 ? ` · ${item.files.length} files` : ""}
        </dd>
        {length && (
          <>
            <dt>{item.kind === "audiobook" ? "Length" : "Pages"}</dt>
            <dd>{length}</dd>
          </>
        )}
        {(item.publisher || item.published) && (
          <>
            <dt>Published</dt>
            <dd>{[item.publisher, item.published?.slice(0, 10)].filter(Boolean).join(", ")}</dd>
          </>
        )}
        {item.language && (
          <>
            <dt>Language</dt>
            <dd>{item.language.startsWith("ta") ? "Tamil" : item.language}</dd>
          </>
        )}
        <dt>Status</dt>
        <dd>
          {first?.status === "ok" ? "Available" : first?.status === "missing" ? "Missing" : first?.status === "drm" ? "DRM, can't open" : first?.status}
        </dd>
        <dt>Path</dt>
        <dd>{first?.path}</dd>
        {first?.error && (
          <>
            <dt>Error</dt>
            <dd>{first.error}</dd>
          </>
        )}
      </dl>
      <div className="actions">
        {item.kind === "audiobook" ? (
          <button type="button" className="btn btn-primary" onClick={() => onOpen(item.id, item.kind)} disabled={!first || first.status === "missing"}>
            {item.readStatus === "reading" ? "Continue listening" : "Listen"}
          </button>
        ) : (
          <button
            type="button"
            className="btn btn-primary"
            onClick={() => onOpen(item.id, item.kind)}
            disabled={!first || first.status === "missing" || first.status === "drm"}
          >
            {item.readStatus === "reading" ? "Continue reading" : "Read"}
          </button>
        )}
        <button type="button" className="btn" onClick={reveal} disabled={!first}>
          Show in Explorer
        </button>
        <button type="button" className="btn" onClick={google}>
          Search on Google
        </button>
      </div>
      {notes.length > 0 && (
        <section className="detail-notes" aria-label="Notes and bookmarks">
          <div className="detail-notes-head">
            <h3>Notes and bookmarks · {notes.length}</h3>
            <button
              type="button"
              className="linkbtn"
              onClick={() =>
                navigator.clipboard
                  .writeText(notesAsMarkdown(item.title, notes))
                  .then(() => setCopied(true))
                  .catch((e) => setError(String(e)))
              }
            >
              {copied ? "Copied" : "Copy all"}
            </button>
          </div>
          <ol className="note-list">
            {notes.map((n) => (
              <li key={n.id} className="note-item" style={{ borderLeftColor: n.kind === "highlight" ? colorHex(n.color) : "var(--line)" }}>
                <button type="button" className="note-go" onClick={() => onOpen(item.id, item.kind, n.locator)} title="Open here">
                  {n.kind === "bookmark" ? <strong>Bookmark</strong> : <span className="note-quote">{n.quote}</span>}
                  {n.note && <span className="note-text">{n.note}</span>}
                  <span className="note-where">
                    {[n.label, item.kind === "audiobook" ? formatTime(Number(n.locator)) : n.percent != null ? `${Math.round(n.percent * 100)}%` : null]
                      .filter(Boolean)
                      .join(" · ")}
                  </span>
                </button>
              </li>
            ))}
          </ol>
        </section>
      )}
      <p className="note">Double-click a book in the library to open it. Audiobooks keep playing while you browse.</p>
    </aside>
  );
}
