// The audiobook player. One <audio> element for the whole app, so listening
// carries on while Subbu browses the library or reads.
import { useSyncExternalStore } from "react";
import { invoke } from "@tauri-apps/api/core";
import { fileUrl, readerApi } from "./reader";

export type Track = { fileId: number; name: string; duration: number; offset: number };
export type Chapter = { title: string; start: number };
export type Audiobook = {
  itemId: number;
  title: string;
  authors: string;
  narrators: string;
  cover: string | null;
  tracks: Track[];
  chapters: Chapter[];
  total: number;
  locator: string | null;
};

export type Sleep = { kind: "off" } | { kind: "minutes"; until: number } | { kind: "chapter" };

export type PlayerState = {
  book: Audiobook | null;
  track: number;
  /** Seconds from the start of the book. */
  time: number;
  playing: boolean;
  loading: boolean;
  speed: number;
  sleep: Sleep;
  error: string | null;
  expanded: boolean;
};

export const SPEEDS = [0.75, 0.9, 1, 1.1, 1.25, 1.5, 1.75, 2];

let state: PlayerState = {
  book: null,
  track: 0,
  time: 0,
  playing: false,
  loading: false,
  speed: Number(localStorage.getItem("playerSpeed")) || 1,
  sleep: { kind: "off" },
  error: null,
  expanded: false,
};
const listeners = new Set<() => void>();
const set = (patch: Partial<PlayerState>) => {
  state = { ...state, ...patch };
  listeners.forEach((l) => l());
};
const subscribe = (l: () => void) => {
  listeners.add(l);
  return () => listeners.delete(l);
};
export const usePlayer = () => useSyncExternalStore(subscribe, () => state);
export const playerState = () => state;

const audio = new Audio();
audio.preload = "auto";

/** Session bookkeeping: one row per stretch of listening. */
let session: { at: number; from: number } | null = null;
let lastSaved = 0;

function save() {
  const b = state.book;
  if (!b) return;
  lastSaved = Date.now();
  readerApi.savePosition(b.itemId, state.time.toFixed(1), b.total ? state.time / b.total : null).catch(() => {});
}

function endSession() {
  const b = state.book;
  if (!b || !session) return;
  const seconds = Math.floor(Date.now() / 1000) - session.at;
  readerApi
    .logSession({ itemId: b.itemId, startedAt: session.at, seconds, fromLocator: session.from.toFixed(1), toLocator: state.time.toFixed(1), kind: "listen" })
    .catch(() => {});
  session = null;
}

function trackAt(t: number): number {
  const tracks = state.book?.tracks ?? [];
  for (let i = tracks.length - 1; i >= 0; i--) if (t >= tracks[i].offset) return i;
  return 0;
}

export function chapterAt(book: Audiobook | null, t: number): number {
  if (!book) return -1;
  let idx = -1;
  book.chapters.forEach((c, i) => {
    if (t + 0.25 >= c.start) idx = i;
  });
  return idx;
}

/** Jump to a point in the whole book, switching tracks if needed. */
export function seek(t: number) {
  const b = state.book;
  if (!b) return;
  t = Math.max(0, Math.min(t, Math.max(0, b.total - 0.5)));
  const i = trackAt(t);
  const within = t - b.tracks[i].offset;
  if (i !== state.track || !audio.src) {
    const wasPlaying = state.playing;
    set({ track: i, loading: true });
    audio.src = fileUrl(b.tracks[i].fileId);
    audio.playbackRate = state.speed;
    const onReady = () => {
      audio.removeEventListener("loadedmetadata", onReady);
      audio.currentTime = within;
      set({ loading: false });
      if (wasPlaying) audio.play().catch(() => {});
    };
    audio.addEventListener("loadedmetadata", onReady);
  } else {
    audio.currentTime = within;
  }
  set({ time: t });
}

/** expand: open the big player panel (not wanted inside Read and listen). */
export async function openAudiobook(itemId: number, startAt?: string, expand = true) {
  if (state.book?.itemId === itemId) {
    set({ expanded: expand });
    if (startAt != null) seek(Number(startAt) || 0);
    return;
  }
  stop();
  set({ loading: true, error: null, expanded: expand });
  try {
    const book = await invoke<Audiobook>("open_audiobook", { itemId });
    const start = Number(startAt ?? book.locator ?? 0) || 0;
    set({ book, track: -1, time: start, loading: false });
    audio.removeAttribute("src");
    seek(start);
    updateMediaSession();
  } catch (e) {
    set({ loading: false, error: String(e) });
  }
}

export function play() {
  if (!state.book) return;
  audio.playbackRate = state.speed;
  audio.play().catch((e) => set({ error: `Can't play: ${e}` }));
}

export function pause() {
  audio.pause();
}

export const toggle = () => (state.playing ? pause() : play());
export const skip = (secs: number) => seek(state.time + secs);

export function setSpeed(speed: number) {
  localStorage.setItem("playerSpeed", String(speed));
  audio.playbackRate = speed;
  set({ speed });
}

export function setSleep(s: Sleep) {
  set({ sleep: s });
}

export const setExpanded = (expanded: boolean) => set({ expanded });

/** Stop and close the player, saving the place. */
export function stop() {
  if (!state.book) return;
  audio.pause();
  pauseListeners.forEach((l) => l());
  save();
  endSession();
  audio.removeAttribute("src");
  audio.load();
  set({ book: null, playing: false, expanded: false, sleep: { kind: "off" }, error: null });
  if ("mediaSession" in navigator) navigator.mediaSession.metadata = null;
}

export function nextChapter(dir: 1 | -1) {
  const b = state.book;
  if (!b || b.chapters.length === 0) return skip(dir * 30);
  const i = chapterAt(b, state.time);
  // "Previous" goes to the start of this chapter first, like a CD player.
  if (dir === -1 && i >= 0 && state.time - b.chapters[i].start > 3) return seek(b.chapters[i].start);
  const j = Math.max(0, Math.min(b.chapters.length - 1, i + dir));
  seek(b.chapters[j].start);
}

// ---------- audio events ----------

audio.addEventListener("play", () => {
  session ??= { at: Math.floor(Date.now() / 1000), from: state.time };
  set({ playing: true });
  if ("mediaSession" in navigator) navigator.mediaSession.playbackState = "playing";
});
const pauseListeners = new Set<() => void>();
/** Called on every pause (button, tray, media keys, sleep timer). */
export function onPause(cb: () => void) {
  pauseListeners.add(cb);
  return () => {
    pauseListeners.delete(cb);
  };
}

audio.addEventListener("pause", () => {
  set({ playing: false });
  pauseListeners.forEach((l) => l());
  save();
  endSession();
  if ("mediaSession" in navigator) navigator.mediaSession.playbackState = "paused";
});
audio.addEventListener("timeupdate", () => {
  const b = state.book;
  if (!b || state.loading) return;
  const t = b.tracks[state.track]?.offset + audio.currentTime;
  if (!Number.isFinite(t)) return;
  const prevChapter = chapterAt(b, state.time);
  set({ time: t });
  // Sleep timer.
  const s = state.sleep;
  if (s.kind === "minutes" && Date.now() >= s.until) {
    set({ sleep: { kind: "off" } });
    pause();
  } else if (s.kind === "chapter" && chapterAt(b, t) !== prevChapter && prevChapter >= 0) {
    set({ sleep: { kind: "off" } });
    pause();
  }
  if (Date.now() - lastSaved > 30_000) save();
});
audio.addEventListener("ended", () => {
  const b = state.book;
  if (!b) return;
  if (state.track < b.tracks.length - 1) {
    const next = b.tracks[state.track + 1].offset;
    set({ playing: true });
    seek(next);
  } else {
    set({ time: b.total });
    save(); // marks the book finished
  }
});
audio.addEventListener("error", () => {
  if (state.book) set({ error: "This audio file couldn't be played. Is the drive plugged in?", loading: false, playing: false });
});
window.addEventListener("beforeunload", () => {
  save();
  endSession();
});

// ---------- Windows media keys and the media flyout ----------

function updateMediaSession() {
  const b = state.book;
  if (!b || !("mediaSession" in navigator)) return;
  navigator.mediaSession.metadata = new MediaMetadata({ title: b.title, artist: b.authors, album: b.narrators ? `Narrated by ${b.narrators}` : "" });
  const ms = navigator.mediaSession;
  ms.setActionHandler("play", play);
  ms.setActionHandler("pause", pause);
  ms.setActionHandler("seekbackward", () => skip(-15));
  ms.setActionHandler("seekforward", () => skip(30));
  ms.setActionHandler("previoustrack", () => nextChapter(-1));
  ms.setActionHandler("nexttrack", () => nextChapter(1));
  ms.setActionHandler("stop", stop);
}

export function setMediaArtwork(url: string | null) {
  if (!url || !("mediaSession" in navigator) || !navigator.mediaSession.metadata) return;
  navigator.mediaSession.metadata.artwork = [{ src: url, sizes: "300x300", type: "image/jpeg" }];
}

export function formatTime(secs: number): string {
  secs = Math.max(0, Math.floor(secs));
  const h = Math.floor(secs / 3600);
  const m = Math.floor((secs % 3600) / 60);
  const s = secs % 60;
  return h ? `${h}:${String(m).padStart(2, "0")}:${String(s).padStart(2, "0")}` : `${m}:${String(s).padStart(2, "0")}`;
}

// ---------- tray ----------

// Keep the tray menu and the close button in step with the player.
let lastTray = "";
subscribe(() => {
  const key = `${state.book?.title ?? ""}|${state.playing}`;
  if (key === lastTray) return;
  lastTray = key;
  invoke("set_now_playing", { title: state.book?.title ?? null, playing: state.playing }).catch(() => {});
});

import("@tauri-apps/api/event").then(({ listen }) =>
  listen<string>("tray-action", (e) => {
    switch (e.payload) {
      case "toggle":
        toggle();
        break;
      case "back15":
        skip(-15);
        break;
      case "fwd30":
        skip(30);
        break;
      case "quit":
        stop(); // saves the position and the session
        break;
    }
  }),
);
