# Noolagam (நூலகம்)

A fast, local desktop library for ebooks, comics and audiobooks. Noolagam scans
your folders and external drives and turns them into one searchable library.
Book files stay exactly where they are; Noolagam keeps its own SQLite database.

Windows first. Built with Tauri v2 (Rust core) and React, with small Python
utilities for heavy one-off jobs such as cover thumbnails.

- Product spec: [eBook Manager: Product Spec v0.1](https://claude.ai/artifact/7j235YgCgfGgDBgpjktVU6)
- UI mockups: [Noolagam screens](https://claude.ai/artifact/Rb19LAkDqz7HabLTzUdcKT)

## Status: phase 1 foundation

| Area | State |
| --- | --- |
| App shell: sidebar, top bar, virtualised cover grid, detail panel, settings | Done |
| Light, dark and Follow Windows theme; text size; grid density | Done |
| SQLite schema v1 (all spec tables, FTS5 trigram search for Tamil and English) | Done |
| Library folders: add, remove, nested folders merged, exclude patterns | Done |
| Scanner: background, cancel, rescan reads only changed files, sample fingerprint, moved files re-matched, missing marked not deleted | Done |
| External drives: drive found again after a letter change, offline drives keep their books | Done |
| Audiobook folders (one item per folder of MP3s, natural track order) | Done |
| Titles and authors guessed from filenames | Done |
| Real metadata from EPUB, PDF, AZW3 and audio tags; DRM and legacy Tamil badges | Next |
| Thumbnail utility (Python) | Written and tested; wiring into the app is next |
| Readers, groups, duplicates, linking, backup | Later phases |

## Requirements (Windows)

- [Rust](https://rustup.rs) stable with the MSVC toolchain
- Visual Studio Build Tools with "Desktop development with C++"
- [Node.js](https://nodejs.org) 20 or newer
- WebView2 (built into Windows 11)
- Python 3.11+ only for working on the utilities

## Develop

```powershell
npm install
npm run app:dev        # starts Vite and the Tauri window with hot reload
```

Tests:

```powershell
cd src-tauri; cargo test
```

```powershell
utilities\.venv\Scripts\python utilities\thumbnails\test_thumbs.py
```

## Build the Windows app

```powershell
npm run app:build
```

Outputs:

- `src-tauri\target\release\noolagam.exe` (runs as is)
- `src-tauri\target\release\bundle\nsis\Noolagam_0.1.0_x64-setup.exe` (installer)

## Where things live

| What | Where |
| --- | --- |
| Database | `%APPDATA%\app.noolagam.desktop\noolagam.db` |
| Covers | `%APPDATA%\app.noolagam.desktop\covers\<fingerprint>.jpg` |
| Book files | Wherever you keep them. Never moved or changed. |

## Project layout

```
src/                     React + TypeScript UI (Vite)
  components/            Sidebar, TopBar, LibraryGrid, DetailPanel, SettingsView…
  lib/api.ts             Typed wrappers for the Rust commands
  lib/appearance.ts      Theme, text size, density
src-tauri/               Rust core
  migrations/            SQL schema migrations (never edit a shipped one)
  src/db.rs              Open, pragmas, migrate
  src/scanner.rs         Background scan, fingerprints, move detection
  src/volume.rs          Drive identity by volume serial
  src/names.rs           Filename guesses, natural sort, globbing
  src/commands.rs        Commands the UI calls
utilities/               Python command-line tools the app starts on demand
  thumbnails/            Cover thumbnail maker
```

## How scanning works

1. Each library folder remembers its drive by Windows volume serial and label.
   If `E:\Books` is gone but the same drive is now `F:`, the folder is updated
   and the scan carries on. If the drive is unplugged, the scan skips it and
   its books stay in the library with an Offline badge.
2. Folders are walked one at a time per drive (parallel reads slow down a
   spinning disk). Hidden and system folders are skipped.
3. A file whose size and modified time are unchanged is not read again.
4. A new or changed file gets a fingerprint: xxh3 of its size plus the first and
   last 64 KB. A new file whose fingerprint matches a vanished one is the same
   book, moved or renamed, and keeps its history.
5. Files not seen are marked Missing, never deleted from the database.
