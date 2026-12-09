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
| Metadata from EPUB (calibre and EPUB 3 series), AZW3 (EXTH), audio tags, PDF info | Done |
| Badges: DRM (EPUB, AZW3), legacy Tamil font PDF, image-only PDF, unreadable file | Done |
| Starter categories (Tamil, Comics, Audiobooks) and subjects as tags | Done |
| Covers made after each scan by the bundled utility, shown in the grid | Done |
| Categories and tags in the sidebar; folder-name to category rules | Done |
| Filters: format, language, read status, rating, badges, available/offline/missing | Done |
| List view (title, author, series, format, size, added, badges) | Done |
| Quick rescan when a library drive is plugged in (can be turned off) | Done |
| **Phase 2:** EPUB and AZW3 reader (foliate-js) with fonts, size, spacing, margins, themes, one or two pages | Done |
| PDF viewer (pdf.js, byte-range loading), comic viewer for CBZ and CBR | Done |
| Last position, reader settings (global or per book), reading session log | Done |
| Audiobook player: M4B chapters, skip, 0.75–2× speed, sleep timer, resume | Done |
| Tray icon, close-to-tray, Windows media keys and media flyout | Done |
| Highlights in four colours, notes, bookmarks (ebooks, PDFs, comics, audiobooks) | Done |
| Series and magazine groups: suggestions to review, stacked tiles, reorder, merge, split | Done |
| Duplicate finder: exact (full hash) and likely (title and author), delete to Recycle Bin only | Done |
| Movie and TV adaptations (manual), star rating, read status | Done |
| Read and listen together (linked ebook and audiobook, paired bookmarks) | Done |
| Local backup, restore and automatic backups | Done |
| Reading and listening reports, CSV export | Done |
| Edit details (kept across rescans, revert to file) | Done |
| Remove missing books, Locate file | Done |
| Google Drive backup | Later |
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
npm run utils:build    # once: builds the bundled Python utility (needs Python 3.11+)
npm run app:dev        # starts Vite and the Tauri window with hot reload
```

`utils:build` makes `src-tauri\binaries\noolagam-utils-<target>.exe`, which Tauri
ships next to the app. Rebuild it after changing anything in `utilities/`.

Tests:

```powershell
cd src-tauri; cargo test
```

```powershell
utilities\.venv\Scripts\python utilities\extract\test_extract.py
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
  src/metadata.rs        EPUB, AZW3 and audio tag readers
  src/catalog.rs         Applies metadata: people, tags, categories, badges, search index
  src/reader.rs          book: protocol (file bytes, comic pages), positions, sessions
  src/drives.rs          Watches for drives plugged in or removed
  src/extract.rs         Runs the utility after a scan and stores covers and PDF results
  src/commands.rs        Commands the UI calls
utilities/               Python command-line tools the app starts on demand
  extract/               Covers, PDF metadata and PDF text checks
  build.ps1              Builds the bundled exe (PyInstaller, see noolagam-utils.spec)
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
6. Metadata is read from EPUB, AZW3 and audio files during the scan. Anything
   you edit by hand later (edited_fields) is never overwritten.
7. After the scan, the bundled utility makes covers and checks PDFs: title and
   author, page count, and whether the text is Unicode Tamil, other text, or
   none (scanned). A Tamil PDF with only Latin-looking text gets the Legacy
   font badge. It runs at low priority and can be stopped.
