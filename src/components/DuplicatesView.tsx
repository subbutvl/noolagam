import { useCallback, useEffect, useState } from "react";
import { api, coverUrl, formatBytes, formatDuration } from "../lib/api";
import { dupesApi, type DupFile, type DupKind, type DupSet } from "../lib/dupes";
import { isTamil } from "./Cover";

type Props = { dataDir: string | undefined; onChanged: () => void };

const dateFmt = new Intl.DateTimeFormat("en-IN", { day: "numeric", month: "short", year: "numeric" });

/** Exact and likely duplicates, side by side. Deleting goes to the Recycle Bin. */
export function DuplicatesView({ dataDir, onChanged }: Props) {
  const [tab, setTab] = useState<DupKind>("exact");
  const [sets, setSets] = useState<DupSet[] | null>(null);
  const [counts, setCounts] = useState<Record<DupKind, number>>({ exact: 0, likely: 0 });
  const [error, setError] = useState<string | null>(null);
  const [checking, setChecking] = useState(false);
  const [confirm, setConfirm] = useState<DupFile | null>(null);

  const load = useCallback(async () => {
    try {
      const [exact, likely] = await Promise.all([dupesApi.list("exact"), dupesApi.list("likely")]);
      setCounts({ exact: exact.length, likely: likely.length });
      setSets(tab === "exact" ? exact : likely);
    } catch (e) {
      setError(String(e));
    }
  }, [tab]);
  useEffect(() => {
    load();
  }, [load]);

  const run = async (f: () => Promise<unknown>) => {
    try {
      setError(null);
      await f();
      await load();
      onChanged();
    } catch (e) {
      setError(String(e));
    }
  };

  return (
    <div className="dupes">
      <div className="dupes-head">
        <div className="seg" role="tablist" aria-label="Duplicate kind">
          {(["exact", "likely"] as DupKind[]).map((k) => (
            <button key={k} type="button" role="tab" aria-selected={tab === k} aria-pressed={tab === k} onClick={() => setTab(k)}>
              {k === "exact" ? "Exact copies" : "Likely duplicates"} · {counts[k]}
            </button>
          ))}
        </div>
        <button
          type="button"
          className="btn btn-sm"
          disabled={checking}
          onClick={() => {
            setChecking(true);
            run(() => dupesApi.find()).finally(() => setChecking(false));
          }}
        >
          {checking ? "Checking…" : "Check again"}
        </button>
      </div>
      <p className="hint-text">
        {tab === "exact"
          ? "These files are byte-for-byte the same. Keep one and delete the rest."
          : "Same title and author in different files, such as an EPUB and a PDF, or two editions. Check before you delete."}{" "}
        Delete always moves the file to the Recycle Bin.
      </p>
      {error && (
        <div className="banner warn" role="alert">
          <span>{error}</span>
        </div>
      )}
      {sets && sets.length === 0 && <div className="empty-small">{tab === "exact" ? "No exact copies found." : "No likely duplicates found."}</div>}
      <ul className="dup-list">
        {sets?.map((s) => (
          <li key={s.id} className="dup-set">
            <div className="dup-files">
              {s.files.map((f) => (
                <div key={f.fileId} className={`dup-file${f.decision === "keep" ? " kept" : ""}`}>
                  <div className="dup-cover" style={f.cover ? { backgroundImage: `url("${coverUrl(dataDir, f.cover)}")` } : undefined}>
                    {!f.cover && <span>{f.format.toUpperCase()}</span>}
                  </div>
                  <div className="dup-info">
                    <div className="dup-title" lang={isTamil(f.title) ? "ta" : undefined}>
                      {f.title}
                    </div>
                    {f.authors && <div className="dup-dim">{f.authors}</div>}
                    <div className="dup-dim">
                      <span className="badge flat">{f.format.toUpperCase()}</span> {formatBytes(f.size)}
                      {f.pages ? ` · ${f.format === "mp3" || f.format === "m4b" || f.format === "m4a" ? formatDuration(f.pages) : `${f.pages} pages`}` : ""}
                      {` · added ${dateFmt.format(new Date(f.addedAt * 1000))}`}
                    </div>
                    <div className="dup-path" title={f.path}>
                      {f.path}
                    </div>
                    {f.decision === "keep" && <div className="dup-kept">Keeping this one</div>}
                    {f.decision === "other_format" && <div className="dup-kept">Kept as another format</div>}
                  </div>
                  <div className="dup-actions">
                    {f.decision === "keep" ? (
                      <button type="button" className="btn btn-sm" onClick={() => run(() => dupesApi.decide(s.id, f.fileId, null))}>
                        Undo keep
                      </button>
                    ) : (
                      <button type="button" className="btn btn-primary btn-sm" onClick={() => run(() => dupesApi.decide(s.id, f.fileId, "keep"))}>
                        Keep
                      </button>
                    )}
                    <button type="button" className="btn btn-sm" disabled={!f.online || f.decision === "keep"} onClick={() => setConfirm(f)} title={f.online ? undefined : "The drive is not plugged in"}>
                      Delete…
                    </button>
                    <button type="button" className="btn btn-ghost btn-sm" disabled={!f.online} onClick={() => api.revealFile(f.fileId).catch((e) => setError(String(e)))}>
                      Show in Explorer
                    </button>
                    <button type="button" className="btn btn-ghost btn-sm" onClick={() => run(() => dupesApi.decide(s.id, f.fileId, "not_duplicate"))}>
                      Not a duplicate
                    </button>
                  </div>
                </div>
              ))}
            </div>
            <div className="dup-set-actions">
              {s.kind === "likely" && (
                <button type="button" className="btn btn-sm" onClick={() => run(() => dupesApi.resolveSet(s.id, "formats"))}>
                  Keep all as formats of one book
                </button>
              )}
              <button type="button" className="btn btn-ghost btn-sm" onClick={() => run(() => dupesApi.resolveSet(s.id, "ignore"))}>
                These aren't duplicates
              </button>
            </div>
          </li>
        ))}
      </ul>

      {confirm && (
        <div className="modal-backdrop" role="presentation" onClick={() => setConfirm(null)}>
          <div className="modal" role="alertdialog" aria-modal="true" aria-labelledby="del-title" onClick={(e) => e.stopPropagation()}>
            <h2 id="del-title">Move this file to the Recycle Bin?</h2>
            <p className="dup-path">{confirm.path}</p>
            <p>
              {formatBytes(confirm.size)} · {confirm.format.toUpperCase()}. You can restore it from the Recycle Bin. Noolagam forgets this copy, along with any
              notes or reading position saved for it.
            </p>
            <div className="modal-actions">
              <button type="button" className="btn btn-ghost" onClick={() => setConfirm(null)} autoFocus>
                Cancel
              </button>
              <button
                type="button"
                className="btn btn-danger"
                onClick={() => {
                  const f = confirm;
                  setConfirm(null);
                  run(() => dupesApi.recycle(f.fileId));
                }}
              >
                Move to Recycle Bin
              </button>
            </div>
          </div>
        </div>
      )}
    </div>
  );
}
