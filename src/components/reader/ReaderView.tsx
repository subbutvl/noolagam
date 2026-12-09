import { useCallback, useEffect, useRef, useState } from "react";
import { readerApi, resolve, themeColors, FONTS, type OpenBook, type ReaderSettings, type Resolved } from "../../lib/reader";
import { isTamil } from "../Cover";
import { EbookReader } from "./EbookReader";
import { PdfReader, type Zoom } from "./PdfReader";
import { ComicReader, type ComicMode } from "./ComicReader";
import type { Location, ReaderHandle, TocEntry } from "./types";

type Props = { itemId: number; onClose: () => void };

const COMIC_KEY = "comicMode";
const loadComicMode = (): ComicMode => {
  try {
    return { spread: "single", rtl: false, fit: "height", ...JSON.parse(localStorage.getItem(COMIC_KEY) ?? "{}") };
  } catch {
    return { spread: "single", rtl: false, fit: "height" };
  }
};

/** Full-window reader. The library stays mounted underneath, so closing is instant. */
export function ReaderView({ itemId, onClose }: Props) {
  const [book, setBook] = useState<OpenBook | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [loc, setLoc] = useState<Location | null>(null);
  const [toc, setToc] = useState<TocEntry[]>([]);
  const [panel, setPanel] = useState<"toc" | "settings" | null>(null);
  const [global, setGlobal] = useState<ReaderSettings>({} as ReaderSettings);
  const [own, setOwn] = useState<ReaderSettings | null>(null);
  const [zoom, setZoom] = useState<Zoom>("width");
  const [pdfPages, setPdfPages] = useState(0);
  const [comic, setComic] = useState<ComicMode>(loadComicMode);
  const viewer = useRef<ReaderHandle>(null);
  const started = useRef({ at: Math.floor(Date.now() / 1000), from: null as string | null });
  const lastLoc = useRef<Location | null>(null);

  useEffect(() => {
    let alive = true;
    readerApi
      .open(itemId)
      .then((b) => {
        if (!alive) return;
        started.current.from = b.locator;
        setBook(b);
      })
      .catch((e) => alive && setError(String(e)));
    readerApi
      .getSettings(itemId)
      .then((s) => {
        if (!alive) return;
        setGlobal(s.global);
        setOwn(s.book);
      })
      .catch(() => {});
    return () => {
      alive = false;
    };
  }, [itemId]);

  // Save the position a moment after it stops changing.
  useEffect(() => {
    if (!loc) return;
    lastLoc.current = loc;
    const t = setTimeout(() => readerApi.savePosition(itemId, loc.locator, loc.percent).catch(() => {}), 1200);
    return () => clearTimeout(t);
  }, [loc, itemId]);

  const close = useCallback(() => {
    const l = lastLoc.current;
    const s = started.current;
    if (l) readerApi.savePosition(itemId, l.locator, l.percent).catch(() => {});
    readerApi
      .logSession({
        itemId,
        startedAt: s.at,
        seconds: Math.floor(Date.now() / 1000) - s.at,
        fromLocator: s.from,
        toLocator: l?.locator ?? null,
        kind: "read",
      })
      .catch(() => {});
    readerApi.close().catch(() => {});
    onClose();
  }, [itemId, onClose]);

  const onKey = useCallback(
    (e: KeyboardEvent) => {
      if ((e.target as HTMLElement)?.closest?.("input, select, textarea")) return;
      const rtl = book && ["cbz", "cbr"].includes(book.format) && comic.rtl;
      const fwd = rtl ? "ArrowLeft" : "ArrowRight";
      const back = rtl ? "ArrowRight" : "ArrowLeft";
      if (e.key === "Escape") {
        if (panel) setPanel(null);
        else close();
      } else if (e.key === fwd || e.key === "PageDown" || (e.key === " " && !e.shiftKey)) {
        e.preventDefault();
        viewer.current?.next();
      } else if (e.key === back || e.key === "PageUp" || (e.key === " " && e.shiftKey)) {
        e.preventDefault();
        viewer.current?.prev();
      }
    },
    [book, comic.rtl, panel, close],
  );
  useEffect(() => {
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [onKey]);

  const settings: Resolved = resolve(global, own);
  const saveSettings = (patch: Partial<ReaderSettings>, onlyThisBook: boolean) => {
    if (onlyThisBook) {
      const next = { ...(own ?? ({} as ReaderSettings)), ...settingsAsStored(settings), ...patch };
      setOwn(next);
      readerApi.setSettings(itemId, next).catch((e) => setError(String(e)));
    } else {
      const next = { ...global, ...patch };
      setGlobal(next);
      readerApi.setSettings(null, next).catch((e) => setError(String(e)));
    }
  };
  const setComicMode = (m: Partial<ComicMode>) => {
    const next = { ...comic, ...m };
    setComic(next);
    localStorage.setItem(COMIC_KEY, JSON.stringify(next));
  };

  const kind = !book ? null : ["cbz", "cbr"].includes(book.format) ? "comic" : book.format === "pdf" ? "pdf" : "ebook";
  const { bg, fg, dark } = themeColors(settings.theme);
  const pct = loc?.percent != null ? Math.round(loc.percent * 100) : null;
  const rtlComic = kind === "comic" && comic.rtl;
  const legacy = book?.badges.split(",").includes("legacy_tamil");

  return (
    <div className={`reader${dark ? " reader-dark" : ""}`} role="dialog" aria-label={book?.title ?? "Reader"} style={{ background: bg, color: fg }}>
      <header className="reader-bar">
        <button type="button" className="rbtn" onClick={close} aria-label="Back to library">
          ← Library
        </button>
        <div className="reader-title">
          <span lang={book && isTamil(book.title) ? "ta" : undefined}>{book?.title ?? "Opening…"}</span>
          {loc?.label && <span className="reader-sub">{loc.label}</span>}
        </div>
        {kind === "pdf" && (
          <div className="rgroup" role="group" aria-label="Zoom">
            <button type="button" className="rbtn" aria-label="Zoom out" onClick={() => setZoom((z) => Math.max(0.25, (typeof z === "number" ? z : 1) - 0.25))}>
              −
            </button>
            <button type="button" className="rbtn" aria-label="Zoom in" onClick={() => setZoom((z) => Math.min(5, (typeof z === "number" ? z : 1) + 0.25))}>
              +
            </button>
            <button type="button" className="rbtn" aria-pressed={zoom === "width"} onClick={() => setZoom("width")}>
              Fit width
            </button>
            <button type="button" className="rbtn" aria-pressed={zoom === "page"} onClick={() => setZoom("page")}>
              Fit page
            </button>
            <PageJump pages={pdfPages} onJump={(p) => viewer.current?.goTo(`page:${p}`)} />
          </div>
        )}
        {kind === "comic" && (
          <div className="rgroup" role="group" aria-label="Comic layout">
            <button type="button" className="rbtn" aria-pressed={comic.spread === "double"} onClick={() => setComicMode({ spread: comic.spread === "double" ? "single" : "double" })}>
              Two pages
            </button>
            <button type="button" className="rbtn" aria-pressed={comic.rtl} onClick={() => setComicMode({ rtl: !comic.rtl })}>
              Right to left
            </button>
            <button type="button" className="rbtn" aria-pressed={comic.fit === "width"} onClick={() => setComicMode({ fit: comic.fit === "width" ? "height" : "width" })}>
              Fit width
            </button>
            {book?.pages ? <PageJump pages={book.pages} onJump={(p) => viewer.current?.goTo(`page:${p}`)} /> : null}
          </div>
        )}
        {toc.length > 0 && (
          <button type="button" className="rbtn" aria-pressed={panel === "toc"} onClick={() => setPanel(panel === "toc" ? null : "toc")}>
            Contents
          </button>
        )}
        <button type="button" className="rbtn" aria-pressed={panel === "settings"} onClick={() => setPanel(panel === "settings" ? null : "settings")} aria-label="Reading settings">
          Aa
        </button>
      </header>

      {legacy && (
        <div className="reader-note">This PDF uses an old Tamil font, so searching inside it is limited.</div>
      )}

      <div className="reader-body">
        {error && <div className="reader-error">{error}</div>}
        {book && !error && kind === "ebook" && (
          <EbookReader ref={viewer} book={book} settings={settings} onLocation={setLoc} onToc={setToc} onError={setError} onKey={onKey} />
        )}
        {book && !error && kind === "pdf" && (
          <PdfReader ref={viewer} book={book} settings={settings} zoom={zoom} onPages={setPdfPages} onLocation={setLoc} onToc={setToc} onError={setError} />
        )}
        {book && !error && kind === "comic" && <ComicReader ref={viewer} book={book} mode={comic} onLocation={setLoc} />}
        {kind !== "pdf" && kind !== null && !error && (
          <>
            {/* Click the left or right edge to turn the page (swapped for right-to-left comics). */}
            <button type="button" className="turn turn-left" tabIndex={-1} aria-label={rtlComic ? "Next page" : "Previous page"} onClick={() => (rtlComic ? viewer.current?.next() : viewer.current?.prev())} />
            <button type="button" className="turn turn-right" tabIndex={-1} aria-label={rtlComic ? "Previous page" : "Next page"} onClick={() => (rtlComic ? viewer.current?.prev() : viewer.current?.next())} />
          </>
        )}

        {panel === "toc" && (
          <aside className="reader-panel" aria-label="Contents">
            <h2>Contents</h2>
            <ol className="toc">
              {toc.map((t, i) => (
                <li key={i} style={{ paddingLeft: t.depth * 14 }}>
                  <button
                    type="button"
                    onClick={() => {
                      viewer.current?.goTo(t.target);
                      setPanel(null);
                    }}
                  >
                    {t.label}
                  </button>
                </li>
              ))}
            </ol>
          </aside>
        )}
        {panel === "settings" && (
          <SettingsPanel
            kind={kind}
            settings={settings}
            hasOwn={own != null}
            onChange={saveSettings}
            onResetOwn={() => {
              setOwn(null);
              readerApi.setSettings(itemId, null).catch(() => {});
            }}
          />
        )}
      </div>

      <footer className="reader-foot">
        <input
          type="range"
          min={0}
          max={1000}
          value={loc?.percent != null ? Math.round(loc.percent * 1000) : 0}
          aria-label="Position in book"
          onChange={(e) => viewer.current?.goToFraction?.(Number(e.target.value) / 1000)}
        />
        <span className="reader-pct">{pct != null ? `${pct}%` : ""}</span>
      </footer>
    </div>
  );
}

const settingsAsStored = (s: Resolved): ReaderSettings => ({ ...s });

function PageJump({ pages, onJump }: { pages: number; onJump: (p: number) => void }) {
  const [v, setV] = useState("");
  return (
    <form
      className="page-jump"
      onSubmit={(e) => {
        e.preventDefault();
        const n = parseInt(v, 10);
        if (n >= 1 && n <= pages) onJump(n);
        setV("");
      }}
    >
      <input value={v} onChange={(e) => setV(e.target.value.replace(/\D/g, ""))} placeholder="Page" aria-label={`Go to page (1 to ${pages})`} inputMode="numeric" />
      <span>/ {pages}</span>
    </form>
  );
}

function SettingsPanel({
  kind,
  settings: s,
  hasOwn,
  onChange,
  onResetOwn,
}: {
  kind: string | null;
  settings: Resolved;
  hasOwn: boolean;
  onChange: (p: Partial<ReaderSettings>, onlyThisBook: boolean) => void;
  onResetOwn: () => void;
}) {
  const [onlyThis, setOnlyThis] = useState(hasOwn);
  const set = (p: Partial<ReaderSettings>) => onChange(p, onlyThis);
  const seg = <T extends string>(value: T, options: [T, string][], f: (v: T) => void, label: string) => (
    <div className="seg" role="group" aria-label={label}>
      {options.map(([v, t]) => (
        <button key={v} type="button" aria-pressed={value === v} onClick={() => f(v)}>
          {t}
        </button>
      ))}
    </div>
  );
  return (
    <aside className="reader-panel" aria-label="Reading settings">
      <h2>Reading settings</h2>
      <label className="rfield">
        Theme
        {seg(s.theme, [["light", "Light"], ["sepia", "Sepia"], ["dark", "Dark"], ["app", "Match app"]], (theme) => set({ theme }), "Theme")}
      </label>
      {kind === "ebook" && (
        <>
          <label className="rfield">
            Font
            <select className="select" value={s.font} onChange={(e) => set({ font: e.target.value })}>
              {FONTS.map(([v, t]) => (
                <option key={v} value={v}>
                  {t}
                </option>
              ))}
            </select>
          </label>
          <label className="rfield">
            Text size · {s.size}%
            <input type="range" min={70} max={220} step={10} value={s.size} onChange={(e) => set({ size: Number(e.target.value) })} />
          </label>
          <label className="rfield">
            Line spacing · {s.lineHeight.toFixed(1)}
            <input type="range" min={1} max={2.4} step={0.1} value={s.lineHeight} onChange={(e) => set({ lineHeight: Number(e.target.value) })} />
          </label>
          <label className="rfield">
            Margins · {s.margin}%
            <input type="range" min={0} max={20} step={1} value={s.margin} onChange={(e) => set({ margin: Number(e.target.value) })} />
          </label>
          <label className="rfield">
            Pages
            {seg(s.layout, [["single", "One page"], ["double", "Two pages"]], (layout) => set({ layout }), "Pages")}
          </label>
        </>
      )}
      <label className="rcheck">
        <input type="checkbox" checked={onlyThis} onChange={(e) => setOnlyThis(e.target.checked)} />
        Changes apply to this book only
      </label>
      {hasOwn && (
        <button type="button" className="btn btn-sm" onClick={onResetOwn}>
          Use my usual settings for this book
        </button>
      )}
    </aside>
  );
}
