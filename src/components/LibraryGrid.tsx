import { useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";
import { useVirtualizer } from "@tanstack/react-virtual";
import { api, coverUrl, formatBytes, seriesLabel, type Filters, type ItemRow, type Sort, type View } from "../lib/api";
import { BADGE_LABEL, Cover, isTamil } from "./Cover";
import type { Layout } from "./TopBar";

const PAGE = 240;

type Props = {
  search: string;
  sort: Sort;
  view: View;
  categoryId: number | null;
  filters: Filters;
  layout: Layout;
  /** Bumped by the parent to reload, for example while a scan adds books. */
  refreshKey: number;
  offlineRoots: Set<number>;
  dataDir: string | undefined;
  selectedId: number | null;
  onSelect: (id: number) => void;
  /** Ctrl or Shift click: several books at once (empty clears). */
  multi?: Set<number>;
  onMulti?: (items: { id: number; kind: string; title: string }[]) => void;
  /** Double-click or Enter: open the reader. */
  onOpen: (id: number, kind: string) => void;
  onTotal: (n: number) => void;
  /** Show each accepted group as one stacked tile. */
  stack?: boolean;
  /** List one group's books, in its order. */
  groupId?: number | null;
  onOpenGroup?: (id: number, name: string) => void;
};

/**
 * Virtualised cover grid. Only rows on screen are drawn, and rows are fetched
 * from SQLite a page at a time, so a 50,000-book library stays light.
 */
export function LibraryGrid({
  search,
  sort,
  view,
  categoryId,
  filters,
  layout,
  refreshKey,
  offlineRoots,
  dataDir,
  selectedId,
  onSelect,
  multi,
  onMulti,
  onOpen,
  onTotal,
  stack = false,
  groupId = null,
  onOpenGroup,
}: Props) {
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
  const isList = layout === "list";
  const cols = isList ? 1 : Math.max(1, Math.floor((width + gap) / (tile + gap)));
  const tileW = (width - gap * (cols - 1)) / cols;
  const rowH = isList ? 40 : tileW * 1.5 + 64;
  const rowGap = isList ? 0 : gap;
  // Filters as a string, so a new object with the same values doesn't reload.
  const filterKey = JSON.stringify(filters);
  const rowCount = Math.ceil(total / cols);

  const loadPage = useCallback(
    (page: number, gen: number) => {
      if (loading.current.has(page)) return;
      loading.current.add(page);
      api
        .listItems({ search, sort, view, categoryId, filters: JSON.parse(filterKey), offset: page * PAGE, limit: PAGE, stack, groupId })
        .then((res) => {
          if (gen !== generation.current) return;
          setTotal(res.total);
          onTotal(res.total);
          setPages((prev) => new Map(prev).set(page, res.items));
        })
        .catch((e) => console.error(e))
        .finally(() => loading.current.delete(page));
    },
    [search, sort, view, categoryId, filterKey, onTotal, stack, groupId],
  );

  // New query: start over from the first page.
  useEffect(() => {
    generation.current += 1;
    loading.current.clear();
    setPages(new Map());
    scrollRef.current?.scrollTo({ top: 0 });
    loadPage(0, generation.current);
  }, [search, sort, view, categoryId, filterKey, loadPage, stack, groupId]);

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
    estimateSize: () => rowH + rowGap,
    overscan: 3,
  });
  useEffect(() => virtualizer.measure(), [rowH, rowGap, virtualizer]);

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

  // Ctrl click toggles a book, Shift click takes the run from the last one clicked.
  const anchor = useRef<number | null>(null);
  const loaded = () =>
    [...pages.entries()]
      .sort((a, b) => a[0] - b[0])
      .flatMap(([, items]) => items)
      .filter((x) => x.groupId == null);
  const pick = (e: React.MouseEvent, item: ItemRow) => {
    const all = loaded();
    const brief = (x: ItemRow) => ({ id: x.id, kind: x.kind, title: x.title });
    if (onMulti && (e.ctrlKey || e.metaKey)) {
      const cur = new Set(multi && multi.size ? multi : selectedId != null ? [selectedId] : []);
      if (cur.has(item.id)) cur.delete(item.id);
      else cur.add(item.id);
      anchor.current = item.id;
      onMulti(all.filter((x) => cur.has(x.id)).map(brief));
      return;
    }
    if (onMulti && e.shiftKey && (anchor.current ?? selectedId) != null) {
      const from = all.findIndex((x) => x.id === (anchor.current ?? selectedId));
      const to = all.findIndex((x) => x.id === item.id);
      if (from >= 0 && to >= 0) {
        onMulti(all.slice(Math.min(from, to), Math.max(from, to) + 1).map(brief));
        return;
      }
    }
    anchor.current = item.id;
    onMulti?.([]);
    onSelect(item.id);
  };
  const isSel = (id: number) => id === selectedId || !!multi?.has(id);

  const isOffline = (item: ItemRow) => item.rootId != null && offlineRoots.has(item.rootId);

  if (isList) {
    return (
      <div className={`grid-scroll list-scroll`} ref={scrollRef} role="grid" aria-label="Books" aria-rowcount={total + 1}>
        <div className="list-row list-head" role="row">
          <span role="columnheader">Title</span>
          <span role="columnheader">Author</span>
          <span role="columnheader">Series</span>
          <span role="columnheader">Format</span>
          <span role="columnheader" className="num">Size</span>
          <span role="columnheader">Added</span>
          <span role="columnheader">Notes</span>
        </div>
        <div style={{ height: virtualizer.getTotalSize(), position: "relative" }}>
          {rows.map((row) => {
            const item = itemAt(row.index);
            if (!item) {
              return <div key={row.key} className="list-row skeleton" role="row" aria-busy="true" style={{ top: row.start }} />;
            }
            const badges = item.badges.split(",").filter(Boolean);
            if (item.groupId != null) {
              return (
                <button
                  key={row.key}
                  type="button"
                  role="row"
                  className="list-row group-row"
                  style={{ top: row.start }}
                  onClick={() => onOpenGroup?.(item.groupId!, item.groupName ?? "")}
                >
                  <span role="gridcell" className="list-title" lang={isTamil(item.groupName ?? "") ? "ta" : undefined}>
                    ▤ {item.groupName}
                  </span>
                  <span role="gridcell" className="list-dim">{item.authors || "—"}</span>
                  <span role="gridcell" className="list-dim">{item.groupType === "magazine" ? "Magazine" : "Series"}</span>
                  <span role="gridcell" className="list-dim">{item.groupCount} books</span>
                  <span role="gridcell" />
                  <span role="gridcell" />
                  <span role="gridcell" />
                </button>
              );
            }
            return (
              <button
                key={row.key}
                type="button"
                role="row"
                className={`list-row${item.status === "missing" ? " missing" : ""}`}
                aria-selected={isSel(item.id)}
                style={{ top: row.start }}
                onClick={(e) => pick(e, item)}
                onDoubleClick={() => onOpen(item.id, item.kind)}
              >
                <span role="gridcell" className="list-title" lang={isTamil(item.title) ? "ta" : undefined} title={item.title}>
                  {item.title}
                </span>
                <span role="gridcell" className="list-dim">{item.authors || "—"}</span>
                <span role="gridcell" className="list-dim">{seriesLabel(item.series, item.seriesIndex) ?? ""}</span>
                <span role="gridcell">
                  <span className="badge flat">{item.format.toUpperCase()}</span>
                  {item.kind === "audiobook" && item.tracks > 1 ? <span className="list-dim"> · {item.tracks} tracks</span> : null}
                </span>
                <span role="gridcell" className="list-dim num">{formatBytes(item.size)}</span>
                <span role="gridcell" className="list-dim">{dateFmt.format(new Date(item.addedAt * 1000))}</span>
                <span role="gridcell" className="list-badges">
                  {badges.map((b) => (
                    <span key={b} className={`badge flat ${BADGE_LABEL[b]?.[1] ?? ""}`}>{BADGE_LABEL[b]?.[0] ?? b}</span>
                  ))}
                  {item.status === "missing" && <span className="badge flat danger">Missing</span>}
                  {isOffline(item) && item.status !== "missing" && <span className="badge flat warn">Offline</span>}
                </span>
              </button>
            );
          })}
        </div>
      </div>
    );
  }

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
              if (item.groupId != null) {
                return (
                  <button
                    key={`g${item.groupId}`}
                    type="button"
                    role="gridcell"
                    className="tile tile-group"
                    aria-label={`${item.groupName}, ${item.groupType === "magazine" ? "magazine" : "series"} of ${item.groupCount}`}
                    onClick={() => onOpenGroup?.(item.groupId!, item.groupName ?? "")}
                  >
                    <div className="stack">
                      <span className="stack-sheet s2" aria-hidden="true" />
                      <span className="stack-sheet s1" aria-hidden="true" />
                      <Cover item={{ ...item, title: item.groupName ?? item.title }} src={coverUrl(dataDir, item.cover)} offline={isOffline(item)} />
                      <span className="stack-count">{item.groupCount}</span>
                    </div>
                    <div className="tile-title" lang={isTamil(item.groupName ?? "") ? "ta" : undefined}>
                      {item.groupName}
                    </div>
                    <div className="tile-sub">
                      {item.groupType === "magazine" ? "Magazine" : "Series"} · {item.groupCount} {item.groupType === "magazine" ? "issues" : "books"}
                    </div>
                  </button>
                );
              }
              return (
                <button
                  key={item.id}
                  type="button"
                  role="gridcell"
                  className={`tile${item.status === "missing" ? " missing" : ""}`}
                  aria-selected={isSel(item.id)}
                  onClick={(e) => pick(e, item)}
                  onDoubleClick={() => onOpen(item.id, item.kind)}
                >
                  <Cover
                    item={item}
                    src={coverUrl(dataDir, item.cover)}
                    offline={isOffline(item)}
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

const dateFmt = new Intl.DateTimeFormat("en-IN", { day: "numeric", month: "short", year: "numeric" });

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
