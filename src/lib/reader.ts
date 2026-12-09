// Reader commands and URLs (see src-tauri/src/reader.rs).
import { invoke } from "@tauri-apps/api/core";

export type OpenBook = {
  itemId: number;
  fileId: number;
  format: string;
  title: string;
  size: number;
  language: string | null;
  badges: string;
  locator: string | null;
  percent: number | null;
  pages: number | null;
};

export type ReaderTheme = "light" | "sepia" | "dark" | "app";

export type ReaderSettings = {
  font: string | null;
  size: number | null;
  lineHeight: number | null;
  margin: number | null;
  theme: ReaderTheme | null;
  layout: "single" | "double" | null;
};

export type Resolved = { font: string; size: number; lineHeight: number; margin: number; theme: ReaderTheme; layout: "single" | "double" };

export const DEFAULTS: Resolved = { font: "", size: 100, lineHeight: 1.5, margin: 6, theme: "light", layout: "single" };

export function resolve(global: ReaderSettings, book: ReaderSettings | null): Resolved {
  const pick = <K extends keyof Resolved>(k: K): Resolved[K] =>
    ((book?.[k] ?? global[k] ?? DEFAULTS[k]) as Resolved[K]);
  return { font: pick("font"), size: pick("size"), lineHeight: pick("lineHeight"), margin: pick("margin"), theme: pick("theme"), layout: pick("layout") };
}

export const readerApi = {
  open: (itemId: number) => invoke<OpenBook>("open_book", { itemId }),
  close: () => invoke<void>("close_book"),
  savePosition: (itemId: number, locator: string, percent: number | null) =>
    invoke<void>("save_position", { itemId, locator, percent }),
  logSession: (s: { itemId: number; startedAt: number; seconds: number; fromLocator: string | null; toLocator: string | null; kind: "read" | "listen" }) =>
    invoke<void>("log_session", s),
  getSettings: (itemId: number) => invoke<{ global: ReaderSettings; book: ReaderSettings | null }>("get_reader_settings", { itemId }),
  setSettings: (itemId: number | null, settings: ReaderSettings | null) =>
    invoke<void>("set_reader_settings", { itemId, settings }),
};

// Custom protocols look like http://book.localhost/... on Windows.
const BASE = navigator.userAgent.includes("Windows") ? "http://book.localhost" : "book://localhost";
export const fileUrl = (fileId: number) => `${BASE}/file/${fileId}`;
export const pageUrl = (fileId: number, n: number) => `${BASE}/page/${fileId}/${n}`;

/** Page colours for each reader theme. "app" follows the app's light or dark mode. */
export function themeColors(theme: ReaderTheme): { bg: string; fg: string; dark: boolean } {
  const t = theme === "app" ? (document.documentElement.dataset.theme === "dark" ? "dark" : "light") : theme;
  switch (t) {
    case "sepia":
      return { bg: "#f4ecd8", fg: "#5b4636", dark: false };
    case "dark":
      return { bg: "#1b1c1e", fg: "#d8d4cc", dark: true };
    default:
      return { bg: "#ffffff", fg: "#1c1b19", dark: false };
  }
}

export const FONTS: [string, string][] = [
  ["", "Book's own"],
  ["Noto Serif Tamil", "Noto Serif Tamil"],
  ["Noto Sans Tamil", "Noto Sans Tamil"],
  ["Georgia", "Georgia"],
  ["Cambria", "Cambria"],
  ["Palatino Linotype", "Palatino"],
  ["Book Antiqua", "Book Antiqua"],
  ["Times New Roman", "Times New Roman"],
  ["Segoe UI", "Segoe UI"],
  ["Calibri", "Calibri"],
  ["Verdana", "Verdana"],
  ["Nirmala UI", "Nirmala UI (Windows Tamil)"],
];
