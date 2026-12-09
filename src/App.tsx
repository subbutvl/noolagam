import { Suspense, lazy, useCallback, useEffect, useMemo, useRef, useState } from "react";
import { open } from "@tauri-apps/plugin-dialog";
import { listen } from "@tauri-apps/api/event";
import {
  activeFilterCount,
  api,
  nf,
  NO_FILTERS,
  onDrivesChanged,
  onLibraryUpdated,
  onScanFinished,
  onScanProgress,
  onScanStarted,
  type Filters,
  type ScanProgress,
  type Sort,
  type Summary,
} from "./lib/api";
import { useAppearance } from "./lib/appearance";
import { Sidebar, type Screen } from "./components/Sidebar";
import { TopBar, type Layout } from "./components/TopBar";
import { FilterBar } from "./components/FilterBar";
import { ScanBanner } from "./components/ScanBanner";
import { LibraryGrid } from "./components/LibraryGrid";
import { DetailPanel } from "./components/DetailPanel";
import { SettingsView } from "./components/SettingsView";
import { Player } from "./components/Player";
import { GroupView } from "./components/GroupView";
import { SuggestionsView } from "./components/SuggestionsView";
import { DuplicatesView } from "./components/DuplicatesView";
import { openAudiobook } from "./lib/player";
// Readers load on first use, so the library opens fast and light.
const ReaderView = lazy(() => import("./components/reader/ReaderView").then((m) => ({ default: m.ReaderView })));

const VIEW_TITLES: Record<string, string> = {
  all: "All books",
  reading: "Continue reading",
  ebook: "Ebooks",
  comic: "Comics",
  audiobook: "Audiobooks",
  missing: "Missing",
  series: "Series",
  magazines: "Magazine groups",
};

export default function App() {
  const [appearance, setAppearance] = useAppearance();
  const [screen, setScreen] = useState<Screen>({ kind: "library", view: "all" });
  // Where to go back to from a group.
  const [prevScreen, setPrevScreen] = useState<Screen>({ kind: "library", view: "all" });
  const [stack, setStack] = useState(() => localStorage.getItem("stackGroups") !== "0");
  const openGroup = useCallback(
    (id: number, name: string) => {
      setScreen((cur) => {
        if (cur.kind !== "group") setPrevScreen(cur);
        return { kind: "group", id, name };
      });
      setSelectedId(null);
    },
    [],
  );
  const [searchInput, setSearchInput] = useState("");
  const [search, setSearch] = useState("");
  const [sort, setSort] = useState<Sort>("title");
  const [layout, setLayoutState] = useState<Layout>(() => (localStorage.getItem("layout") === "list" ? "list" : "grid"));
  const setLayout = (l: Layout) => {
    localStorage.setItem("layout", l);
    setLayoutState(l);
  };
  const [filters, setFilters] = useState<Filters>(NO_FILTERS);
  const [filtersOpen, setFiltersOpen] = useState(false);
  const [summary, setSummary] = useState<Summary | null>(null);
  const [scanning, setScanning] = useState(false);
  const [progress, setProgress] = useState<ScanProgress | null>(null);
  const [refreshKey, setRefreshKey] = useState(0);
  const [selectedId, setSelectedId] = useState<number | null>(null);
  const [readingId, setReadingId] = useState<number | null>(null);
  const [readingAt, setReadingAt] = useState<string | null>(null);
  // Closed to the tray: drop the grid and reader, keep only the player.
  const [hidden, setHidden] = useState(false);
  const openItem = useCallback((id: number, kind: string, at?: string) => {
    if (kind === "audiobook") openAudiobook(id, at);
    else {
      setReadingAt(at ?? null);
      setReadingId(id);
    }
  }, []);
  const [total, setTotal] = useState(0);
  const [error, setError] = useState<string | null>(null);

  const loadSummary = useCallback(() => {
    api.summary().then(setSummary).catch((e) => setError(String(e)));
  }, []);

  // Group edits change sidebar counts and stacked tiles.
  useEffect(() => {
    const f = () => {
      loadSummary();
      setRefreshKey((k) => k + 1);
    };
    window.addEventListener("groups-changed", f);
    return () => window.removeEventListener("groups-changed", f);
  }, [loadSummary]);

  // Debounce typing so search runs at most every 120 ms.
  useEffect(() => {
    const t = setTimeout(() => setSearch(searchInput.trim()), 120);
    return () => clearTimeout(t);
  }, [searchInput]);

  // Scan events. While reading, refresh the grid and counts every 1.5 s.
  const lastRefresh = useRef(0);
  useEffect(() => {
    loadSummary();
    api.scanRunning().then(setScanning).catch(() => {});
    const subs = [
      onScanProgress((p) => {
        setProgress(p);
        const now = Date.now();
        // Refresh while reading (throttled), and always when a folder finishes,
        // so new books show before covers are made.
        const folderDone = p.phase === "done" && p.rootId !== 0;
        if (folderDone || (now - lastRefresh.current > 1500 && p.phase === "reading")) {
          lastRefresh.current = now;
          setRefreshKey((k) => k + 1);
          loadSummary();
        }
      }),
      onLibraryUpdated(() => setRefreshKey((k) => k + 1)),
      // A scan can also start by itself when a library drive is plugged in.
      onScanStarted(() => setScanning(true)),
      listen("window-hidden", () => setHidden(true)),
      listen("window-shown", () => setHidden(false)),
      onDrivesChanged(() => {
        loadSummary();
        setRefreshKey((k) => k + 1);
      }),
      onScanFinished((err) => {
        setScanning(false);
        if (err) setError(err);
        setRefreshKey((k) => k + 1);
        loadSummary();
      }),
    ];
    return () => {
      subs.forEach((s) => s.then((un) => un()));
    };
  }, [loadSummary]);

  const startScan = useCallback(async (rootIds: number[] = []) => {
    setError(null);
    try {
      const started = await api.startScan(rootIds);
      if (started) setScanning(true);
    } catch (e) {
      setError(String(e));
    }
  }, []);

  const addFirstFolder = async () => {
    const picked = await open({ directory: true, multiple: false, title: "Choose your books folder" });
    if (typeof picked !== "string") return;
    try {
      const root = await api.addRoot(picked);
      loadSummary();
      startScan([root.id]);
    } catch (e) {
      setError(String(e));
    }
  };

  const offlineRoots = useMemo(
    () => new Set((summary?.roots ?? []).filter((r) => !r.online).map((r) => r.id)),
    [summary],
  );
  // The availability filter needs to know which drives are offline right now.
  const queryFilters = useMemo(() => ({ ...filters, offlineRoots: [...offlineRoots] }), [filters, offlineRoots]);
  const filterCount = activeFilterCount(filters);
  const viewTitle =
    screen.kind === "library"
      ? screen.category
        ? screen.category.kind === "tag"
          ? `#${screen.category.name}`
          : screen.category.name
        : VIEW_TITLES[screen.view]
      : screen.kind === "group"
        ? screen.name
        : screen.kind === "suggestions"
          ? "Group suggestions"
          : screen.kind === "duplicates"
            ? "Duplicates"
            : "";
  const onTotal = useCallback((n: number) => setTotal(n), []);
  const noRoots = summary !== null && summary.roots.length === 0;

  if (hidden) return <Player dataDir={summary?.dataDir} />;

  return (
    <div className="app">
      <Sidebar
        screen={screen}
        summary={summary}
        onNavigate={(s) => {
          setScreen(s);
          setSelectedId(null);
        }}
      />
      <div className="main">
        {screen.kind === "library" && (
          <TopBar
            search={searchInput}
            onSearch={setSearchInput}
            sort={sort}
            onSort={setSort}
            layout={layout}
            onLayout={setLayout}
            filtersOpen={filtersOpen}
            filterCount={filterCount}
            onToggleFilters={() => setFiltersOpen((o) => !o)}
            scanning={scanning}
            onRescan={() => startScan()}
          />
        )}
        {screen.kind === "library" && filtersOpen && (
          <FilterBar filters={filters} onChange={setFilters} hasOffline={offlineRoots.size > 0} />
        )}
        <ScanBanner progress={progress} scanning={scanning} onCancel={() => api.cancelScan()} />
        {error && (
          <div className="banner warn" role="alert">
            <span>{error}</span>
            <button type="button" className="btn btn-ghost btn-sm" style={{ color: "inherit", marginLeft: "auto" }} onClick={() => setError(null)}>
              Dismiss
            </button>
          </div>
        )}

        <div className="content">
          {screen.kind === "duplicates" ? (
            <section className="library" aria-label="Duplicates">
              <div className="library-head">
                <h1>Duplicates</h1>
              </div>
              <DuplicatesView
                dataDir={summary?.dataDir}
                onChanged={() => {
                  loadSummary();
                  setRefreshKey((k) => k + 1);
                }}
              />
            </section>
          ) : screen.kind === "group" || screen.kind === "suggestions" ? (
            <>
              <section className="library" aria-label={viewTitle}>
                <div className="library-head">
                  {screen.kind === "group" && (
                    <button type="button" className="btn btn-ghost btn-sm" onClick={() => setScreen(prevScreen)}>
                      ← Back
                    </button>
                  )}
                  <h1 lang={/[஀-௿]/.test(viewTitle) ? "ta" : undefined}>{viewTitle}</h1>
                </div>
                {screen.kind === "group" ? (
                  <GroupView
                    groupId={screen.id}
                    dataDir={summary?.dataDir}
                    selectedId={selectedId}
                    onSelect={setSelectedId}
                    onOpen={openItem}
                    onGone={() => setScreen(prevScreen)}
                    onRenamed={(name) => setScreen({ ...screen, name })}
                  />
                ) : (
                  <SuggestionsView dataDir={summary?.dataDir} onOpenGroup={openGroup} />
                )}
              </section>
              {selectedId !== null && (
                <DetailPanel itemId={selectedId} dataDir={summary?.dataDir} refreshKey={refreshKey} onClose={() => setSelectedId(null)} onOpen={openItem} onOpenGroup={openGroup} />
              )}
            </>
          ) : screen.kind === "settings" ? (
            <SettingsView
              summary={summary}
              appearance={appearance}
              onAppearance={setAppearance}
              onChanged={() => {
                loadSummary();
                setRefreshKey((k) => k + 1);
              }}
              scanning={scanning}
              onScan={startScan}
            />
          ) : noRoots ? (
            <div className="empty">
              <h1>Welcome to Noolagam</h1>
              <p>
                Add the folder or drive where your books live. Noolagam reads EPUB, PDF, AZW3, CBZ, CBR, MP3, M4B and
                M4A files and leaves them exactly where they are.
              </p>
              <button type="button" className="btn btn-primary" onClick={addFirstFolder}>
                Add a library folder…
              </button>
            </div>
          ) : (
            <>
              <section className="library" aria-label={viewTitle}>
                <div className="library-head">
                  <h1>{viewTitle}</h1>
                  <span className="count">
                    {nf.format(total)} items{filterCount ? " (filtered)" : ""}
                  </span>
                  {filterCount > 0 && (
                    <button type="button" className="btn btn-ghost btn-sm" onClick={() => setFilters(NO_FILTERS)}>
                      Clear filters
                    </button>
                  )}
                  {!["series", "magazines", "reading"].includes(screen.view) && (
                    <label className="stack-toggle">
                      <input
                        type="checkbox"
                        checked={stack}
                        onChange={(e) => {
                          setStack(e.target.checked);
                          localStorage.setItem("stackGroups", e.target.checked ? "1" : "0");
                        }}
                      />
                      Stack series
                    </label>
                  )}
                </div>
                <LibraryGrid
                  search={search}
                  sort={sort}
                  view={screen.view}
                  categoryId={screen.category?.id ?? null}
                  filters={queryFilters}
                  layout={layout}
                  refreshKey={refreshKey}
                  offlineRoots={offlineRoots}
                  dataDir={summary?.dataDir}
                  selectedId={selectedId}
                  onSelect={setSelectedId}
                  onOpen={openItem}
                  onTotal={onTotal}
                  stack={stack}
                  onOpenGroup={openGroup}
                />
              </section>
              {selectedId !== null && (
                <DetailPanel itemId={selectedId} dataDir={summary?.dataDir} refreshKey={refreshKey} onClose={() => setSelectedId(null)} onOpen={openItem} onOpenGroup={openGroup} />
              )}
            </>
          )}
        </div>
        <Player dataDir={summary?.dataDir} />
      </div>
      {readingId !== null && (
        <Suspense fallback={<div className="reader" />}>
        <ReaderView
          itemId={readingId}
          startAt={readingAt}
          onClose={() => {
            setReadingId(null);
            setRefreshKey((k) => k + 1); // read status and last opened changed
          }}
        />
        </Suspense>
      )}
    </div>
  );
}
