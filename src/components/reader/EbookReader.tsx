import { forwardRef, useEffect, useImperativeHandle, useRef, useState } from "react";
import "foliate-js/view.js";
import { Overlayer } from "foliate-js/overlayer.js";
import sansTamil400 from "@fontsource/noto-sans-tamil/files/noto-sans-tamil-tamil-400-normal.woff2?url";
import sansTamil700 from "@fontsource/noto-sans-tamil/files/noto-sans-tamil-tamil-700-normal.woff2?url";
import serifTamil400 from "@fontsource/noto-serif-tamil/files/noto-serif-tamil-tamil-400-normal.woff2?url";
import serifTamil700 from "@fontsource/noto-serif-tamil/files/noto-serif-tamil-tamil-700-normal.woff2?url";
import { fileUrl, themeColors, type OpenBook, type Resolved } from "../../lib/reader";
import type { ReaderHandle, Location, TocEntry, Selection } from "./types";
import { colorHex, type Note } from "../../lib/notes";

const abs = (u: string) => new URL(u, location.href).href;

// Fonts must be absolute URLs: chapters render in blob: frames.
const FONT_FACES = `
@font-face { font-family: "Noto Sans Tamil"; font-weight: 400; src: url("${abs(sansTamil400)}") format("woff2"); }
@font-face { font-family: "Noto Sans Tamil"; font-weight: 700; src: url("${abs(sansTamil700)}") format("woff2"); }
@font-face { font-family: "Noto Serif Tamil"; font-weight: 400; src: url("${abs(serifTamil400)}") format("woff2"); }
@font-face { font-family: "Noto Serif Tamil"; font-weight: 700; src: url("${abs(serifTamil700)}") format("woff2"); }
/* Tamil letters only: a book's own Latin font still wins for Latin text. */
@font-face { font-family: "Noolagam Tamil"; font-weight: 400; unicode-range: U+0B80-0BFF, U+200C-200D, U+25CC;
  src: url("${abs(serifTamil400)}") format("woff2"); }
@font-face { font-family: "Noolagam Tamil"; font-weight: 700; unicode-range: U+0B80-0BFF, U+200C-200D, U+25CC;
  src: url("${abs(serifTamil700)}") format("woff2"); }
`;

function bookCss(s: Resolved): string {
  const { bg, fg, dark } = themeColors(s.theme);
  const family = s.font ? `"${s.font}", "Noolagam Tamil", serif` : null;
  return `${FONT_FACES}
html { color-scheme: ${dark ? "dark" : "light"}; font-size: ${s.size}% !important; --theme-bg-color: ${bg}; }
html, body { background: ${bg} !important; color: ${fg} !important; }
/* Tamil text without its own font uses Noto Serif Tamil. */
html { font-family: "Noolagam Tamil", serif; }
${family ? `body, body p, body div, body span, body li, body td, body blockquote, body h1, body h2, body h3, body h4 { font-family: ${family} !important; }` : ""}
p, li, blockquote, dd, div { line-height: ${s.lineHeight} !important; }
a:any-link { color: ${dark ? "#7cc4bf" : "#0e6b67"} !important; }
${dark ? "img, svg { filter: brightness(0.9); }" : ""}
`;
}

type FoliateView = HTMLElement & {
  open: (f: File) => Promise<void>;
  init: (o: { lastLocation?: string | null; showTextStart?: boolean }) => Promise<void>;
  close: () => void;
  next: () => Promise<void>;
  prev: () => Promise<void>;
  goTo: (t: string) => Promise<void>;
  goToFraction: (f: number) => Promise<void>;
  getCFI: (index: number, range: Range) => string;
  addAnnotation: (a: { value: string; color?: string }, remove?: boolean) => Promise<unknown>;
  deleteAnnotation: (a: { value: string }) => Promise<unknown>;
  book: { toc?: { label: string; href: string; subitems?: unknown[] }[]; dir?: string };
  renderer: HTMLElement & { setStyles?: (css: string) => void; next: () => void; prev: () => void };
};

type Props = {
  book: OpenBook;
  settings: Resolved;
  onLocation: (l: Location) => void;
  onToc: (toc: TocEntry[]) => void;
  onError: (msg: string) => void;
  onKey: (e: KeyboardEvent) => void;
  highlights: Note[];
  onSelect: (s: Selection | null) => void;
  onShowNote: (locator: string) => void;
};

/** EPUB and AZW3 (KF8) through foliate-js, reflowed and paginated. */
export const EbookReader = forwardRef<ReaderHandle, Props>(function EbookReader({ book, settings, onLocation, onToc, onError, onKey, highlights, onSelect, onShowNote }, ref) {
  const host = useRef<HTMLDivElement>(null);
  const viewRef = useRef<FoliateView | null>(null);
  const [ready, setReady] = useState(false);
  const [opened, setOpened] = useState(false);
  const cb = useRef({ onLocation, onToc, onError, onKey, onSelect, onShowNote });
  cb.current = { onLocation, onToc, onError, onKey, onSelect, onShowNote };
  // Highlights currently drawn, by CFI, with their colour.
  const drawn = useRef(new Map<string, string>());

  useImperativeHandle(ref, () => ({
    next: () => viewRef.current?.next(),
    prev: () => viewRef.current?.prev(),
    goTo: (href: string) => viewRef.current?.goTo(href),
    goToFraction: (f: number) => viewRef.current?.goToFraction(f),
  }));

  // Open the book once.
  useEffect(() => {
    let cancelled = false;
    const view = document.createElement("foliate-view") as FoliateView;
    view.style.cssText = "display:block;width:100%;height:100%";
    host.current?.append(view);
    viewRef.current = view;
    view.addEventListener("relocate", (e: Event) => {
      const d = (e as CustomEvent).detail;
      cb.current.onLocation({
        locator: d.cfi,
        percent: typeof d.fraction === "number" ? d.fraction : null,
        label: d.tocItem?.label ?? null,
      });
    });
    view.addEventListener("load", (e: Event) => {
      // Keys pressed inside a chapter frame still turn pages.
      const { doc, index } = (e as CustomEvent).detail as { doc: Document; index: number };
      doc.addEventListener("keydown", (ev) => cb.current.onKey(ev));
      // Selecting text offers to highlight it.
      const check = () => {
        const sel = doc.getSelection();
        if (!sel || sel.isCollapsed || !sel.rangeCount) return cb.current.onSelect(null);
        const range = sel.getRangeAt(0);
        const text = sel.toString().trim();
        if (!text) return cb.current.onSelect(null);
        const r = range.getBoundingClientRect();
        const frame = doc.defaultView?.frameElement?.getBoundingClientRect();
        const hostBox = host.current?.getBoundingClientRect();
        if (!frame || !hostBox) return;
        cb.current.onSelect({
          locator: view.getCFI(index, range),
          text,
          x: frame.left + r.left + r.width / 2 - hostBox.left,
          y: frame.top + r.top - hostBox.top,
          clear: () => sel.removeAllRanges(),
        });
      };
      doc.addEventListener("pointerup", () => setTimeout(check, 10));
      doc.addEventListener("keyup", (ev) => ev.shiftKey && check());
    });
    view.addEventListener("draw-annotation", (e: Event) => {
      const { draw, annotation } = (e as CustomEvent).detail;
      draw(Overlayer.highlight, { color: colorHex(annotation.color) });
    });
    view.addEventListener("show-annotation", (e: Event) => cb.current.onShowNote((e as CustomEvent).detail.value));
    (async () => {
      try {
        const res = await fetch(fileUrl(book.fileId));
        if (!res.ok) throw new Error(await res.text());
        const blob = await res.blob();
        const file = new File([blob], `book.${book.format === "mobi" ? "mobi" : book.format}`);
        if (cancelled) return;
        await view.open(file);
        if (cancelled) return;
        view.renderer.setAttribute("animated", "");
        setReady(true);
        cb.current.onToc(flatten(view.book.toc ?? []));
        await view.init({ lastLocation: book.locator, showTextStart: !book.locator });
        setOpened(true);
      } catch (e) {
        cb.current.onError(`Couldn't open this book: ${e instanceof Error ? e.message : String(e)}`);
      }
    })();
    return () => {
      cancelled = true;
      view.remove();
      // foliate-js still has animation frames queued; closing right away
      // makes them fail on a torn-down view.
      setTimeout(() => view.close?.(), 250);
      viewRef.current = null;
      drawn.current.clear();
    };
  }, [book.fileId, book.format, book.locator]);

  // Apply settings whenever they change.
  useEffect(() => {
    const view = viewRef.current;
    if (!ready || !view) return;
    const r = view.renderer;
    r.setAttribute("flow", "paginated");
    r.setAttribute("max-column-count", settings.layout === "double" ? "2" : "1");
    // Columns are at most 760px wide; two fit side by side on a wide window.
    r.setAttribute("max-inline-size", "760px");
    r.setAttribute("gap", `${settings.margin}%`);
    r.setAttribute("margin", "48px");
    r.setStyles?.(bookCss(settings));
    // The space around the text columns belongs to the paginator, not the book.
    const { bg, dark } = themeColors(settings.theme);
    r.style.background = bg;
    view.style.background = bg;
    // Highlights: strong enough to see, text still readable through them.
    view.style.setProperty("--overlayer-highlight-opacity", dark ? "0.4" : "0.55");
    view.style.setProperty("--overlayer-highlight-blend-mode", dark ? "screen" : "multiply");
  }, [ready, settings]);

  // Keep drawn highlights in step with the list (added, recoloured, deleted).
  useEffect(() => {
    const view = viewRef.current;
    if (!opened || !view) return;
    const want = new Map(highlights.map((h) => [h.locator, h.color]));
    for (const [value, color] of drawn.current) {
      if (want.get(value) !== color) {
        view.deleteAnnotation({ value }).catch(() => {});
        drawn.current.delete(value);
      }
    }
    for (const [value, color] of want) {
      if (!drawn.current.has(value)) {
        drawn.current.set(value, color);
        view.addAnnotation({ value, color } as { value: string; color: string }).catch(() => {});
      }
    }
  }, [opened, highlights]);

  const { bg } = themeColors(settings.theme);
  return <div ref={host} className="ebook-host" style={{ background: bg }} />;
});

function flatten(items: { label: string; href: string; subitems?: unknown[] }[], depth = 0): TocEntry[] {
  return items.flatMap((i) => [
    { label: i.label?.trim() || "Untitled", target: i.href, depth },
    ...flatten((i.subitems ?? []) as { label: string; href: string; subitems?: unknown[] }[], depth + 1),
  ]);
}
