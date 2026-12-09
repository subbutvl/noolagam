//! Opening books: serving file bytes and comic pages to the web view through a
//! private `book:` protocol, plus positions, reader settings and sessions.
//!
//! URLs (on Windows the web view sees them as http://book.localhost/...):
//!   /file/<fileId>          the whole file, with HTTP Range support (PDF reads
//!                           only the byte ranges it needs)
//!   /page/<fileId>/<n>      page n (0-based) of a CBZ or CBR
//!
//! Only files already in the library can be read; ids are looked up in the
//! database, never taken as paths.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use tauri::http::{header, Request, Response, StatusCode};
use tauri::{Manager, State};

use crate::commands::AppState;
use crate::error::{Error, Result};
use crate::names;
use crate::scanner;

const MAX_SLICE: u64 = 4 * 1024 * 1024;
const IMAGE_EXT: &[&str] = &["jpg", "jpeg", "png", "gif", "webp", "bmp", "avif"];

fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

/// Absolute path and format of a library file, following drive-letter changes.
pub fn file_path(conn: &Connection, file_id: i64) -> Result<(PathBuf, String)> {
    let (root_id, rel, format): (i64, String, String) = conn
        .query_row("SELECT root_id, rel_path, format FROM files WHERE id = ?1", [file_id], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        })
        .optional()?
        .ok_or_else(|| Error::Msg("That book isn't in the library.".into()))?;
    let root = scanner::resolve_root_path(conn, root_id)?
        .ok_or_else(|| Error::Msg("The drive with this book isn't plugged in.".into()))?;
    let path = root.join(rel);
    if !path.is_file() {
        return Err(Error::Msg("The book file is missing. Rescan to update the library.".into()));
    }
    Ok((path, format))
}

fn mime(format: &str) -> &'static str {
    match format {
        "pdf" => "application/pdf",
        "epub" => "application/epub+zip",
        "azw3" | "mobi" => "application/x-mobipocket-ebook",
        "mp3" => "audio/mpeg",
        "m4a" | "m4b" => "audio/mp4",
        "jpg" | "jpeg" => "image/jpeg",
        "png" => "image/png",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "bmp" => "image/bmp",
        "avif" => "image/avif",
        _ => "application/octet-stream",
    }
}

fn is_image(name: &str) -> bool {
    let lower = name.to_lowercase();
    !lower.contains("__macosx")
        && Path::new(&lower).extension().and_then(|e| e.to_str()).is_some_and(|e| IMAGE_EXT.contains(&e))
}

// ---------- Protocol ----------

fn respond(status: StatusCode, mime: &str, body: Vec<u8>) -> Response<Vec<u8>> {
    Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, mime)
        .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*")
        .header(header::ACCESS_CONTROL_EXPOSE_HEADERS, "Content-Range, Content-Length, Accept-Ranges")
        .header(header::ACCEPT_RANGES, "bytes")
        .body(body)
        .unwrap_or_default()
}

fn error_response(msg: &str) -> Response<Vec<u8>> {
    respond(StatusCode::NOT_FOUND, "text/plain; charset=utf-8", msg.as_bytes().to_vec())
}

/// Called on a worker thread for every book: request.
pub fn handle(app: &tauri::AppHandle, request: &Request<Vec<u8>>) -> Response<Vec<u8>> {
    if request.method() == tauri::http::Method::OPTIONS {
        return Response::builder()
            .status(StatusCode::NO_CONTENT)
            .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*")
            .header(header::ACCESS_CONTROL_ALLOW_HEADERS, "Range")
            .body(Vec::new())
            .unwrap_or_default();
    }
    let state = app.state::<AppState>();
    let parts: Vec<&str> = request.uri().path().trim_matches('/').split('/').collect();
    let result = match parts.as_slice() {
        ["file", id] => id.parse().map_err(|_| Error::Msg("bad id".into())).and_then(|id| {
            let range = request.headers().get(header::RANGE).and_then(|v| v.to_str().ok()).map(str::to_string);
            serve_file(&state, id, range.as_deref())
        }),
        ["page", id, n] => match (id.parse(), n.parse()) {
            (Ok(id), Ok(n)) => serve_page(&state, id, n),
            _ => Err(Error::Msg("bad page".into())),
        },
        _ => Err(Error::Msg("unknown path".into())),
    };
    result.unwrap_or_else(|e| error_response(&e.to_string()))
}

fn serve_file(state: &AppState, file_id: i64, range: Option<&str>) -> Result<Response<Vec<u8>>> {
    let (path, format) = file_path(&state.conn(), file_id)?;
    let mut f = File::open(&path)?;
    let len = f.metadata()?.len();
    let Some((start, end)) = range.and_then(|r| parse_range(r, len)) else {
        let mut body = Vec::with_capacity(len as usize);
        f.read_to_end(&mut body)?;
        return Ok(respond(StatusCode::OK, mime(&format), body));
    };
    // Audio players ask for "bytes=0-"; answer in slices so a 500 MB M4B is
    // never read whole. Clients ask again for the rest.
    let end = end.min(start + MAX_SLICE - 1);
    f.seek(SeekFrom::Start(start))?;
    let mut body = vec![0; (end - start + 1) as usize];
    f.read_exact(&mut body)?;
    let mut res = respond(StatusCode::PARTIAL_CONTENT, mime(&format), body);
    if let Ok(v) = format!("bytes {start}-{end}/{len}").parse() {
        res.headers_mut().insert(header::CONTENT_RANGE, v);
    }
    Ok(res)
}

/// "bytes=10-99" or "bytes=10-" to an inclusive range inside the file.
fn parse_range(h: &str, len: u64) -> Option<(u64, u64)> {
    let spec = h.strip_prefix("bytes=")?.split(',').next()?.trim();
    let (a, b) = spec.split_once('-')?;
    let (start, end) = if a.is_empty() {
        let n: u64 = b.parse().ok()?;
        (len.saturating_sub(n), len.checked_sub(1)?)
    } else {
        let s: u64 = a.parse().ok()?;
        let e = if b.is_empty() { len.checked_sub(1)? } else { b.parse::<u64>().ok()?.min(len.checked_sub(1)?) };
        (s, e)
    };
    (start <= end && end < len).then_some((start, end))
}

// ---------- Comics ----------

/// The last opened comic's page list, so turning pages doesn't re-read the
/// archive directory. CBR pages are extracted once to a cache folder, because
/// RAR archives can't be read at random.
#[derive(Default)]
pub struct ComicCache(Mutex<Option<OpenComic>>);

struct OpenComic {
    file_id: i64,
    path: PathBuf,
    pages: Vec<String>,
    /// For CBR: where the pages were extracted.
    extracted: Option<PathBuf>,
}

fn comic_cache_dir(state: &AppState) -> PathBuf {
    state.data_dir.join("cache").join("comic")
}

fn open_comic(state: &AppState, cache: &ComicCache, file_id: i64) -> Result<usize> {
    if let Some(c) = cache.0.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
        if c.file_id == file_id {
            return Ok(c.pages.len());
        }
    }
    let (path, format) = file_path(&state.conn(), file_id)?;
    let (mut pages, extracted) = match format.as_str() {
        "cbz" => {
            let zip = zip::ZipArchive::new(File::open(&path)?).map_err(|e| Error::Msg(format!("Can't open this CBZ: {e}")))?;
            (zip.file_names().filter(|n| is_image(n)).map(str::to_string).collect::<Vec<_>>(), None)
        }
        "cbr" => {
            let dir = comic_cache_dir(state);
            let _ = std::fs::remove_dir_all(&dir); // only one comic is kept
            std::fs::create_dir_all(&dir)?;
            let names = extract_rar(&path, &dir)?;
            (names, Some(dir))
        }
        _ => return Err(Error::Msg("Not a comic archive.".into())),
    };
    pages.sort_by(|a, b| names::natural_cmp(a, b));
    if pages.is_empty() {
        return Err(Error::Msg("No images found in this comic.".into()));
    }
    let n = pages.len();
    *cache.0.lock().unwrap_or_else(|e| e.into_inner()) = Some(OpenComic { file_id, path, pages, extracted });
    Ok(n)
}

/// Extract every image of a RAR into `dir`, flat, keeping archive names in the
/// returned list. Reads the archive once, front to back.
fn extract_rar(path: &Path, dir: &Path) -> Result<Vec<String>> {
    let bad = |e: unrar::error::UnrarError| Error::Msg(format!("Can't open this CBR: {e}"));
    let mut archive = unrar::Archive::new(path).open_for_processing().map_err(bad)?;
    let mut names = Vec::new();
    while let Some(header) = archive.read_header().map_err(bad)? {
        let name = header.entry().filename.to_string_lossy().replace('\\', "/");
        archive = if header.entry().is_file() && is_image(&name) {
            let (data, rest) = header.read().map_err(bad)?;
            std::fs::write(dir.join(names.len().to_string()), data)?;
            names.push(name);
            rest
        } else {
            header.skip().map_err(bad)?
        };
    }
    // Files on disk are numbered in archive order; remember that order.
    std::fs::write(dir.join("order.txt"), names.join("\n"))?;
    Ok(names)
}

fn serve_page(state: &AppState, file_id: i64, n: usize) -> Result<Response<Vec<u8>>> {
    let cache = state.comics.0.lock().unwrap_or_else(|e| e.into_inner());
    let c = cache.as_ref().filter(|c| c.file_id == file_id).ok_or_else(|| Error::Msg("Comic not open".into()))?;
    let name = c.pages.get(n).ok_or_else(|| Error::Msg("No such page".into()))?;
    let ext = Path::new(name).extension().and_then(|e| e.to_str()).unwrap_or("").to_lowercase();
    let body = match &c.extracted {
        Some(dir) => {
            let order = std::fs::read_to_string(dir.join("order.txt"))?;
            let idx = order.lines().position(|l| l == name).ok_or_else(|| Error::Msg("page lost".into()))?;
            std::fs::read(dir.join(idx.to_string()))?
        }
        None => {
            let mut zip = zip::ZipArchive::new(File::open(&c.path)?).map_err(|e| Error::Msg(e.to_string()))?;
            let mut entry = zip.by_name(name).map_err(|e| Error::Msg(e.to_string()))?;
            let mut buf = Vec::with_capacity(entry.size() as usize);
            entry.read_to_end(&mut buf)?;
            buf
        }
    };
    let mut res = respond(StatusCode::OK, mime(&ext), body);
    if let Ok(v) = "max-age=3600".parse() {
        res.headers_mut().insert(header::CACHE_CONTROL, v);
    }
    Ok(res)
}

// ---------- Commands ----------

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OpenBook {
    pub item_id: i64,
    pub file_id: i64,
    pub format: String,
    pub title: String,
    pub size: i64,
    pub language: Option<String>,
    pub badges: String,
    /// EPUB CFI, PDF or comic page number, or audio seconds.
    pub locator: Option<String>,
    pub percent: Option<f64>,
    /// Comics only.
    pub pages: Option<usize>,
}

/// Get ready to read an item: check its file, load where Subbu left off, and
/// mark it as being read.
#[tauri::command]
pub async fn open_book(app: tauri::AppHandle, item_id: i64) -> Result<OpenBook> {
    // CBR extraction can take a few seconds on a USB disk; keep it off the UI thread.
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let (file_id, format, title, size, language, badges, status): (i64, String, String, i64, Option<String>, String, String) =
            state.conn().query_row(
                "SELECT f.id, f.format, i.title, f.size, i.language, i.badges, f.status
                 FROM items i JOIN item_files x ON x.item_id = i.id JOIN files f ON f.id = x.file_id
                 WHERE i.id = ?1 ORDER BY x.track_no LIMIT 1",
                [item_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?)),
            )?;
        if status == "drm" {
            return Err(Error::Msg("This book is copy-protected (DRM), so Noolagam can't open it.".into()));
        }
        file_path(&state.conn(), file_id)?; // clear message if the drive is unplugged
        let pages = if matches!(format.as_str(), "cbz" | "cbr") {
            Some(open_comic(&state, &state.comics, file_id)?)
        } else {
            None
        };
        let conn = state.conn();
        let pos: Option<(String, Option<f64>)> = conn
            .query_row("SELECT locator, percent FROM positions WHERE item_id = ?1", [item_id], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })
            .optional()?;
        conn.execute(
            "UPDATE items SET last_opened_at = ?2,
                    read_status = CASE WHEN read_status = 'unread' THEN 'reading' ELSE read_status END
             WHERE id = ?1",
            params![item_id, now()],
        )?;
        Ok(OpenBook {
            item_id,
            file_id,
            format,
            title,
            size,
            language,
            badges,
            locator: pos.as_ref().map(|p| p.0.clone()),
            percent: pos.and_then(|p| p.1),
            pages,
        })
    })
    .await
    .map_err(|e| Error::Msg(e.to_string()))?
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Track {
    pub file_id: i64,
    pub name: String,
    /// Seconds.
    pub duration: f64,
    /// Seconds from the start of the book.
    pub offset: f64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BookChapter {
    pub title: String,
    /// Seconds from the start of the book.
    pub start: f64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Audiobook {
    pub item_id: i64,
    pub title: String,
    pub authors: String,
    pub narrators: String,
    pub cover: Option<String>,
    pub tracks: Vec<Track>,
    pub chapters: Vec<BookChapter>,
    pub total: f64,
    /// Seconds from the start of the book, as text ("1234.5").
    pub locator: Option<String>,
}

/// Tracks, lengths and chapters of an audiobook. Track lengths are read once
/// and kept; chapters come from M4B marks, or one per track for folders.
#[tauri::command]
pub async fn open_audiobook(app: tauri::AppHandle, item_id: i64) -> Result<Audiobook> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let people = |role: &str| -> Result<String> {
            Ok(state.conn().query_row(
                "SELECT COALESCE(group_concat(p.name, ', '), '') FROM item_people ip JOIN people p ON p.id = ip.person_id
                 WHERE ip.item_id = ?1 AND ip.role = ?2",
                params![item_id, role],
                |r| r.get(0),
            )?)
        };
        // One statement per lock: a guard held across a second conn() call deadlocks.
        let title: String = state.conn().query_row("SELECT title FROM items WHERE id = ?1", [item_id], |r| r.get(0))?;
        let authors = people("author")?;
        let narrators = people("narrator")?;
        let rows: Vec<(i64, String, Option<i64>, Option<String>)> = {
            let conn = state.conn();
            let mut stmt = conn.prepare(
                "SELECT f.id, f.rel_path, f.duration_ms, f.thumbnail_path FROM item_files x JOIN files f ON f.id = x.file_id
                 WHERE x.item_id = ?1 AND f.status <> 'missing' ORDER BY x.track_no",
            )?;
            let v = stmt.query_map([item_id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?.collect::<std::result::Result<Vec<_>, _>>()?;
            v
        };
        if rows.is_empty() {
            return Err(Error::Msg("The audio files for this book are missing.".into()));
        }
        let mut tracks = Vec::new();
        let mut chapters = Vec::new();
        let mut offset = 0.0;
        let single = rows.len() == 1;
        for (file_id, rel, dur, _) in &rows {
            let (path, _) = file_path(&state.conn(), *file_id)?;
            let ms = match dur {
                Some(ms) => *ms,
                None => {
                    use lofty::file::AudioFile;
                    let ms = lofty::read_from_path(&path)
                        .map(|t| t.properties().duration().as_millis() as i64)
                        .unwrap_or(0);
                    state.conn().execute("UPDATE files SET duration_ms = ?1 WHERE id = ?2", params![ms, file_id])?;
                    ms
                }
            };
            let name = Path::new(rel).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
            let marks = if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("m4b") || e.eq_ignore_ascii_case("m4a")) {
                crate::chapters::read(&path)
            } else {
                Vec::new()
            };
            if marks.len() > 1 {
                chapters.extend(marks.into_iter().enumerate().map(|(i, c)| BookChapter {
                    title: if c.title.is_empty() { format!("Chapter {}", i + 1) } else { c.title },
                    start: offset + c.start,
                }));
            } else if !single {
                chapters.push(BookChapter { title: name.clone(), start: offset });
            }
            let duration = ms as f64 / 1000.0;
            tracks.push(Track { file_id: *file_id, name, duration, offset });
            offset += duration;
        }
        let conn = state.conn();
        let locator: Option<String> =
            conn.query_row("SELECT locator FROM positions WHERE item_id = ?1", [item_id], |r| r.get(0)).optional()?;
        conn.execute(
            "UPDATE items SET last_opened_at = ?2,
                    read_status = CASE WHEN read_status = 'unread' THEN 'reading' ELSE read_status END
             WHERE id = ?1",
            params![item_id, now()],
        )?;
        Ok(Audiobook { item_id, title, authors, narrators, cover: rows[0].3.clone(), tracks, chapters, total: offset, locator })
    })
    .await
    .map_err(|e| Error::Msg(e.to_string()))?
}

/// Save where Subbu is. Reaching the very end marks the book finished.
#[tauri::command]
pub fn save_position(state: State<'_, AppState>, item_id: i64, locator: String, percent: Option<f64>) -> Result<()> {
    let conn = state.conn();
    conn.execute(
        "INSERT INTO positions (item_id, locator, percent, updated_at) VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT(item_id) DO UPDATE SET locator = ?2, percent = ?3, updated_at = ?4",
        params![item_id, locator, percent, now()],
    )?;
    if percent.is_some_and(|p| p >= 0.995) {
        conn.execute("UPDATE items SET read_status = 'finished' WHERE id = ?1", [item_id])?;
    }
    Ok(())
}

/// One reading or listening session, for the reports in phase 5.
#[tauri::command]
pub fn log_session(
    state: State<'_, AppState>,
    item_id: i64,
    started_at: i64,
    seconds: i64,
    from_locator: Option<String>,
    to_locator: Option<String>,
    kind: String,
) -> Result<()> {
    if seconds < 5 {
        return Ok(()); // opened by mistake
    }
    let kind = if kind == "listen" { "listen" } else { "read" };
    // PDFs and comics use page:N locators, which give the pages covered.
    let page = |l: &Option<String>| l.as_deref().and_then(|s| s.strip_prefix("page:")).and_then(|n| n.parse::<i64>().ok());
    let pages = match (kind, page(&from_locator), page(&to_locator)) {
        ("read", Some(a), Some(b)) => Some((b - a).abs()),
        _ => None,
    };
    state.conn().execute(
        "INSERT INTO sessions (item_id, started_at, seconds, from_locator, to_locator, kind, pages)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![item_id, started_at, seconds, from_locator, to_locator, kind, pages],
    )?;
    Ok(())
}

#[derive(Serialize, Deserialize, Default, Clone)]
#[serde(rename_all = "camelCase")]
pub struct ReaderSettings {
    pub font: Option<String>,
    pub size: Option<f64>,
    pub line_height: Option<f64>,
    pub margin: Option<f64>,
    pub theme: Option<String>,
    pub layout: Option<String>,
}

fn load_settings(conn: &Connection, scope: &str) -> Result<Option<ReaderSettings>> {
    Ok(conn
        .query_row(
            "SELECT font, size, line_height, margin, theme, layout FROM reader_settings WHERE scope = ?1",
            [scope],
            |r| {
                Ok(ReaderSettings {
                    font: r.get(0)?,
                    size: r.get(1)?,
                    line_height: r.get(2)?,
                    margin: r.get(3)?,
                    theme: r.get(4)?,
                    layout: r.get(5)?,
                })
            },
        )
        .optional()?)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReaderSettingsPair {
    pub global: ReaderSettings,
    /// Set when this book has its own settings.
    pub book: Option<ReaderSettings>,
}

#[tauri::command]
pub fn get_reader_settings(state: State<'_, AppState>, item_id: i64) -> Result<ReaderSettingsPair> {
    let conn = state.conn();
    Ok(ReaderSettingsPair {
        global: load_settings(&conn, "global")?.unwrap_or_default(),
        book: load_settings(&conn, &item_id.to_string())?,
    })
}

/// Save settings for all books (item_id None) or just this one. Passing
/// `settings: None` for a book removes its own settings.
#[tauri::command]
pub fn set_reader_settings(state: State<'_, AppState>, item_id: Option<i64>, settings: Option<ReaderSettings>) -> Result<()> {
    let scope = item_id.map(|i| i.to_string()).unwrap_or_else(|| "global".into());
    let conn = state.conn();
    match settings {
        None => {
            conn.execute("DELETE FROM reader_settings WHERE scope = ?1", [&scope])?;
        }
        Some(s) => {
            conn.execute(
                "INSERT INTO reader_settings (scope, font, size, line_height, margin, theme, layout)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
                 ON CONFLICT(scope) DO UPDATE SET font = ?2, size = ?3, line_height = ?4, margin = ?5,
                                                  theme = ?6, layout = ?7",
                params![scope, s.font, s.size, s.line_height, s.margin, s.theme, s.layout],
            )?;
        }
    }
    Ok(())
}

/// Free the comic page cache when the viewer closes.
#[tauri::command]
pub fn close_book(state: State<'_, AppState>) {
    if let Some(c) = state.comics.0.lock().unwrap_or_else(|e| e.into_inner()).take() {
        if let Some(dir) = c.extracted {
            let _ = std::fs::remove_dir_all(dir);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranges() {
        assert_eq!(parse_range("bytes=0-99", 1000), Some((0, 99)));
        assert_eq!(parse_range("bytes=900-", 1000), Some((900, 999)));
        assert_eq!(parse_range("bytes=-100", 1000), Some((900, 999)));
        assert_eq!(parse_range("bytes=990-2000", 1000), Some((990, 999)));
        assert_eq!(parse_range("bytes=1000-", 1000), None);
        assert_eq!(parse_range("items=0-1", 1000), None);
        assert_eq!(parse_range("bytes=0-0", 0), None);
        assert_eq!(parse_range("bytes=0-", 10), Some((0, 9)));
    }

    #[test]
    fn images_only() {
        assert!(is_image("Tintin/p01.JPG"));
        assert!(is_image("x.webp"));
        assert!(!is_image("__MACOSX/._p01.jpg"));
        assert!(!is_image("ComicInfo.xml"));
    }
}
