// Typed wrappers around the Rust commands in src-tauri/src/commands.rs.
import { convertFileSrc, invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";

export type RootInfo = {
  id: number;
  path: string;
  label: string | null;
  volumeLabel: string | null;
  online: boolean;
  lastScanAt: number | null;
  fileCount: number;
};

export type Summary = {
  total: number;
  ebooks: number;
  comics: number;
  audiobooks: number;
  missing: number;
  errors: number;
  series: number;
  magazines: number;
  suggestions: number;
  duplicates: number;
  linked: number;
  roots: RootInfo[];
  categories: CategoryCount[];
  dataDir: string;
  schemaVersion: number;
};

export type CategoryCount = { id: number; name: string; kind: "category" | "tag"; count: number };

export type Filters = {
  formats: string[];
  language: "" | "ta" | "en" | "other";
  readStatus: string[];
  minRating: number | null;
  badges: string[];
  availability: "" | "available" | "offline" | "missing";
  offlineRoots: number[];
};

export const NO_FILTERS: Filters = {
  formats: [],
  language: "",
  readStatus: [],
  minRating: null,
  badges: [],
  availability: "",
  offlineRoots: [],
};

/** How many filter groups are set, for the Filters button. */
export const activeFilterCount = (f: Filters) =>
  [f.formats.length > 0, !!f.language, f.readStatus.length > 0, f.minRating != null, f.badges.length > 0, !!f.availability].filter(
    Boolean,
  ).length;

export type FolderRule = { id: number; folderName: string; category: string };

export type View = "all" | "ebook" | "comic" | "audiobook" | "reading" | "missing" | "series" | "magazines" | "linked";
export type Sort = "title" | "author" | "series" | "added" | "opened" | "size";

export type ItemRow = {
  id: number;
  kind: "ebook" | "comic" | "audiobook" | "magazine_issue";
  title: string;
  authors: string;
  format: string;
  status: "ok" | "missing" | "drm" | "error";
  rootId: number | null;
  readStatus: "unread" | "reading" | "finished";
  language: string | null;
  badges: string;
  fingerprint: string | null;
  tracks: number;
  cover: string | null;
  series: string | null;
  seriesIndex: number | null;
  size: number;
  addedAt: number;
  rating: number | null;
  /** Set when the row stands for a whole group (a stacked tile). */
  groupId: number | null;
  groupName: string | null;
  groupType: "series" | "magazine" | null;
  groupCount: number | null;
};

export type ListQuery = {
  search: string;
  sort: Sort;
  view: View;
  categoryId: number | null;
  filters: Filters;
  offset: number;
  limit: number;
  stack?: boolean;
  groupId?: number | null;
};

export type Page = { total: number; offset: number; items: ItemRow[] };

export type FileInfo = {
  id: number;
  path: string;
  size: number;
  format: string;
  status: string;
  error: string | null;
  trackNo: number;
};

export type ItemDetail = {
  id: number;
  kind: string;
  title: string;
  authors: string[];
  language: string | null;
  description: string | null;
  readStatus: string;
  rating: number | null;
  addedAt: number;
  narrators: string[];
  series: string | null;
  seriesIndex: number | null;
  publisher: string | null;
  published: string | null;
  pagesOrDuration: number | null;
  badges: string;
  tags: string[];
  categories: string[];
  cover: string | null;
  files: FileInfo[];
};

export type ScanProgress = {
  rootId: number;
  rootLabel: string;
  phase: "resolving" | "discovering" | "reading" | "covers" | "offline" | "done" | "cancelled" | "error";
  found: number;
  done: number;
  new: number;
  changed: number;
  moved: number;
  missing: number;
  errors: number;
  message: string | null;
};

export const api = {
  summary: () => invoke<Summary>("library_summary"),
  addRoot: (path: string) => invoke<RootInfo>("add_root", { path }),
  removeRoot: (id: number) => invoke<void>("remove_root", { id }),
  startScan: (rootIds: number[] = []) => invoke<boolean>("start_scan", { rootIds }),
  cancelScan: () => invoke<void>("cancel_scan"),
  scanRunning: () => invoke<boolean>("scan_running"),
  listItems: (query: ListQuery) => invoke<Page>("list_items", { query }),
  getItem: (id: number) => invoke<ItemDetail>("get_item", { id }),
  revealFile: (fileId: number) => invoke<void>("reveal_file", { fileId }),
  getSettings: () => invoke<Record<string, string>>("get_settings"),
  setSetting: (key: string, value: string) => invoke<void>("set_setting", { key, value }),
  listExcludes: () => invoke<[number, number | null, string][]>("list_excludes"),
  addExclude: (pattern: string) => invoke<void>("add_exclude", { pattern }),
  removeExclude: (id: number) => invoke<void>("remove_exclude", { id }),
  listFolderRules: () => invoke<FolderRule[]>("list_folder_rules"),
  addFolderRule: (folderName: string, category: string) => invoke<number>("add_folder_rule", { folderName, category }),
  removeFolderRule: (id: number) => invoke<void>("remove_folder_rule", { id }),
};

export const onScanStarted = (cb: () => void): Promise<UnlistenFn> => listen("scan-started", () => cb());
export const onDrivesChanged = (cb: () => void): Promise<UnlistenFn> => listen("drives-changed", () => cb());

export const onScanProgress = (cb: (p: ScanProgress) => void): Promise<UnlistenFn> =>
  listen<ScanProgress>("scan-progress", (e) => cb(e.payload));

export const onLibraryUpdated = (cb: () => void): Promise<UnlistenFn> => listen("library-updated", () => cb());

export const onScanFinished = (cb: (error: string | null) => void): Promise<UnlistenFn> =>
  listen<string | null>("scan-finished", (e) => cb(e.payload));

export function formatBytes(n: number): string {
  if (n < 1024) return `${n} B`;
  const units = ["KB", "MB", "GB"];
  let v = n / 1024;
  let i = 0;
  while (v >= 1024 && i < units.length - 1) {
    v /= 1024;
    i++;
  }
  return `${v.toFixed(v < 10 ? 1 : 0)} ${units[i]}`;
}

export const nf = new Intl.NumberFormat("en-US");

/** URL of a cover in the app's covers folder, via Tauri's asset protocol. */
export function coverUrl(dataDir: string | undefined, cover: string | null): string | null {
  if (!dataDir || !cover) return null;
  return convertFileSrc(`${dataDir}\\covers\\${cover}`);
}

/** "Ponniyin Selvan #3" */
export function seriesLabel(series: string | null, index: number | null): string | null {
  if (!series) return null;
  return index == null ? series : `${series} #${Number.isInteger(index) ? index : index.toFixed(1)}`;
}

export function formatDuration(secs: number): string {
  const h = Math.floor(secs / 3600);
  const m = Math.round((secs % 3600) / 60);
  return h ? `${h} h ${m} m` : `${m} m`;
}
