import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { open, save } from "@tauri-apps/plugin-dialog";
import { revealItemInDir } from "@tauri-apps/plugin-opener";
import { nf } from "../lib/api";

type Manifest = { appVersion: string; schemaVersion: number; kind: "full" | "data"; createdAt: number; reason: string; books: number; covers: number };
type BackupInfo = { path: string; size: number; manifest: Manifest };

const when = (secs: number) => new Date(secs * 1000).toLocaleString("en-IN", { dateStyle: "medium", timeStyle: "short" });
const mb = (n: number) => (n < 1024 * 1024 ? `${Math.max(1, Math.round(n / 1024))} KB` : `${(n / 1024 / 1024).toFixed(1)} MB`);
const REASON: Record<string, string> = { scan: "Before a scan", restore: "Before a restore", purge: "Before removing missing books", manual: "Made by you" };
const stamp = () => {
  const d = new Date();
  const p = (n: number) => String(n).padStart(2, "0");
  return `${d.getFullYear()}-${p(d.getMonth() + 1)}-${p(d.getDate())}-${p(d.getHours())}${p(d.getMinutes())}`;
};

export function BackupSection({ scanning }: { scanning: boolean }) {
  const [autos, setAutos] = useState<BackupInfo[]>([]);
  const [busy, setBusy] = useState<string | null>(null);
  const [done, setDone] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [confirm, setConfirm] = useState<BackupInfo | null>(null);
  const [lastSaved, setLastSaved] = useState<string | null>(null);

  const load = () => invoke<BackupInfo[]>("list_auto_backups").then(setAutos).catch(() => setAutos([]));
  useEffect(() => {
    load();
  }, []);

  const backUp = async (full: boolean) => {
    setError(null);
    setDone(null);
    const path = await save({
      title: full ? "Save a full backup" : "Save a data only backup",
      defaultPath: `noolagam-backup-${stamp()}-${full ? "full" : "data"}.zip`,
      filters: [{ name: "Noolagam backup", extensions: ["zip"] }],
    });
    if (!path) return;
    setBusy(full ? "Making a full backup…" : "Making a backup…");
    try {
      const b = await invoke<BackupInfo>("export_backup", { path, full });
      setDone(`Saved ${nf.format(b.manifest.books)} books${full ? ` and ${nf.format(b.manifest.covers)} covers` : ""} (${mb(b.size)}).`);
      setConfirm(null);
      setLastSaved(b.path);
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(null);
    }
  };

  const pickRestore = async () => {
    setError(null);
    const path = await open({ title: "Choose a Noolagam backup", multiple: false, filters: [{ name: "Noolagam backup", extensions: ["zip"] }] });
    if (typeof path !== "string") return;
    try {
      setConfirm(await invoke<BackupInfo>("backup_info", { path }));
    } catch (e) {
      setError(String(e));
    }
  };

  const restore = async (b: BackupInfo) => {
    setBusy("Restoring…");
    setError(null);
    try {
      await invoke("restore_backup", { path: b.path });
      window.location.reload(); // every view reloads from the restored data
    } catch (e) {
      setError(String(e));
      setBusy(null);
      setConfirm(null);
      load();
    }
  };

  return (
    <section className="card" aria-labelledby="s-backup">
      <h2 id="s-backup">Backup</h2>
      <p className="muted-text">
        A backup holds your library data: books, groups, categories, ratings, notes, links and bookmarks. Book files are never included. A full backup also has the covers.
      </p>
      <div className="add-group-actions">
        <button type="button" className="btn btn-primary" disabled={!!busy} onClick={() => backUp(false)}>
          Back up data
        </button>
        <button type="button" className="btn btn-ghost" disabled={!!busy} onClick={() => backUp(true)}>
          Full backup with covers
        </button>
        <button type="button" className="btn btn-ghost" disabled={!!busy || scanning} onClick={pickRestore} title={scanning ? "Wait for the scan to finish" : undefined}>
          Restore from a backup…
        </button>
      </div>
      {busy && <p role="status">{busy}</p>}
      {done && (
        <p role="status">
          {done}{" "}
          {lastSaved && (
            <button type="button" className="linkbtn" onClick={() => revealItemInDir(lastSaved)}>
              Show in Explorer
            </button>
          )}
        </p>
      )}
      {error && <p className="error-text">{error}</p>}

      <h3 className="sub-h">Automatic backups</h3>
      <p className="muted-text">Made before scans (at most every 6 hours) and before each restore. The last 5 are kept.</p>
      {autos.length === 0 ? (
        <p className="muted-text">None yet.</p>
      ) : (
        <ul className="backup-list">
          {autos.map((b) => (
            <li key={b.path} className="row">
              <div className="grow">
                {when(b.manifest.createdAt)}
                <span className="muted-text">
                  {" "}
                  · {REASON[b.manifest.reason] ?? b.manifest.reason} · {nf.format(b.manifest.books)} books · {mb(b.size)}
                </span>
              </div>
              <button type="button" className="linkbtn" onClick={() => revealItemInDir(b.path)}>
                Show
              </button>
              <button type="button" className="linkbtn" disabled={!!busy || scanning} onClick={() => setConfirm(b)}>
                Restore
              </button>
            </li>
          ))}
        </ul>
      )}

      {confirm && (
        <div className="modal-backdrop" role="presentation" onClick={() => !busy && setConfirm(null)}>
          <div className="modal" role="dialog" aria-modal="true" aria-labelledby="restore-title" onClick={(e) => e.stopPropagation()}>
            <h2 id="restore-title">Replace your library data?</h2>
            <p>
              This backup is from <strong>{when(confirm.manifest.createdAt)}</strong> with {nf.format(confirm.manifest.books)} books
              {confirm.manifest.kind === "full" ? ` and ${nf.format(confirm.manifest.covers)} covers` : ", without covers"}.
            </p>
            <p>
              Everything in Noolagam now (ratings, notes, groups, links, bookmarks) is replaced by what's in the backup. A copy of the current data is saved first as an
              automatic backup, so you can undo this. Your book files aren't touched.
            </p>
            {confirm.manifest.kind === "data" && <p className="muted-text">Covers missing on this computer are made again on the next scan.</p>}
            <div className="modal-actions">
              <button type="button" className="btn btn-ghost" disabled={!!busy} onClick={() => setConfirm(null)}>
                Cancel
              </button>
              <button type="button" className="btn btn-danger" disabled={!!busy} onClick={() => restore(confirm)}>
                {busy ?? "Replace and restore"}
              </button>
            </div>
          </div>
        </div>
      )}
    </section>
  );
}

