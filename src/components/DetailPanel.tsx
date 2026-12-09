import { useEffect, useState } from "react";
import { openUrl } from "@tauri-apps/plugin-opener";
import { api, coverUrl, formatBytes, formatDuration, seriesLabel, type ItemDetail } from "../lib/api";
import { BADGE_LABEL, Cover, isTamil } from "./Cover";
import { Adaptations } from "./Adaptations";
import { LinksSection } from "./LinksSection";
import { EditDetails } from "./EditDetails";
import { LocateFile } from "./MissingTools";
import { invoke } from "@tauri-apps/api/core";
import { colorHex, notesApi, notesAsMarkdown, type Note } from "../lib/notes";
import { formatTime } from "../lib/player";
import { groupsApi, groupsChanged, typeLabel, type GroupSummary, type GroupType, type ItemGroup } from "../lib/groups";

type Props = { itemId: number; dataDir: string | undefined; refreshKey: number; onClose: () => void; onOpen: (id: number, kind: string, at?: string, solo?: boolean) => void;
  onOpenGroup?: (id: number, name: string) => void;
};

const BADGE_HELP: Record<string, string> = {
  drm: "This book is copy-protected (DRM). Noolagam lists it but can't open it.",
  legacy_tamil: "Uses an old Tamil font, so search inside the book is limited. Searching the library by title still works.",
  image_only: "Scanned pages with no text layer, so the book can't be searched inside.",
  error: "This file couldn't be read. See the error below.",
};

export function DetailPanel({ itemId, dataDir, refreshKey, onClose, onOpen, onOpenGroup }: Props) {
  const [groups, setGroups] = useState<ItemGroup[]>([]);
  const [adding, setAdding] = useState(false);
  const [item, setItem] = useState<ItemDetail | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [notes, setNotes] = useState<Note[]>([]);
  const [copied, setCopied] = useState(false);
  const [editing, setEditing] = useState(false);
  const [reloadKey, setReloadKey] = useState(0);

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
    setAdding(false);
    setEditing(false);
    const loadGroups = () => groupsApi.forItem(itemId).then((g) => alive && setGroups(g)).catch(() => {});
    loadGroups();
    window.addEventListener("groups-changed", loadGroups);
    const reload = () => notesApi.list(itemId).then((n) => alive && setNotes(n)).catch(() => {});
    window.addEventListener("notes-changed", reload);
    return () => {
      window.removeEventListener("notes-changed", reload);
      window.removeEventListener("groups-changed", loadGroups);
      alive = false;
    };
  }, [itemId, refreshKey, reloadKey]);

  if (error) return <aside className="detail"><p className="error-text">{error}</p></aside>;
  if (!item || item.id !== itemId) return <aside className="detail" aria-busy="true" />;

  const first = item.files[0];
  const missingFile = item.files.find((f) => f.status === "missing");
  const size = item.files.reduce((n, f) => n + f.size, 0);
  const authors = item.authors.join(", ");
  const badges = item.badges.split(",").filter(Boolean);
  const series = seriesLabel(item.series, item.seriesIndex);
  const google = () =>
    openUrl(`https://www.google.com/search?q=${encodeURIComponent(`"${item.title}" ${authors} book`)}`);
  const reveal = () => first && api.revealFile(first.id).catch((e) => setError(String(e)));
  const setStatus = (p: { rating?: number; readStatus?: string }) => {
    setItem({ ...item, ...(p.rating !== undefined ? { rating: p.rating || null } : {}), ...(p.readStatus ? { readStatus: p.readStatus as typeof item.readStatus } : {}) });
    invoke("set_item_status", { itemId: item.id, rating: p.rating ?? null, readStatus: p.readStatus ?? null })
      .then(() => window.dispatchEvent(new Event("groups-changed")))
      .catch((e) => setError(String(e)));
  };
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
      <div className="status-row">
        <span className="stars" role="radiogroup" aria-label="Rating">
          {[1, 2, 3, 4, 5].map((n) => (
            <button
              key={n}
              type="button"
              role="radio"
              aria-checked={item.rating === n}
              aria-label={`${n} star${n > 1 ? "s" : ""}`}
              className={`star${(item.rating ?? 0) >= n ? " on" : ""}`}
              onClick={() => setStatus({ rating: item.rating === n ? 0 : n })}
            >
              ★
            </button>
          ))}
        </span>
        <select className="select" style={{ height: 32 }} value={item.readStatus} onChange={(e) => setStatus({ readStatus: e.target.value })} aria-label="Read status">
          <option value="unread">{item.kind === "audiobook" ? "Not started" : "Unread"}</option>
          <option value="reading">{item.kind === "audiobook" ? "Listening" : "Reading"}</option>
          <option value="finished">Finished</option>
        </select>
      </div>
      {groups.length > 0 && (
        <div className="chips" aria-label="Groups">
          {groups.map((g) => (
            <button key={g.id} type="button" className="chip chip-btn" onClick={() => onOpenGroup?.(g.id, g.name)} title={`Open ${typeLabel(g.type).toLowerCase()}`}>
              ▤ {g.name}
              {g.status === "suggested" ? " (suggested)" : ""}
            </button>
          ))}
        </div>
      )}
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
        <button type="button" className="btn" onClick={() => setAdding((a) => !a)} aria-expanded={adding}>
          Add to group
        </button>
        <button type="button" className="btn" onClick={reveal} disabled={!first}>
          Show in Explorer
        </button>
        <button type="button" className="btn" onClick={google}>
          Search on Google
        </button>
        <button type="button" className="btn" onClick={() => setEditing(true)}>
          Edit details
        </button>
        {missingFile && <LocateFile fileId={missingFile.id} format={missingFile.format} onDone={() => setReloadKey((k) => k + 1)} />}
      </div>
      {editing && (
        <EditDetails
          item={item}
          onClose={() => setEditing(false)}
          onSaved={() => {
            setEditing(false);
            setReloadKey((k) => k + 1);
          }}
        />
      )}
      {item.kind !== "comic" && (
        <LinksSection itemId={item.id} kind={item.kind} title={item.title} dataDir={dataDir} onListen={() => onOpen(item.id, item.kind)} onSolo={() => onOpen(item.id, item.kind, undefined, true)} />
      )}
      <Adaptations itemId={item.id} bookTitle={item.title} onChanged={() => window.dispatchEvent(new Event("groups-changed"))} />
      {adding && <AddToGroup itemIds={[item.id]} suggestedName={item.series ?? ""} onDone={() => setAdding(false)} onError={(e) => setError(e)} />}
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

export function AddToGroup({ itemIds, suggestedName, onDone, onError }: { itemIds: number[]; suggestedName: string; onDone: () => void; onError: (e: string) => void }) {
  const [list, setList] = useState<GroupSummary[]>([]);
  const [choice, setChoice] = useState("");
  const [name, setName] = useState(suggestedName);
  const [type, setType] = useState<GroupType>("series");
  useEffect(() => {
    groupsApi
      .list("accepted")
      .then(setList)
      .catch(() => {});
  }, []);
  const done = () => {
    groupsChanged();
    onDone();
  };
  return (
    <form
      className="add-group"
      onSubmit={(e) => {
        e.preventDefault();
        const p = choice === "new" || !choice ? groupsApi.create(type, name, itemIds) : groupsApi.add(Number(choice), itemIds);
        p.then(done).catch((err) => onError(String(err)));
      }}
    >
      <select className="select" value={choice} onChange={(e) => setChoice(e.target.value)} aria-label="Group">
        <option value="">New group…</option>
        {list.map((g) => (
          <option key={g.id} value={g.id}>
            {g.name} ({typeLabel(g.type)}, {g.count})
          </option>
        ))}
      </select>
      {!choice && (
        <>
          <input className="input" value={name} onChange={(e) => setName(e.target.value)} placeholder="Group name" aria-label="New group name" required />
          <select className="select" value={type} onChange={(e) => setType(e.target.value as GroupType)} aria-label="Group type">
            <option value="series">Series</option>
            <option value="magazine">Magazine</option>
          </select>
        </>
      )}
      <div className="add-group-actions">
        <button type="submit" className="btn btn-primary btn-sm">
          {choice ? "Add" : "Create group"}
        </button>
        <button type="button" className="btn btn-ghost btn-sm" onClick={onDone}>
          Cancel
        </button>
      </div>
    </form>
  );
}
