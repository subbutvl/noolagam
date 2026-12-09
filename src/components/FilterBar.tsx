import type { Filters } from "../lib/api";
import { NO_FILTERS } from "../lib/api";

type Props = { filters: Filters; onChange: (f: Filters) => void; hasOffline: boolean };

const FORMATS = ["epub", "pdf", "azw3", "cbz", "cbr", "mp3", "m4b", "m4a"];
const BADGES: [string, string][] = [
  ["drm", "DRM"],
  ["legacy_tamil", "Legacy font"],
  ["image_only", "Image only"],
  ["error", "Error"],
  ["duplicate", "Duplicate"],
  ["adapted", "Adapted to screen"],
  ["linked", "Has audio link"],
];
const READ: [string, string][] = [
  ["unread", "Unread"],
  ["reading", "Reading"],
  ["finished", "Finished"],
];

function toggle(list: string[], v: string): string[] {
  return list.includes(v) ? list.filter((x) => x !== v) : [...list, v];
}

/** Toggle chips; several picks in one group mean "any of these". */
function Chips({ label, options, selected, onToggle }: { label: string; options: [string, string][]; selected: string[]; onToggle: (v: string) => void }) {
  return (
    <div className="filter-group" role="group" aria-label={label}>
      <span className="filter-label">{label}</span>
      {options.map(([v, text]) => (
        <button key={v} type="button" className="fchip" aria-pressed={selected.includes(v)} onClick={() => onToggle(v)}>
          {text}
        </button>
      ))}
    </div>
  );
}

export function FilterBar({ filters: f, onChange, hasOffline }: Props) {
  const set = (patch: Partial<Filters>) => onChange({ ...f, ...patch });
  const one = <T extends string>(current: T, v: T): T => (current === v ? ("" as T) : v);
  return (
    <div className="filterbar" aria-label="Filters">
      <Chips
        label="Format"
        options={FORMATS.map((x) => [x, x.toUpperCase()])}
        selected={f.formats}
        onToggle={(v) => set({ formats: toggle(f.formats, v) })}
      />
      <Chips
        label="Language"
        options={[
          ["ta", "Tamil"],
          ["en", "English"],
          ["other", "Other"],
        ]}
        selected={[f.language]}
        onToggle={(v) => set({ language: one(f.language, v as Filters["language"]) })}
      />
      <Chips label="Status" options={READ} selected={f.readStatus} onToggle={(v) => set({ readStatus: toggle(f.readStatus, v) })} />
      <Chips
        label="Rating"
        options={[
          ["3", "3★ and up"],
          ["4", "4★ and up"],
          ["5", "5★"],
        ]}
        selected={f.minRating == null ? [] : [String(f.minRating)]}
        onToggle={(v) => set({ minRating: f.minRating === Number(v) ? null : Number(v) })}
      />
      <Chips label="Badges" options={BADGES} selected={f.badges} onToggle={(v) => set({ badges: toggle(f.badges, v) })} />
      <Chips
        label="Files"
        options={[["available", "Available"], ...(hasOffline ? [["offline", "On offline drives"] as [string, string]] : []), ["missing", "Missing"]]}
        selected={[f.availability]}
        onToggle={(v) => set({ availability: one(f.availability, v as Filters["availability"]) })}
      />
      <button type="button" className="btn btn-ghost btn-sm filter-clear" onClick={() => onChange({ ...NO_FILTERS, offlineRoots: f.offlineRoots })}>
        Clear filters
      </button>
    </div>
  );
}
