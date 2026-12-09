import { useCallback, useEffect, useRef, useState } from "react";
import { readerApi, resolve, themeColors, FONTS, type OpenBook, type ReaderSettings, type Resolved } from "../../lib/reader";
import { isTamil } from "../Cover";
import { EbookReader } from "./EbookReader";
import { PdfReader, type Zoom } from "./PdfReader";
import { ComicReader, type ComicMode } from "./ComicReader";
import type { Location, ReaderHandle, Selection, TocEntry } from "./types";
import { COLORS, colorHex, notesApi, type Note } from "../../lib/notes";
import { linksApi, type ListenWith, type Paired } from "../../lib/links";
import { chapterAt, formatTime, onPause, openAudiobook, pause, playerState, seek } from "../../lib/player";
import { Player } from "../Player";

/** startAt: open at this place instead of the saved position (a note's locator). */
type Props = { itemId: number; startAt?: string | null; listen?: ListenWith | null; dataDir?: string; onClose: () => void };

const COMIC_KEY = "comicMode";
const loadComicMode = (): ComicMode => {
  try {
    return { spread: "single", rtl: false, fit: "height", ...JSON.parse(localStorage.getItem(COMIC_KEY) ?? "{}") };
  } catch {
    return { spread: "single", rtl: false, fit: "height" };
  }
};

/** Full-window reader. The library stays mounted underneath, so closing is instant. */
export function ReaderView({ itemId, startAt, listen, dataDir, onClose }: Props) {
  const [book, setBook] = useState<OpenBook | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [loc, setLoc] = useState<Location | null>(null);
  const [toc, setToc] = useState<TocEntry[]>([]);
  const [panel, setPanel] = useState<"toc" | "notes" | "pairs" | null>(null);
  const [pairs, setPairs] = useState<Paired[]>([]);
  const [toast, setToast] = useState<string | null>(null);
  const [pairName, setPairName] = useState("");
  const [notes, setNotes] = useState<Note[]>([]);
  const [selection, setSelection] = useState<Selection | null>(null);
  const [editing, setEditing] = useState<number | null>(null);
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
    (async () => {
      // Read and listen resumes both at the last paired bookmark.
      const paired = listen ? await linksApi.listPaired(listen.linkId).catch(() => [] as Paired[]) : [];
      if (!alive) return;
      setPairs(paired);
      const last = paired[0];
      const b = await readerApi.open(itemId);
      if (!alive) return;
      started.current.from = b.locator;
      const at = startAt ?? last?.ebookLocator ?? null;
      setBook(at ? { ...b, locator: at } : b);
      if (listen) {
        await openAudiobook(listen.audioItemId, last ? String(last.audioSeconds) : undefined, false);
      }
    })().catch((e) => alive && setError(String(e)));
    notesApi.list(itemId).then((n) => alive && setNotes(n)).catch(() => {});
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

  // Every pause saves a paired bookmark: audio time plus where the reader is.
  const savePair = useCallback(
    async (kind: "auto" | "manual", name: string | null = null) => {
      const l = lastLoc.current;
      const p = playerState();
      if (!listen || !l || !p.book || p.book.itemId !== listen.audioItemId) return;
      const ch = chapterAt(p.book, p.time);
      const label = [l.label, l.percent != null ? `${Math.round(l.percent * 100)}%` : null].filter(Boolean).join(" · ") || null;
      try {
        const id = await linksApi.addPaired({
          linkId: listen.linkId,
          audioSeconds: Math.round(p.time * 10) / 10,
          audioChapter: ch >= 0 ? p.book.chapters[ch].title : null,
          ebookLocator: l.locator,
          ebookLabel: label,
          name,
          kind,
        });
        if (id) {
          setPairs(await linksApi.listPaired(listen.linkId));
          setToast(kind === "auto" ? "Bookmark saved" : "Paired bookmark added");
        }
      } catch (e) {
        setError(String(e));
      }
    },
    [listen],
  );
  useEffect(() => (listen ? onPause(() => void savePair("auto")) : undefined), [listen, savePair]);
  useEffect(() => {
    if (!toast) return;
    const t = setTimeout(() => setToast(null), 1800);
    return () => clearTimeout(t);
  }, [toast]);

  const close = useCallback(() => {
    if (listen && playerState().playing) pause(); // saves the pair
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
  }, [itemId, onClose, listen]);

  const onKey = useCallback(
    (e: KeyboardEvent) => {
      if ((e.target as HTMLElement)?.closest?.("input, select, textarea")) return;
      const rtl = book && ["cbz", "cbr"].includes(book.format) && comic.rtl;
      const fwd = rtl ? "ArrowLeft" : "ArrowRight";
      const back = rtl ? "ArrowRight" : "ArrowLeft";
      if (e.key === "Escape") {
        if (selection) setSelection(null);
        else if (panel) setPanel(null);
        else close();
      } else if (e.key === fwd || e.key === "PageDown" || (e.key === " " && !e.shiftKey)) {
        e.preventDefault();
        viewer.current?.next();
      } else if (e.key === back || e.key === "PageUp" || (e.key === " " && e.shiftKey)) {
        e.preventDefault();
        viewer.current?.prev();
      }
    },
    [book, comic.rtl, panel, close, selection],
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

  const highlights = notes.filter((n) => n.kind === "highlight");
  const bookmarkHere = loc ? notes.find((n) => n.kind === "bookmark" && n.locator === loc.locator) : undefined;
  const toggleBookmark = async () => {
    if (!loc) return;
    try {
      if (bookmarkHere) {
        await notesApi.remove(bookmarkHere.id);
        setNotes((ns) => ns.filter((n) => n.id !== bookmarkHere.id));
      } else {
        const n = await notesApi.add({ itemId, kind: "bookmark", locator: loc.locator, label: loc.label, quote: null, percent: loc.percent });
        setNotes((ns) => sortNotes([...ns, n]));
      }
    } catch (e) {
      setError(String(e));
    }
  };
  const highlight = async (color: string, withNote: boolean) => {
    const sel = selection;
    if (!sel) return;
    setSelection(null);
    sel.clear();
    const same = notes.find((n) => n.kind === "highlight" && n.locator === sel.locator);
    if (same) {
      updateNote(same.id, { color });
      if (withNote) {
        setPanel("notes");
        setEditing(same.id);
      }
      return;
    }
    try {
      const n = await notesApi.add({ itemId, kind: "highlight", locator: sel.locator, label: loc?.label ?? null, quote: sel.text, percent: loc?.percent ?? null, color });
      setNotes((ns) => sortNotes([...ns, n]));
      if (withNote) {
        setPanel("notes");
        setEditing(n.id);
      }
    } catch (e) {
      setError(String(e));
    }
  };
  const updateNote = (id: number, patch: { note?: string | null; color?: string }) => {
    const cur = notes.find((n) => n.id === id);
    if (!cur) return;
    const next = { ...cur, ...patch };
    setNotes((ns) => ns.map((n) => (n.id === id ? next : n)));
    notesApi.update(id, next.note, next.color).catch((e) => setError(String(e)));
  };
  const removeNote = (id: number) => {
    setNotes((ns) => ns.filter((n) => n.id !== id));
    notesApi.remove(id).catch((e) => setError(String(e)));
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
        <HeaderSettings
          kind={kind}
          settings={settings}
          hasOwn={own != null}
          onChange={saveSettings}
          onResetOwn={() => {
            setOwn(null);
            readerApi.setSettings(itemId, null).catch(() => {});
          }}
        />
        <button type="button" className="rbtn" aria-pressed={!!bookmarkHere} onClick={toggleBookmark} disabled={!loc} aria-label={bookmarkHere ? "Remove bookmark" : "Bookmark this page"}>
          <svg width="14" height="16" viewBox="0 0 14 18" aria-hidden="true">
            <path d="M1 1h12v16l-6-4-6 4z" fill={bookmarkHere ? "currentColor" : "none"} stroke="currentColor" strokeWidth="1.6" strokeLinejoin="round" />
          </svg>
        </button>
        {listen && (
          <button type="button" className="rbtn" aria-pressed={panel === "pairs"} onClick={() => setPanel(panel === "pairs" ? null : "pairs")}>
            Pairs{pairs.length ? ` · ${pairs.length}` : ""}
          </button>
        )}
        <button type="button" className="rbtn" aria-pressed={panel === "notes"} onClick={() => setPanel(panel === "notes" ? null : "notes")}>
          Notes{notes.length ? ` · ${notes.length}` : ""}
        </button>
        {toc.length > 0 && (
          <button type="button" className="rbtn" aria-pressed={panel === "toc"} onClick={() => setPanel(panel === "toc" ? null : "toc")}>
            Contents
          </button>
        )}
      </header>

      {legacy && (
        <div className="reader-note">This PDF uses an old Tamil font, so searching inside it is limited.</div>
      )}

      <div className="reader-body">
        {error && <div className="reader-error">{error}</div>}
        {book && !error && kind === "ebook" && (
          <EbookReader
            ref={viewer}
            book={book}
            settings={settings}
            onLocation={setLoc}
            onToc={setToc}
            onError={setError}
            onKey={onKey}
            highlights={highlights}
            onSelect={setSelection}
            onShowNote={(locator) => {
              const n = notes.find((x) => x.locator === locator);
              if (n) {
                setPanel("notes");
                setEditing(n.id);
              }
            }}
          />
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

        {selection && kind === "ebook" && (
          <div className="sel-pop" style={{ left: selection.x, top: Math.max(8, selection.y - 52) }} role="toolbar" aria-label="Highlight selection">
            {COLORS.map(([name, hex, label]) => (
              <button key={name} type="button" className="swatch" style={{ background: hex }} aria-label={`Highlight ${label.toLowerCase()}`} onClick={() => highlight(name, false)} />
            ))}
            <button type="button" className="rbtn" onClick={() => highlight("yellow", true)}>
              Add note
            </button>
            <button
              type="button"
              className="rbtn"
              onClick={() => {
                navigator.clipboard.writeText(selection.text).catch(() => {});
                setSelection(null);
              }}
            >
              Copy
            </button>
          </div>
        )}

        {panel === "notes" && (
          <aside className="reader-panel" aria-label="Notes and bookmarks">
            <h2>Notes and bookmarks</h2>
            {notes.length === 0 && (
              <p className="reader-hint">
                {kind === "ebook" ? "Select text to highlight it, or use the bookmark button to mark this page." : "Use the bookmark button to mark this page."}
              </p>
            )}
            <ol className="note-list">
              {notes.map((n) => (
                <li key={n.id} className="note-item" style={{ borderLeftColor: n.kind === "highlight" ? colorHex(n.color) : "transparent" }}>
                  <button
                    type="button"
                    className="note-go"
                    onClick={() => {
                      viewer.current?.goTo(n.locator);
                    }}
                  >
                    {n.kind === "bookmark" ? <strong>Bookmark</strong> : <span className="note-quote">{n.quote}</span>}
                    <span className="note-where">{[n.label, n.percent != null ? `${Math.round(n.percent * 100)}%` : null].filter(Boolean).join(" · ")}</span>
                  </button>
                  {editing === n.id ? (
                    <NoteEditor
                      note={n}
                      onSave={(text, color) => {
                        updateNote(n.id, { note: text, color });
                        setEditing(null);
                      }}
                      onCancel={() => setEditing(null)}
                    />
                  ) : (
                    <>
                      {n.note && <p className="note-text">{n.note}</p>}
                      <div className="note-actions">
                        <button type="button" className="linkbtn" onClick={() => setEditing(n.id)}>
                          {n.note ? "Edit note" : "Add note"}
                        </button>
                        <button type="button" className="linkbtn" onClick={() => removeNote(n.id)}>
                          Delete
                        </button>
                      </div>
                    </>
                  )}
                </li>
              ))}
            </ol>
          </aside>
        )}
        {panel === "pairs" && listen && (
          <aside className="reader-panel" aria-label="Paired bookmarks">
            <h2>Paired bookmarks</h2>
            <p className="reader-hint">Saved on every pause with {listen.audioTitle}. Click one to jump the book and the audio together.</p>
            <form
              className="pair-add"
              onSubmit={(e) => {
                e.preventDefault();
                savePair("manual", pairName.trim() || null).then(() => setPairName(""));
              }}
            >
              <input className="input" value={pairName} onChange={(e) => setPairName(e.target.value)} placeholder="Name (optional)" aria-label="Bookmark name" />
              <button type="submit" className="btn btn-primary btn-sm">
                Add here
              </button>
            </form>
            <ol className="note-list">
              {pairs.map((p) => (
                <li key={p.id} className="note-item" style={{ borderLeftColor: p.kind === "manual" ? "var(--accentText)" : "transparent" }}>
                  <button
                    type="button"
                    className="note-go"
                    onClick={() => {
                      viewer.current?.goTo(p.ebookLocator);
                      seek(p.audioSeconds);
                    }}
                  >
                    {p.name && <strong>{p.name}</strong>}
                    <span className="note-quote">
                      {[p.audioChapter, formatTime(p.audioSeconds)].filter(Boolean).join(" · ")} ↔ {p.ebookLabel ?? "this page"}
                    </span>
                    <span className="note-where">
                      {p.kind === "auto" ? "On pause" : "Added by you"} · {new Date(p.createdAt * 1000).toLocaleString("en-IN", { dateStyle: "medium", timeStyle: "short" })}
                    </span>
                  </button>
                  <div className="note-actions">
                    <button
                      type="button"
                      className="linkbtn"
                      onClick={() => {
                        setPairs((ps) => ps.filter((x) => x.id !== p.id));
                        linksApi.removePaired(p.id).catch((e) => setError(String(e)));
                      }}
                    >
                      Delete
                    </button>
                  </div>
                </li>
              ))}
            </ol>
          </aside>
        )}
        {toast && <div className="reader-toast" role="status">{toast}</div>}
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
      </div>

      {listen && <Player dataDir={dataDir} inReader />}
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

const sortNotes = (ns: Note[]) => [...ns].sort((a, b) => (a.percent ?? 2) - (b.percent ?? 2) || a.createdAt - b.createdAt);

export function NoteEditor({ note, onSave, onCancel }: { note: Note; onSave: (text: string | null, color: string) => void; onCancel: () => void }) {
  const [text, setText] = useState(note.note ?? "");
  const [color, setColor] = useState(note.color);
  return (
    <form
      className="note-editor"
      onSubmit={(e) => {
        e.preventDefault();
        onSave(text.trim() || null, color);
      }}
    >
      <textarea autoFocus value={text} onChange={(e) => setText(e.target.value)} rows={3} placeholder="Your note" aria-label="Note" />
      <div className="note-actions">
        {note.kind === "highlight" &&
          COLORS.map(([name, hex, label]) => (
            <button key={name} type="button" className="swatch sm" style={{ background: hex }} aria-pressed={color === name} aria-label={label} onClick={() => setColor(name)} />
          ))}
        <span style={{ flex: 1 }} />
        <button type="button" className="linkbtn" onClick={onCancel}>
          Cancel
        </button>
        <button type="submit" className="btn btn-primary btn-sm">
          Save
        </button>
      </div>
    </form>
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

/** Reading settings in a bar under the title, always in reach. */
function HeaderSettings({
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
  useEffect(() => setOnlyThis(hasOwn), [hasOwn]);
  const set = (p: Partial<ReaderSettings>) => onChange(p, onlyThis);
  const clamp = (v: number, lo: number, hi: number) => Math.min(hi, Math.max(lo, v));
  return (
    <div className="rsettings" role="group" aria-label="Reading settings">
      <label className="rinline">
        Theme
        <select className="rselect" value={s.theme} onChange={(e) => set({ theme: e.target.value as Resolved["theme"] })}>
          <option value="light">Light</option>
          <option value="sepia">Sepia</option>
          <option value="dark">Dark</option>
          <option value="app">Match app</option>
        </select>
      </label>
      {kind === "ebook" && (
        <>
          <label className="rinline">
            Font
            <select className="rselect" value={s.font} onChange={(e) => set({ font: e.target.value })}>
              {FONTS.map(([v, t]) => (
                <option key={v} value={v}>
                  {t}
                </option>
              ))}
            </select>
          </label>
          <span className="rinline" role="group" aria-label="Text size">
            <button type="button" className="rbtn" onClick={() => set({ size: clamp(s.size - 10, 70, 220) })} aria-label="Smaller text" disabled={s.size <= 70}>
              A−
            </button>
            <span className="rvalue">{s.size}%</span>
            <button type="button" className="rbtn" onClick={() => set({ size: clamp(s.size + 10, 70, 220) })} aria-label="Larger text" disabled={s.size >= 220}>
              A+
            </button>
          </span>
          <label className="rinline">
            Spacing
            <select className="rselect" value={s.lineHeight.toFixed(1)} onChange={(e) => set({ lineHeight: Number(e.target.value) })}>
              {[1.0, 1.2, 1.4, 1.6, 1.8, 2.0, 2.2, 2.4].map((v) => (
                <option key={v} value={v.toFixed(1)}>
                  {v.toFixed(1)}
                </option>
              ))}
            </select>
          </label>
          <label className="rinline">
            Margins
            <select className="rselect" value={String(s.margin)} onChange={(e) => set({ margin: Number(e.target.value) })}>
              {[...new Set([0, 2, 4, 6, 8, 10, 14, 20, s.margin])].sort((a, b) => a - b).map((v) => (
                <option key={v} value={String(v)}>
                  {v}%
                </option>
              ))}
            </select>
          </label>
          <button type="button" className="rbtn" aria-pressed={s.layout === "double"} onClick={() => set({ layout: s.layout === "double" ? "single" : "double" })}>
            Two pages
          </button>
        </>
      )}
      <label className="rinline rcheck-inline">
        <input type="checkbox" checked={onlyThis} onChange={(e) => setOnlyThis(e.target.checked)} />
        This book only
      </label>
      {hasOwn && (
        <button type="button" className="rbtn" onClick={onResetOwn} title="Use my usual settings for this book">
          Use usual settings
        </button>
      )}
    </div>
  );
}

