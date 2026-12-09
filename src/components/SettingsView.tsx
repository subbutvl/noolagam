import { useEffect, useState } from "react";
import { ask, open } from "@tauri-apps/plugin-dialog";
import { invoke } from "@tauri-apps/api/core";
import { api, nf, type FolderRule, type Summary } from "../lib/api";
import type { Appearance } from "../lib/appearance";
import { BackupSection } from "./BackupSection";
import { CategoriesCard } from "./CategoriesCard";

type Props = {
  summary: Summary | null;
  appearance: Appearance;
  onAppearance: (p: Partial<Appearance>) => void;
  onChanged: () => void;
  scanning: boolean;
  onScan: (rootIds: number[]) => void;
};

function Seg<T extends string>({ value, options, onChange, label }: { value: T; options: [T, string][]; onChange: (v: T) => void; label: string }) {
  return (
    <div className="seg" role="group" aria-label={label}>
      {options.map(([v, text]) => (
        <button key={v} type="button" aria-pressed={value === v} onClick={() => onChange(v)}>
          {text}
        </button>
      ))}
    </div>
  );
}

export function SettingsView({ summary, appearance, onAppearance, onChanged, scanning, onScan }: Props) {
  const [error, setError] = useState<string | null>(null);
  const [historyNote, setHistoryNote] = useState<string | null>(null);
  const [excludes, setExcludes] = useState<[number, number | null, string][]>([]);
  const [pattern, setPattern] = useState("");

  const [rules, setRules] = useState<FolderRule[]>([]);
  const [ruleFolder, setRuleFolder] = useState("");
  const [ruleCategory, setRuleCategory] = useState("");
  const [ruleNote, setRuleNote] = useState<string | null>(null);
  const [scanOnPlugin, setScanOnPlugin] = useState(true);
  const [closeAction, setCloseAction] = useState("auto");

  const loadExcludes = () => api.listExcludes().then(setExcludes).catch(() => {});
  const loadRules = () => api.listFolderRules().then(setRules).catch(() => {});
  useEffect(() => {
    loadExcludes();
    loadRules();
    api
      .getSettings()
      .then((s) => {
        setScanOnPlugin(s.scan_on_plugin !== "0");
        setCloseAction(s.close_action ?? "auto");
      })
      .catch(() => {});
  }, []);

  const addRule = async () => {
    setError(null);
    setRuleNote(null);
    try {
      const n = await api.addFolderRule(ruleFolder, ruleCategory);
      setRuleNote(`Added. ${nf.format(n)} ${n === 1 ? "book" : "books"} already in the library got the category.`);
      setRuleFolder("");
      setRuleCategory("");
      loadRules();
      onChanged();
    } catch (e) {
      setError(String(e));
    }
  };

  const toggleScanOnPlugin = (on: boolean) => {
    setScanOnPlugin(on);
    api.setSetting("scan_on_plugin", on ? "1" : "0").catch((e) => setError(String(e)));
  };

  const addFolder = async () => {
    setError(null);
    const picked = await open({ directory: true, multiple: false, title: "Add a library folder" });
    if (typeof picked !== "string") return;
    try {
      const root = await api.addRoot(picked);
      onChanged();
      onScan([root.id]);
    } catch (e) {
      setError(String(e));
    }
  };

  const remove = async (id: number) => {
    setError(null);
    try {
      await api.removeRoot(id);
      onChanged();
    } catch (e) {
      setError(String(e));
    }
  };

  const addExclude = async () => {
    if (!pattern.trim()) return;
    try {
      await api.addExclude(pattern);
      setPattern("");
      loadExcludes();
    } catch (e) {
      setError(String(e));
    }
  };

  return (
    <div className="page">
      <h1>Settings</h1>

      <section className="card" aria-labelledby="s-folders">
        <h2 id="s-folders">Library folders</h2>
        <p>Folders are scanned with all their subfolders. Book files are never moved or changed.</p>
        {summary?.roots.map((r) => (
          <div className="row" key={r.id}>
            <span className={`dot${r.online ? " on" : ""}`} aria-hidden="true" />
            <div className="grow">
              <div>
                {r.label ?? r.path}
                {r.volumeLabel ? ` · ${r.volumeLabel}` : ""}
              </div>
              <div className="path" title={r.path}>
                {r.path} · {nf.format(r.fileCount)} files
                {r.lastScanAt ? ` · scanned ${new Date(r.lastScanAt * 1000).toLocaleString()}` : " · not scanned yet"}
              </div>
            </div>
            <span className={`pill${r.online ? " on" : ""}`}>{r.online ? "Online" : "Offline"}</span>
            <button type="button" className="btn btn-sm" disabled={scanning || !r.online} onClick={() => onScan([r.id])}>
              Rescan
            </button>
            <button type="button" className="btn btn-sm" disabled={scanning} onClick={() => remove(r.id)}>
              Remove
            </button>
          </div>
        ))}
        <div className="inline-form">
          <button type="button" className="btn btn-primary" onClick={addFolder} disabled={scanning}>
            Add folder…
          </button>
        </div>
        {error && <p className="error-text">{error}</p>}
      </section>

      <CategoriesCard categories={summary?.categories ?? []} />

      <section className="card" aria-labelledby="s-rules">
        <h2 id="s-rules">Folder categories</h2>
        <p>
          Books inside a folder with this name, anywhere in your library, get the category. For example a folder named
          Novels puts everything under it in Novels. Removing a rule doesn't take the category off books.
        </p>
        {rules.map((r) => (
          <div className="row" key={r.id}>
            <code>{r.folderName}</code>
            <span className="grow">→ {r.category}</span>
            <button type="button" className="btn btn-sm" onClick={() => api.removeFolderRule(r.id).then(loadRules)}>
              Remove
            </button>
          </div>
        ))}
        <form
          className="inline-form"
          onSubmit={(e) => {
            e.preventDefault();
            addRule();
          }}
        >
          <input className="input" placeholder="Folder name, e.g. Novels" value={ruleFolder} onChange={(e) => setRuleFolder(e.target.value)} aria-label="Folder name" />
          <input
            className="input"
            placeholder="Category"
            list="category-names"
            value={ruleCategory}
            onChange={(e) => setRuleCategory(e.target.value)}
            aria-label="Category"
          />
          <datalist id="category-names">
            {summary?.categories
              .filter((c) => c.kind === "category")
              .map((c) => <option key={c.id} value={c.name} />)}
          </datalist>
          <button type="submit" className="btn" disabled={!ruleFolder.trim() || !ruleCategory.trim()}>
            Add rule
          </button>
        </form>
        {ruleNote && <p className="note">{ruleNote}</p>}
      </section>

      <section className="card" aria-labelledby="s-drives">
        <h2 id="s-drives">External drives</h2>
        <label className="row check">
          <input type="checkbox" checked={scanOnPlugin} onChange={(e) => toggleScanOnPlugin(e.target.checked)} />
          <span className="grow">
            Check a library drive for changes when it's plugged in
            <span className="path">Only new, changed and moved files are read, so this is quick.</span>
          </span>
        </label>
      </section>

      <section className="card" aria-labelledby="s-close">
        <h2 id="s-close">Close button</h2>
        <p>Noolagam can stay in the system tray so an audiobook keeps playing. Click the tray icon to bring it back.</p>
        <select
          className="select"
          value={closeAction}
          aria-label="What the close button does"
          onChange={(e) => {
            setCloseAction(e.target.value);
            api.setSetting("close_action", e.target.value).catch((err) => setError(String(err)));
          }}
        >
          <option value="auto">Keep running in the tray while audio plays, otherwise quit</option>
          <option value="tray">Always keep running in the tray</option>
          <option value="quit">Always quit</option>
        </select>
      </section>

      <section className="card" aria-labelledby="s-excl">
        <h2 id="s-excl">Exclude patterns</h2>
        <p>Skip matching paths on the next scan. Use * for any text, for example */Downloads/tmp/*</p>
        {excludes.map(([id, , pat]) => (
          <div className="row" key={id}>
            <code className="grow">{pat}</code>
            <button type="button" className="btn btn-sm" onClick={() => api.removeExclude(id).then(loadExcludes)}>
              Remove
            </button>
          </div>
        ))}
        <form
          className="inline-form"
          onSubmit={(e) => {
            e.preventDefault();
            addExclude();
          }}
        >
          <label className="sr-only" htmlFor="excl">New pattern</label>
          <input id="excl" value={pattern} onChange={(e) => setPattern(e.target.value)} placeholder="*/Downloads/tmp/*" />
          <button type="submit" className="btn btn-sm">Add</button>
        </form>
      </section>

      <section className="card" aria-labelledby="s-look">
        <h2 id="s-look">Appearance</h2>
        <p>Changes apply instantly.</p>
        <div className="row">
          <div className="grow">Theme</div>
          <Seg
            label="Theme"
            value={appearance.theme}
            onChange={(theme) => onAppearance({ theme })}
            options={[["light", "Light"], ["dark", "Dark"], ["system", "Follow Windows"]]}
          />
        </div>
        <div className="row">
          <div className="grow">Text size</div>
          <Seg
            label="Text size"
            value={appearance.textSize}
            onChange={(textSize) => onAppearance({ textSize })}
            options={[["small", "Small"], ["medium", "Medium"], ["large", "Large"]]}
          />
        </div>
        <div className="row">
          <div className="grow">Grid density</div>
          <Seg
            label="Grid density"
            value={appearance.density}
            onChange={(density) => onAppearance({ density })}
            options={[["comfortable", "Comfortable"], ["compact", "Compact"]]}
          />
        </div>
      </section>

      <section className="card" aria-labelledby="s-history">
        <h2 id="s-history">Reading history</h2>
        <p className="muted-text">Reports are made from the reading and listening sessions logged on this computer. Clearing them empties the reports; books, ratings and bookmarks stay.</p>
        <div className="row">
          <button
            type="button"
            className="btn btn-danger"
            onClick={async () => {
              const yes = await ask("Clear all reading and listening history? Reports start again from zero. This can't be undone, except by restoring a backup.", {
                title: "Clear reading history",
                kind: "warning",
                okLabel: "Clear history",
                cancelLabel: "Cancel",
              });
              if (!yes) return;
              invoke<number>("clear_sessions")
                .then((n) => setHistoryNote(`Cleared ${n} sessions.`))
                .catch((e) => setError(String(e)));
            }}
          >
            Clear history
          </button>
          {historyNote && <span role="status">{historyNote}</span>}
        </div>
      </section>

      <BackupSection scanning={scanning} />

      <section className="card" aria-labelledby="s-about">
        <h2 id="s-about">About</h2>
        <p>Noolagam 0.1.0</p>
        <div className="row">
          <div className="grow">Database and covers</div>
          <code className="path">{summary?.dataDir}</code>
        </div>
        <div className="row">
          <div className="grow">Schema version</div>
          <span>{summary?.schemaVersion}</span>
        </div>
      </section>
    </div>
  );
}
