import { useEffect, useState } from "react";
import { open } from "@tauri-apps/plugin-dialog";
import { api, nf, type Summary } from "../lib/api";
import type { Appearance } from "../lib/appearance";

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
  const [excludes, setExcludes] = useState<[number, number | null, string][]>([]);
  const [pattern, setPattern] = useState("");

  const loadExcludes = () => api.listExcludes().then(setExcludes).catch(() => {});
  useEffect(() => {
    loadExcludes();
  }, []);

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

      <section className="card" aria-labelledby="s-about">
        <h2 id="s-about">About</h2>
        <p>Noolagam 0.1.0 · phase 1 foundation</p>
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
