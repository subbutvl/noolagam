import { useEffect, useState } from "react";
import { coverUrl } from "../lib/api";
import {
  chapterAt,
  formatTime,
  nextChapter,
  seek,
  setExpanded,
  setMediaArtwork,
  setSleep,
  setSpeed,
  skip,
  stop,
  toggle,
  usePlayer,
  SPEEDS,
  type Sleep,
} from "../lib/player";
import { isTamil } from "./Cover";
import { notesApi } from "../lib/notes";

const Icon = ({ d, label }: { d: string; label: string }) => (
  <svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-label={label} role="img">
    <path d={d} />
  </svg>
);
const PLAY = "M7 4l13 8-13 8z";
const PAUSE = "M7 4h3v16H7zM14 4h3v16h-3z";

function SkipBtn({ secs }: { secs: number }) {
  return (
    <button type="button" className="pbtn pskip" onClick={() => skip(secs)} aria-label={secs < 0 ? `Back ${-secs} seconds` : `Forward ${secs} seconds`}>
      {secs < 0 ? `−${-secs}` : `+${secs}`}
    </button>
  );
}

function PlayBtn({ big }: { big?: boolean }) {
  const p = usePlayer();
  return (
    <button type="button" className={`pbtn pplay${big ? " big" : ""}`} onClick={toggle} disabled={p.loading} aria-label={p.playing ? "Pause" : "Play"}>
      <svg width={big ? 26 : 18} height={big ? 26 : 18} viewBox="0 0 24 24" fill="currentColor" aria-hidden="true">
        <path d={p.playing ? PAUSE : PLAY} />
      </svg>
    </button>
  );
}

function sleepLabel(s: Sleep, now: number): string {
  if (s.kind === "minutes") return `Sleep in ${Math.max(1, Math.ceil((s.until - now) / 60000))} min`;
  if (s.kind === "chapter") return "Sleep at end of chapter";
  return "Sleep timer";
}

/** Docked bar at the bottom of the window, plus the expanded player. */
export function Player({ dataDir, inReader = false }: { dataDir: string | undefined; inReader?: boolean }) {
  const p = usePlayer();
  const [now, setNow] = useState(Date.now());
  const [marked, setMarked] = useState(false);
  const b = p.book;
  const cover = b ? coverUrl(dataDir, b.cover) : null;
  useEffect(() => setMediaArtwork(cover), [cover]);
  // Escape leaves the big player, like the reader.
  useEffect(() => {
    if (!p.expanded || inReader) return;
    const k = (e: KeyboardEvent) => e.key === "Escape" && setExpanded(false);
    window.addEventListener("keydown", k);
    return () => window.removeEventListener("keydown", k);
  }, [p.expanded, inReader]);
  useEffect(() => {
    if (p.sleep.kind !== "minutes") return;
    const t = setInterval(() => setNow(Date.now()), 15000);
    return () => clearInterval(t);
  }, [p.sleep]);

  if (!b && !p.loading && !p.error) return null;
  const ch = chapterAt(b, p.time);
  const chapter = b && ch >= 0 ? b.chapters[ch] : null;
  const chapterEnd = b && ch >= 0 ? (b.chapters[ch + 1]?.start ?? b.total) : 0;
  const total = b?.total ?? 0;

  const sleepSelect = (
    <select
      className="select"
      aria-label="Sleep timer"
      value={p.sleep.kind === "minutes" ? "set" : p.sleep.kind}
      onChange={(e) => {
        const v = e.target.value;
        if (v === "off") setSleep({ kind: "off" });
        else if (v === "chapter") setSleep({ kind: "chapter" });
        else if (v !== "set") setSleep({ kind: "minutes", until: Date.now() + Number(v) * 60000 });
        setNow(Date.now());
      }}
    >
      <option value="off">Sleep timer: off</option>
      {p.sleep.kind === "minutes" && <option value="set">{sleepLabel(p.sleep, now)}</option>}
      {[10, 15, 30, 45, 60, 90].map((m) => (
        <option key={m} value={m}>
          Stop after {m} min
        </option>
      ))}
      {b && b.chapters.length > 0 && <option value="chapter">Stop at end of chapter</option>}
    </select>
  );

  return (
    <>
      <div className={`player-bar${inReader ? " in-reader" : ""}`} role="region" aria-label="Audiobook player">
        <button type="button" className="player-book" onClick={() => !inReader && setExpanded(!p.expanded)} aria-expanded={inReader ? undefined : p.expanded}>
          <span className="player-thumb" style={cover ? { backgroundImage: `url("${cover}")` } : undefined} />
          <span className="player-text">
            <span className="player-title" lang={b && isTamil(b.title) ? "ta" : undefined}>
              {p.error ?? b?.title ?? "Opening…"}
            </span>
            <span className="player-sub">{chapter?.title ?? b?.authors ?? ""}</span>
          </span>
        </button>
        <div className="player-controls">
          {inReader && (
            <button type="button" className="pbtn" onClick={() => nextChapter(-1)} aria-label="Previous chapter">
              <Icon d="M19 20L9 12l10-8zM5 4v16" label="Previous chapter" />
            </button>
          )}
          <SkipBtn secs={-15} />
          <PlayBtn />
          <SkipBtn secs={30} />
          {inReader && (
            <button type="button" className="pbtn" onClick={() => nextChapter(1)} aria-label="Next chapter">
              <Icon d="M5 4l10 8-10 8zM19 4v16" label="Next chapter" />
            </button>
          )}
        </div>
        <div className="player-progress">
          <span>{formatTime(p.time)}</span>
          <input
            type="range"
            min={0}
            max={Math.max(1, Math.floor(total))}
            value={Math.floor(p.time)}
            onChange={(e) => seek(Number(e.target.value))}
            aria-label="Position in audiobook"
          />
          <span>−{formatTime(total - p.time)}</span>
        </div>
        <select className="select speed" value={p.speed} onChange={(e) => setSpeed(Number(e.target.value))} aria-label="Speed">
          {SPEEDS.map((s) => (
            <option key={s} value={s}>
              {s}×
            </option>
          ))}
        </select>
        {inReader ? sleepSelect : p.sleep.kind !== "off" && <span className="pill on">{sleepLabel(p.sleep, now)}</span>}
        {!inReader && (
          <button type="button" className="pbtn" onClick={stop} aria-label="Close player">
            <Icon d="M6 6l12 12M18 6L6 18" label="Close" />
          </button>
        )}
      </div>

      {p.expanded && b && !inReader && (
        <div className="player-panel" role="dialog" aria-label={`Now playing: ${b.title}`}>
          <button type="button" className="btn btn-ghost btn-sm player-back" onClick={() => setExpanded(false)} aria-label="Back to library">
            ← Library
          </button>
          <div className="player-main">
            <div className="player-cover" style={cover ? { backgroundImage: `url("${cover}")` } : undefined} />
            <h2 lang={isTamil(b.title) ? "ta" : undefined}>{b.title}</h2>
            {b.authors && <div className="muted">{b.authors}</div>}
            {b.narrators && <div className="muted">Narrated by {b.narrators}</div>}
            {chapter && (
              <div className="player-chapter">
                {chapter.title} · {formatTime(chapterEnd - p.time)} left in chapter
              </div>
            )}
            <div className="player-big-controls">
              <button type="button" className="pbtn" onClick={() => nextChapter(-1)} aria-label="Previous chapter">
                <Icon d="M19 20L9 12l10-8zM5 4v16" label="Previous chapter" />
              </button>
              <SkipBtn secs={-30} />
              <SkipBtn secs={-15} />
              <PlayBtn big />
              <SkipBtn secs={15} />
              <SkipBtn secs={30} />
              <button type="button" className="pbtn" onClick={() => nextChapter(1)} aria-label="Next chapter">
                <Icon d="M5 4l10 8-10 8zM19 4v16" label="Next chapter" />
              </button>
            </div>
            <div className="player-options">
              <label className="field-label">
                Speed
                <select className="select" value={p.speed} onChange={(e) => setSpeed(Number(e.target.value))}>
                  {SPEEDS.map((s) => (
                    <option key={s} value={s}>
                      {s}×
                    </option>
                  ))}
                </select>
              </label>
              {sleepSelect}
            </div>
            <div className="player-options">
              <button
                type="button"
                className="btn btn-sm"
                onClick={() => {
                  notesApi
                    .add({ itemId: b.itemId, kind: "bookmark", locator: p.time.toFixed(1), label: chapter?.title ?? null, quote: null, percent: total ? p.time / total : null })
                    .then(() => {
                      setMarked(true);
                      setTimeout(() => setMarked(false), 2000);
                      window.dispatchEvent(new Event("notes-changed"));
                    })
                    .catch(() => {});
                }}
              >
                {marked ? "Bookmarked" : `Bookmark ${formatTime(p.time)}`}
              </button>
              <button type="button" className="btn btn-ghost btn-sm" onClick={() => setExpanded(false)}>
                Hide
              </button>
            </div>
          </div>
          {b.chapters.length > 0 && (
            <ol className="chapters" aria-label="Chapters">
              {b.chapters.map((c, i) => (
                <li key={i}>
                  <button type="button" aria-current={i === ch ? "true" : undefined} onClick={() => seek(c.start)}>
                    <span className="ch-title">{c.title}</span>
                    <span className="ch-time">{formatTime(c.start)}</span>
                  </button>
                </li>
              ))}
            </ol>
          )}
        </div>
      )}
    </>
  );
}
