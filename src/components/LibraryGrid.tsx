import { useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";
import { useVirtualizer } from "@tanstack/react-virtual";
import { api, coverUrl, seriesLabel, type ItemRow, type Sort, type View } from "../lib/api";
import { Cover } from "./Cover";

const PAGE = 240;

type Props = {
  search: string;
  sort: Sort;
  view: View;
  /** Bumped by the parent to reload, for example while a scan adds books. */
  refreshKey: number;
  offlineRoots: Set<number>;
  dataDir: string | undefined;
  selectedId: number | null;
  onSelect: (id: number) => void;
  onTotal: (n: number) => void;
};

/**
 * Virtualised cover grid. Only rows on screen are drawn, and rows are fetched
 * from SQLite a page at a time, so a 50,000-book library stays light.
 */
export function LibraryGrid({ search, sort, view, refreshKey, offlineRoots, dataDir, selectedId, onSelect, onTotal }: Props) {
  const scrollRef = useRef<HTMLDivElement>(null);
  const [width, setWidth] = useState(800);
  const [total, setTotal] = useState(0);
  const [pages, setPages] = useState<Map<number, ItemRow[]>>(new Map());
  const pagesRef = useRef(pages);
  pagesRef.current = pages;
  const loading = useRef(new Set<number>());
  const generation = useRef(0);

  // Column count follows the window width and the tile size from settings.
  useLayoutEffect(() => {
    const el = scrollRef.current;
    if (!el) return;
    const ro = new ResizeObserver(() => setWidth(el.clientWidth - 48));
    ro.observe(el);
    return () => ro.disconnect();
  }, []);
  const css = getComputedStyle(document.documentElement);
  const tile = parseInt(css.getPropertyValue("--tile")) || 140;
  const gap = parseInt(css.getPropertyValue("--tile-gap")) || 16;
  const cols = Math.max(1, Math.floor((width + gap) / (tile + gap)));
  const tileW = (width - gap * (cols - 1)) / cols;
  const rowH = tileW * 1.5 + 64;
  const rowCount = Math.ceil(total / cols);

  const loadPage = useCallback(
    (page: number, gen: number) => {
      if (loading.current.has(page)) return;
      loading.current.add(page);
      api
        .listItems({ search, sort, view, offset: page * PAGE, limit: PAGE })
        .then((res) => {
          if (gen !== generation.current) return;
          setTotal(res.total);
          onTotal(res.total);
          setPages((prev) => new Map(prev).set(page, res.items));
        })
        .catch((e) => console.error(e))
        .finally(() => loading.current.delete(page));
    },
    [search, sort, view, onTotal],
  );

  // New query: start over from the first page.
  useEffect(() => {
    generation.current += 1;
    loading.current.clear();
    setPages(new Map());
    scrollRef.current?.scrollTo({ top: 0 });
    loadPage(0, generation.current);
  }, [search, sort, view, loadPage]);

  // Refresh (scan progress): reload the pages in view, keep the scroll position.
  const firstRun = useRef(true);
  useEffect(() => {
    if (firstRun.current) {
      firstRun.current = false;
      return;
    }
    generation.current += 1;
    loading.current.clear();
    const inView = [...pagesRef.current.keys()];
    if (inView.length === 0) inView.push(0);
    inView.forEach((page) => loadPage(page, generation.current));
  }, [refreshKey]);

  const virtualizer = useVirtualizer({
    count: rowCount,
    getScrollElement: () => scrollRef.current,
    estimateSize: () => rowH + gap,
    overscan: 3,
  });
  useEffect(() => virtualizer.measure(), [rowH, gap, virtualizer]);

  const rows = virtualizer.getVirtualItems();
  useEffect(() => {
    if (rows.length === 0) return;
    const first = rows[0].index * cols;
    const last = Math.min(total - 1, (rows[rows.length - 1].index + 1) * cols - 1);
    for (let p = Math.floor(first / PAGE); p <= Math.floor(last / PAGE); p++) {
      if (!pages.has(p)) loadPage(p, generation.current);
    }
  }, [rows, cols, total, pages, loadPage]);

  const itemAt = (i: number): ItemRow | undefined => pages.get(Math.floor(i / PAGE))?.[i % PAGE];

  return (
    <div className="grid-scroll" ref={scrollRef} role="grid" aria-label="Books" aria-rowcount={rowCount}>
      <div style={{ height: virtualizer.getTotalSize(), position: "relative" }}>
        {rows.map((row) => (
          <div
            key={row.key}
            className="grid-row"
            role="row"
            style={{ top: row.start, gridTemplateColumns: `repeat(${cols}, minmax(0, 1fr))` }}
          >
            {Array.from({ length: cols }, (_, c) => {
              const i = row.index * cols + c;
              if (i >= total) return null;
              const item = itemAt(i);
              if (!item) {
                return (
                  <div key={c} className="tile tile-skeleton" role="gridcell" aria-busy="true">
                    <div className="cover" />
                  </div>
                );
              }
              return (
                <button
                  key={item.id}
                  type="button"
                  role="gridcell"
                  className={`tile${item.status === "missing" ? " missing" : ""}`}
                  aria-selected={item.id === selectedId}
                  onClick={() => onSelect(item.id)}
                >
                  <Cover
                    item={item}
                    src={coverUrl(dataDir, item.cover)}
                    offline={item.rootId != null && offlineRoots.has(item.rootId)}
                  />
                  <div className="tile-title">{item.title}</div>
                  <div className="tile-sub">
                    {seriesLabel(item.series, item.seriesIndex) ?? (item.authors || kindLabel(item))}
                  </div>
                </button>
              );
            })}
          </div>
        ))}
      </div>
    </div>
  );
}

function kindLabel(item: ItemRow): string {
  switch (item.kind) {
    case "audiobook":
      return item.tracks > 1 ? `Audiobook · ${item.tracks} tracks` : "Audiobook";
    case "comic":
      return "Comic";
    default:
      return item.format.toUpperCase();
  }
}
