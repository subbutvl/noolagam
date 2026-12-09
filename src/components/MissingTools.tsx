import { useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { ask, open } from "@tauri-apps/plugin-dialog";
import { nf } from "../lib/api";

type PurgeInfo = { books: number; notes: number; bookmarks: number; links: number; rated: number };

/** Missing view: remove books whose files are all gone. */
export function PurgeMissing({ onDone }: { onDone: () => void }) {
  const [info, setInfo] = useState<PurgeInfo | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const start = () => {
    setError(null);
    invoke<PurgeInfo>("missing_info")
      .then(setInfo)
      .catch((e) => setError(String(e)));
  };
  const go = async () => {
    setBusy(true);
    try {
      await invoke<number>("purge_missing");
      setInfo(null);
      window.dispatchEvent(new Event("groups-changed"));
      onDone();
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  };
  const lost = info
    ? [
        info.notes && `${nf.format(info.notes)} notes and highlights`,
        info.bookmarks && `${nf.format(info.bookmarks)} paired bookmarks`,
        info.links && `${nf.format(info.links)} audiobook links`,
        info.rated && `${nf.format(info.rated)} ratings`,
      ].filter(Boolean)
    : [];

  return (
    <>
      <button type="button" className="btn btn-ghost btn-sm" onClick={start}>
        Remove missing books…
      </button>
      {error && <span className="error-text">{error}</span>}
      {info && (
        <div className="modal-backdrop" role="presentation" onClick={() => !busy && setInfo(null)}>
          <div className="modal" role="dialog" aria-modal="true" aria-labelledby="purge-title" onClick={(e) => e.stopPropagation()}>
            <h2 id="purge-title">{info.books ? `Remove ${nf.format(info.books)} missing ${info.books === 1 ? "book" : "books"}?` : "Nothing to remove"}</h2>
            {info.books ? (
              <>
                <p>
                  These books' files can't be found in your library folders. Removing them takes them out of Noolagam; no files are deleted. Books on a drive that's
                  unplugged aren't counted as missing, and audiobooks with only some tracks missing are kept.
                </p>
                {lost.length > 0 && <p>This also removes their {lost.join(", ")}.</p>}
                <p className="muted-text">An automatic backup is made first, so you can undo this from Settings → Backup.</p>
              </>
            ) : (
              <p>Every missing book still has at least one file, or there are none.</p>
            )}
            <div className="modal-actions">
              <button type="button" className="btn btn-ghost" onClick={() => setInfo(null)} disabled={busy}>
                {info.books ? "Cancel" : "Close"}
              </button>
              {info.books > 0 && (
                <button type="button" className="btn btn-danger" onClick={go} disabled={busy}>
                  {busy ? "Removing…" : "Remove from library"}
                </button>
              )}
            </div>
          </div>
        </div>
      )}
    </>
  );
}

/** Details panel: point a missing file at where it is now. */
export function LocateFile({ fileId, format, onDone }: { fileId: number; format: string; onDone: () => void }) {
  const [error, setError] = useState<string | null>(null);
  const pick = async () => {
    setError(null);
    const path = await open({ title: "Where is this book now?", multiple: false, filters: [{ name: format.toUpperCase(), extensions: [format] }] });
    if (typeof path !== "string") return;
    try {
      let r = await invoke<{ matched: boolean; done: boolean }>("locate_file", { fileId, path, force: false });
      if (!r.done) {
        const yes = await ask("This file doesn't look like the one that went missing (its contents differ). Use it for this book anyway?", {
          title: "Different file",
          kind: "warning",
          okLabel: "Use this file",
          cancelLabel: "Cancel",
        });
        if (!yes) return;
        r = await invoke("locate_file", { fileId, path, force: true });
      }
      window.dispatchEvent(new Event("groups-changed"));
      onDone();
    } catch (e) {
      setError(String(e));
    }
  };
  return (
    <>
      <button type="button" className="btn" onClick={pick}>
        Locate file…
      </button>
      {error && <p className="error-text" style={{ gridColumn: "1 / -1" }}>{error}</p>}
    </>
  );
}
