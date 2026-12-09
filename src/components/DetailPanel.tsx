import { useEffect, useState } from "react";
import { openUrl } from "@tauri-apps/plugin-opener";
import { api, formatBytes, type ItemDetail } from "../lib/api";
import { Cover } from "./Cover";

type Props = { itemId: number; onClose: () => void };

export function DetailPanel({ itemId, onClose }: Props) {
  const [item, setItem] = useState<ItemDetail | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    let alive = true;
    setError(null);
    api
      .getItem(itemId)
      .then((d) => alive && setItem(d))
      .catch((e) => alive && setError(String(e)));
    return () => {
      alive = false;
    };
  }, [itemId]);

  if (error) return <aside className="detail"><p className="error-text">{error}</p></aside>;
  if (!item) return <aside className="detail" aria-busy="true" />;

  const first = item.files[0];
  const size = item.files.reduce((n, f) => n + f.size, 0);
  const authors = item.authors.join(", ");
  const google = () =>
    openUrl(`https://www.google.com/search?q=${encodeURIComponent(`"${item.title}" ${authors} book`)}`);
  const reveal = () => first && api.revealFile(first.id).catch((e) => setError(String(e)));

  return (
    <aside className="detail" aria-label="Book details">
      <div style={{ display: "flex", justifyContent: "flex-end", margin: "-12px -12px 0 0" }}>
        <button type="button" className="btn btn-ghost btn-sm" aria-label="Close details" onClick={onClose}>
          ✕
        </button>
      </div>
      <Cover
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
        <h2 lang={/[஀-௿]/.test(item.title) ? "ta" : undefined}>{item.title}</h2>
        {authors && <div className="authors">{authors}</div>}
      </div>
      <dl className="meta">
        <dt>Format</dt>
        <dd>
          {first?.format.toUpperCase()} · {formatBytes(size)}
          {item.files.length > 1 ? ` · ${item.files.length} files` : ""}
        </dd>
        <dt>Status</dt>
        <dd>{first?.status === "ok" ? "Available" : first?.status === "missing" ? "Missing" : first?.status}</dd>
        {item.language && (
          <>
            <dt>Language</dt>
            <dd>{item.language === "ta" ? "Tamil" : item.language}</dd>
          </>
        )}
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
        <button type="button" className="btn" onClick={reveal} disabled={!first}>
          Show in Explorer
        </button>
        <button type="button" className="btn" onClick={google}>
          Search on Google
        </button>
      </div>
      <p className="note">Readers, editing, groups and audio linking arrive in the next phases.</p>
    </aside>
  );
}
