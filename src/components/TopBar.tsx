import type { Sort } from "../lib/api";

export type Layout = "grid" | "list";

type Props = {
  search: string;
  onSearch: (s: string) => void;
  sort: Sort;
  onSort: (s: Sort) => void;
  layout: Layout;
  onLayout: (l: Layout) => void;
  filtersOpen: boolean;
  filterCount: number;
  onToggleFilters: () => void;
  scanning: boolean;
  onRescan: () => void;
};

export function TopBar(p: Props) {
  return (
    <header className="topbar">
      <label className="search">
        <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="var(--muted2)" strokeWidth="2" aria-hidden="true">
          <circle cx="11" cy="11" r="7" />
          <path d="M20 20l-3.5-3.5" />
        </svg>
        <span className="sr-only">Search</span>
        <input
          type="search"
          value={p.search}
          onChange={(e) => p.onSearch(e.target.value)}
          placeholder="Search title, author, series, filename…"
          spellCheck={false}
        />
      </label>
      <button
        type="button"
        className={`btn${p.filterCount ? " btn-on" : ""}`}
        aria-expanded={p.filtersOpen}
        onClick={p.onToggleFilters}
      >
        <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" aria-hidden="true">
          <path d="M4 5h16l-6 7.5V19l-4 1v-7.5z" />
        </svg>
        Filters{p.filterCount ? ` · ${p.filterCount}` : ""}
      </button>
      <label className="field-label">
        Sort
        <select className="select" value={p.sort} onChange={(e) => p.onSort(e.target.value as Sort)}>
          <option value="title">Title</option>
          <option value="author">Author</option>
          <option value="series">Series order</option>
          <option value="added">Date added</option>
          <option value="opened">Last opened</option>
          <option value="size">File size</option>
        </select>
      </label>
      <div className="seg" role="group" aria-label="Layout">
        <button type="button" aria-pressed={p.layout === "grid"} onClick={() => p.onLayout("grid")} title="Covers">
          <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" aria-hidden="true">
            <rect x="4" y="4" width="7" height="7" />
            <rect x="13" y="4" width="7" height="7" />
            <rect x="4" y="13" width="7" height="7" />
            <rect x="13" y="13" width="7" height="7" />
          </svg>
          <span className="sr-only">Covers</span>
        </button>
        <button type="button" aria-pressed={p.layout === "list"} onClick={() => p.onLayout("list")} title="List">
          <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" aria-hidden="true">
            <path d="M4 6h16M4 12h16M4 18h16" />
          </svg>
          <span className="sr-only">List</span>
        </button>
      </div>
      <button type="button" className="btn btn-primary" onClick={p.onRescan} disabled={p.scanning}>
        <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" aria-hidden="true">
          <path d="M20 12a8 8 0 1 1-2.3-5.7M20 4v5h-5" />
        </svg>
        {p.scanning ? "Scanning…" : "Rescan"}
      </button>
    </header>
  );
}
