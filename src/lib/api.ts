// Typed wrappers around the Rust commands in src-tauri/src/commands.rs.
import { invoke } from "@tauri-apps/api/core";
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
  roots: RootInfo[];
  dataDir: string;
  schemaVersion: number;
};

export type View = "all" | "ebook" | "comic" | "audiobook" | "reading" | "missing";
export type Sort = "title" | "author" | "added" | "opened" | "size";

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
  files: FileInfo[];
};

export type ScanProgress = {
  rootId: number;
  rootLabel: string;
  phase: "resolving" | "discovering" | "reading" | "offline" | "done" | "cancelled" | "error";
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
  listItems: (query: { search: string; sort: Sort; view: View; offset: number; limit: number }) =>
    invoke<Page>("list_items", { query }),
  getItem: (id: number) => invoke<ItemDetail>("get_item", { id }),
  revealFile: (fileId: number) => invoke<void>("reveal_file", { fileId }),
  getSettings: () => invoke<Record<string, string>>("get_settings"),
  setSetting: (key: string, value: string) => invoke<void>("set_setting", { key, value }),
  listExcludes: () => invoke<[number, number | null, string][]>("list_excludes"),
  addExclude: (pattern: string) => invoke<void>("add_exclude", { pattern }),
  removeExclude: (id: number) => invoke<void>("remove_exclude", { id }),
};

export const onScanProgress = (cb: (p: ScanProgress) => void): Promise<UnlistenFn> =>
  listen<ScanProgress>("scan-progress", (e) => cb(e.payload));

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
