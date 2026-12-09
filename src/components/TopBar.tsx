import type { Sort } from "../lib/api";

type Props = {
  search: string;
  onSearch: (s: string) => void;
  sort: Sort;
  onSort: (s: Sort) => void;
  scanning: boolean;
  onRescan: () => void;
};

export function TopBar({ search, onSearch, sort, onSort, scanning, onRescan }: Props) {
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
          value={search}
          onChange={(e) => onSearch(e.target.value)}
          placeholder="Search title, author, series, filename…"
          spellCheck={false}
        />
      </label>
      <label className="field-label">
        Sort
        <select className="select" value={sort} onChange={(e) => onSort(e.target.value as Sort)}>
          <option value="title">Title</option>
          <option value="author">Author</option>
          <option value="series">Series order</option>
          <option value="added">Date added</option>
          <option value="opened">Last opened</option>
          <option value="size">File size</option>
        </select>
      </label>
      <button type="button" className="btn btn-primary" onClick={onRescan} disabled={scanning}>
        <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" aria-hidden="true">
          <path d="M20 12a8 8 0 1 1-2.3-5.7M20 4v5h-5" />
        </svg>
        {scanning ? "Scanning…" : "Rescan"}
      </button>
    </header>
  );
}
