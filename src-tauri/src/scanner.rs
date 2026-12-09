//! Library scanning.
//!
//! Design goals from the spec:
//! - Background thread, progress events, cancel at any time; the grid stays usable
//!   (we write in short transactions and SQLite runs in WAL mode).
//! - One file at a time per drive: roots are scanned one after another, never in
//!   parallel, because parallel reads slow down a spinning disk.
//! - Rescan only re-reads files whose size or modified time changed.
//! - Fingerprint = xxh3 of size + first and last 64 KB, so a 20,000-book scan on a
//!   USB hard drive stays practical. Moved or renamed files are re-matched by it.
//! - Vanished files are marked missing, never deleted. Offline drives are skipped
//!   and nothing on them is marked missing.

use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, UNIX_EPOCH};

use rusqlite::{params, Connection, OptionalExtension, Transaction};
use serde::Serialize;
use walkdir::WalkDir;

use crate::catalog;
use crate::db;
use crate::metadata::{self, Meta};
use crate::error::Result;
use crate::names;
use crate::volume;

pub const EBOOK_EXTS: &[&str] = &["epub", "pdf", "azw3", "cbz", "cbr"];
pub const AUDIO_EXTS: &[&str] = &["mp3", "m4b", "m4a"];
const SAMPLE: u64 = 64 * 1024;
const BATCH: usize = 400;

/// Shared flags for the single background scan.
#[derive(Default)]
pub struct ScanControl {
    pub running: AtomicBool,
    pub cancel: AtomicBool,
}

#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Progress {
    pub root_id: i64,
    pub root_label: String,
    /// resolving | discovering | reading | offline | done | cancelled | error
    pub phase: String,
    pub found: u64,
    pub done: u64,
    pub new: u64,
    pub changed: u64,
    pub moved: u64,
    pub missing: u64,
    pub errors: u64,
    pub message: Option<String>,
}

struct Candidate {
    rel: String,
    abs: PathBuf,
    size: u64,
    mtime: i64,
    format: String,
}

struct RootRow {
    id: i64,
    path: String,
    label: Option<String>,
}

/// Scan the given roots (all enabled roots when empty), one after another.
pub fn run(
    db_path: &Path,
    root_ids: &[i64],
    ctl: &ScanControl,
    emit: &dyn Fn(&Progress),
) -> Result<()> {
    let mut conn = db::open(db_path)?;
    let roots = load_roots(&conn, root_ids)?;
    for root in roots {
        if ctl.cancel.load(Ordering::Relaxed) {
            break;
        }
        let mut p = Progress {
            root_id: root.id,
            root_label: root.label.clone().unwrap_or_else(|| root.path.clone()),
            phase: "resolving".into(),
            ..Default::default()
        };
        emit(&p);
        match scan_root(&mut conn, &root, ctl, &mut p, emit) {
            Ok(()) => {}
            Err(e) => {
                p.phase = "error".into();
                p.message = Some(e.to_string());
                emit(&p);
            }
        }
    }
    Ok(())
}

fn load_roots(conn: &Connection, ids: &[i64]) -> Result<Vec<RootRow>> {
    let mut stmt = conn.prepare(
        "SELECT id, path, label FROM library_roots WHERE enabled = 1 ORDER BY id",
    )?;
    let rows = stmt
        .query_map([], |r| {
            Ok(RootRow {
                id: r.get(0)?,
                path: r.get(1)?,
                label: r.get(2)?,
            })
        })?
        .collect::<std::result::Result<Vec<_>, _>>()?;
    Ok(rows
        .into_iter()
        .filter(|r| ids.is_empty() || ids.contains(&r.id))
        .collect())
}

/// Find where the root lives right now. Returns None when its drive is offline.
pub fn resolve_root_path(conn: &Connection, root_id: i64) -> Result<Option<PathBuf>> {
    let (path, serial, rel): (String, Option<i64>, Option<String>) = conn.query_row(
        "SELECT path, volume_serial, volume_rel_path FROM library_roots WHERE id = ?1",
        [root_id],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )?;
    let p = PathBuf::from(&path);
    if p.is_dir() {
        // Same letter, but make sure it is the same drive when we know its serial.
        match (serial, volume::volume_info(&p)) {
            (Some(s), Some(v)) if v.serial as i64 != s => {} // another drive took the letter
            _ => return Ok(Some(p)),
        }
    }
    if let (Some(serial), Some(rel)) = (serial, rel) {
        if let Some(v) = volume::find_volume_by_serial(serial as u32) {
            let moved = v.root.join(rel.trim_start_matches('\\'));
            if moved.is_dir() {
                conn.execute(
                    "UPDATE library_roots SET path = ?1 WHERE id = ?2",
                    params![moved.to_string_lossy(), root_id],
                )?;
                return Ok(Some(moved));
            }
        }
    }
    Ok(None)
}

fn scan_root(
    conn: &mut Connection,
    root: &RootRow,
    ctl: &ScanControl,
    p: &mut Progress,
    emit: &dyn Fn(&Progress),
) -> Result<()> {
    let Some(root_path) = resolve_root_path(conn, root.id)? else {
        p.phase = "offline".into();
        p.message = Some("Drive not connected. Books stay in the library.".into());
        emit(p);
        return Ok(());
    };
    // Refresh drive identity, in case this root was added before we knew it.
    if let Some(v) = volume::volume_info(&root_path) {
        let rel = volume::split_volume(&root_path).map(|(_, r)| r);
        conn.execute(
            "UPDATE library_roots SET volume_serial = ?1, volume_label = ?2,
                    volume_rel_path = COALESCE(?3, volume_rel_path)
             WHERE id = ?4",
            params![v.serial as i64, v.label, rel, root.id],
        )?;
    }

    let excludes = load_excludes(conn, root.id)?;
    let gen: i64 = conn.query_row(
        "SELECT COALESCE(MAX(scan_gen), 0) + 1 FROM files",
        [],
        |r| r.get(0),
    )?;

    // 1. Discover candidate files.
    p.phase = "discovering".into();
    emit(p);
    let mut last_emit = Instant::now();
    let mut cands = Vec::new();
    let walker = WalkDir::new(&root_path)
        .follow_links(false)
        .into_iter()
        .filter_entry(|e| !is_skipped_dir(e));
    for entry in walker {
        if ctl.cancel.load(Ordering::Relaxed) {
            p.phase = "cancelled".into();
            emit(p);
            return Ok(());
        }
        let Ok(entry) = entry else {
            p.errors += 1;
            continue;
        };
        if !entry.file_type().is_file() {
            continue;
        }
        let path = entry.path();
        let Some(format) = supported_format(path) else { continue };
        let full = path.to_string_lossy();
        if excludes.iter().any(|pat| names::glob_match(pat, &full)) {
            continue;
        }
        let Ok(meta) = entry.metadata() else {
            p.errors += 1;
            continue;
        };
        let rel = path
            .strip_prefix(&root_path)
            .map(|r| r.to_string_lossy().into_owned())
            .unwrap_or_else(|_| full.into_owned());
        cands.push(Candidate {
            rel,
            abs: path.to_path_buf(),
            size: meta.len(),
            mtime: meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map(|d| d.as_secs() as i64)
                .unwrap_or(0),
            format,
        });
        p.found = cands.len() as u64;
        if last_emit.elapsed() > Duration::from_millis(250) {
            emit(p);
            last_emit = Instant::now();
        }
    }
    cands.sort_by(|a, b| names::natural_cmp(&a.rel, &b.rel));
    p.found = cands.len() as u64;

    // Folders that hold only audio (mp3/m4a) are one audiobook, one track per file.
    let audio_dirs = audiobook_folders(&cands);

    // 2. Compare with what we know and read what changed.
    p.phase = "reading".into();
    emit(p);
    let existing = load_existing(conn, root.id)?;
    // Known files not found on disk this time. A new file with the same
    // fingerprint is the same book, moved or renamed.
    let seen: HashSet<&str> = cands.iter().map(|c| c.rel.as_str()).collect();
    let mut vanished: HashSet<i64> = existing
        .iter()
        .filter(|(rel, _)| !seen.contains(rel.as_str()))
        .map(|(_, k)| k.id)
        .collect();
    let mut dir_items: HashMap<String, i64> = HashMap::new();
    let mut track_counter: HashMap<String, i64> = HashMap::new();

    let mut i = 0;
    while i < cands.len() {
        if ctl.cancel.load(Ordering::Relaxed) {
            p.phase = "cancelled".into();
            emit(p);
            return Ok(());
        }
        let end = (i + BATCH).min(cands.len());
        let tx = conn.transaction()?;
        for c in &cands[i..end] {
            let dir = parent_rel(&c.rel);
            let track = if is_track(&c.format) && audio_dirs.contains_key(&dir) {
                let n = track_counter.entry(dir.clone()).or_insert(0);
                *n += 1;
                Some(*n)
            } else {
                None
            };
            match process_file(&tx, root.id, gen, c, &existing, &mut vanished, &audio_dirs, &mut dir_items, track) {
                Ok(Outcome::Unchanged) => {}
                Ok(Outcome::New) => p.new += 1,
                Ok(Outcome::Changed) => p.changed += 1,
                Ok(Outcome::Moved) => p.moved += 1,
                Err(e) => {
                    p.errors += 1;
                    record_error(&tx, root.id, gen, c, &e.to_string())?;
                }
            }
            p.done += 1;
            if last_emit.elapsed() > Duration::from_millis(250) {
                emit(p);
                last_emit = Instant::now();
            }
        }
        tx.commit()?;
        i = end;
    }

    // 3. Anything we did not see this time is missing (never deleted).
    p.missing = conn.execute(
        "UPDATE files SET status = 'missing'
         WHERE root_id = ?1 AND scan_gen <> ?2 AND status <> 'missing'",
        params![root.id, gen],
    )? as u64;
    conn.execute(
        "UPDATE library_roots SET last_scan_at = ?1 WHERE id = ?2",
        params![db::now(), root.id],
    )?;
    p.phase = "done".into();
    emit(p);
    Ok(())
}

enum Outcome {
    Unchanged,
    New,
    Changed,
    Moved,
}

struct Known {
    id: i64,
    size: i64,
    mtime: i64,
}

fn load_existing(conn: &Connection, root_id: i64) -> Result<HashMap<String, Known>> {
    let mut stmt = conn.prepare("SELECT id, rel_path, size, mtime FROM files WHERE root_id = ?1")?;
    let map = stmt
        .query_map([root_id], |r| {
            Ok((
                r.get::<_, String>(1)?,
                Known { id: r.get(0)?, size: r.get(2)?, mtime: r.get(3)? },
            ))
        })?
        .collect::<std::result::Result<HashMap<_, _>, _>>()?;
    Ok(map)
}

#[allow(clippy::too_many_arguments)]
fn process_file(
    tx: &Transaction,
    root_id: i64,
    gen: i64,
    c: &Candidate,
    existing: &HashMap<String, Known>,
    vanished: &mut HashSet<i64>,
    audio_dirs: &HashMap<String, String>,
    dir_items: &mut HashMap<String, i64>,
    track: Option<i64>,
) -> Result<Outcome> {
    if let Some(k) = existing.get(&c.rel) {
        if k.size == c.size as i64 && k.mtime == c.mtime {
            tx.execute(
                "UPDATE files SET scan_gen = ?1,
                        status = CASE WHEN status = 'missing' THEN 'ok' ELSE status END
                 WHERE id = ?2",
                params![gen, k.id],
            )?;
            return Ok(Outcome::Unchanged);
        }
        // Same name, new content: fingerprint again, re-read metadata, remake the cover.
        let hash = fingerprint(&c.abs, c.size)?;
        tx.execute(
            "UPDATE files SET size = ?1, mtime = ?2, sample_hash = ?3, full_hash = NULL,
                    status = 'ok', error = NULL, scan_gen = ?4, extract_state = NULL,
                    thumbnail_path = NULL
             WHERE id = ?5",
            params![c.size as i64, c.mtime, hash, gen, k.id],
        )?;
        let item: Option<(i64, String, i64)> = tx
            .query_row(
                "SELECT i.id, i.kind, (SELECT count(*) FROM item_files WHERE item_id = i.id)
                 FROM item_files x JOIN items i ON i.id = x.item_id WHERE x.file_id = ?1",
                [k.id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?;
        if let Some((item_id, kind, files)) = item {
            if files == 1 {
                catalog::set_badge(tx, item_id, "error", false)?;
                read_and_apply(tx, item_id, &kind, k.id, c)?;
            }
        }
        return Ok(Outcome::Changed);
    }

    let hash = fingerprint(&c.abs, c.size)?;

    // Moved or renamed? Re-match a missing (or just vanished) file with the same
    // fingerprint, so it keeps its groups, links and bookmarks.
    let moved: Option<i64> = {
        let mut stmt = tx.prepare_cached(
            "SELECT id, status FROM files WHERE sample_hash = ?1 AND size = ?2",
        )?;
        let rows = stmt
            .query_map(params![hash, c.size as i64], |r| {
                Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?))
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        rows.into_iter()
            .find(|(id, status)| status == "missing" || vanished.contains(id))
            .map(|(id, _)| id)
    };
    if let Some(id) = moved {
        vanished.remove(&id);
        tx.execute(
            "UPDATE files SET root_id = ?1, rel_path = ?2, mtime = ?3,
                    status = CASE WHEN status = 'drm' THEN 'drm' ELSE 'ok' END,
                    scan_gen = ?4
             WHERE id = ?5",
            params![root_id, c.rel, c.mtime, gen, id],
        )?;
        return Ok(Outcome::Moved);
    }

    let now = db::now();
    tx.execute(
        "INSERT INTO files (root_id, rel_path, size, mtime, sample_hash, format, status, scan_gen, added_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'ok', ?7, ?8)",
        params![root_id, c.rel, c.size as i64, c.mtime, hash, c.format, gen, now],
    )?;
    let file_id = tx.last_insert_rowid();

    let dir = parent_rel(&c.rel);
    // Only the audio tracks join the folder's audiobook; an ebook beside them stays its own book.
    if let Some(folder_name) = audio_dirs.get(&dir).filter(|_| is_track(&c.format)) {
        // A folder of tracks is one audiobook. The first new track names it;
        // every track adds its length to the total.
        let (item_id, created) = match dir_items.get(&dir) {
            Some(id) => (*id, false),
            None => {
                let (id, created) = match find_folder_audiobook(tx, root_id, &dir)? {
                    Some(id) => (id, false),
                    None => (create_item(tx, "audiobook", folder_name)?, true),
                };
                dir_items.insert(dir.clone(), id);
                (id, created)
            }
        };
        tx.execute(
            "INSERT OR IGNORE INTO item_files (item_id, file_id, track_no) VALUES (?1, ?2, ?3)",
            params![item_id, file_id, track.unwrap_or(0)],
        )?;
        let meta = metadata::read(&c.abs, &c.format).unwrap_or_default();
        if created {
            catalog::apply_meta(tx, item_id, "audiobook", &meta, &c.rel)?;
        } else if let Some(d) = meta.duration_secs {
            tx.execute(
                "UPDATE items SET pages_or_duration = COALESCE(pages_or_duration, 0) + ?1 WHERE id = ?2",
                params![d, item_id],
            )?;
            catalog::reindex(tx, item_id)?;
        }
    } else {
        let stem = Path::new(&c.rel)
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        let kind = match c.format.as_str() {
            "cbz" | "cbr" => "comic",
            "mp3" | "m4b" | "m4a" => "audiobook",
            _ => "ebook",
        };
        let item_id = create_item(tx, kind, &stem)?;
        tx.execute(
            "INSERT INTO item_files (item_id, file_id, track_no) VALUES (?1, ?2, 0)",
            params![item_id, file_id],
        )?;
        read_and_apply(tx, item_id, kind, file_id, c)?;
    }
    // Covers, PDF metadata and Tamil text checks happen after the scan, in the
    // utility (extract_state stays NULL until then).
    Ok(Outcome::New)
}

/// Read the file's own metadata and apply it. A file that can't be read is
/// kept, with an Error badge and the reason, and the scan carries on.
fn read_and_apply(tx: &Transaction, item_id: i64, kind: &str, file_id: i64, c: &Candidate) -> Result<()> {
    match metadata::read(&c.abs, &c.format) {
        Ok(m) => catalog::apply_meta(tx, item_id, kind, &m, &c.rel),
        Err(e) => {
            tx.execute(
                "UPDATE files SET status = 'error', error = ?1, extract_state = 'failed' WHERE id = ?2",
                params![e.to_string(), file_id],
            )?;
            catalog::set_badge(tx, item_id, "error", true)?;
            catalog::apply_meta(tx, item_id, kind, &Meta::default(), &c.rel)
        }
    }
}

/// Create an item from a filename guess. Real metadata is applied on top.
fn create_item(tx: &Transaction, kind: &str, stem: &str) -> Result<i64> {
    let g = names::guess_from_stem(stem);
    let language = if names::has_tamil(&g.title) { Some("ta") } else { None };
    let index: Option<f64> = g.series_index.as_deref().and_then(|i| i.parse().ok());
    tx.execute(
        "INSERT INTO items (kind, title, sort_title, language, series, series_index, added_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![kind, g.title, names::sort_title(&g.title), language, g.series, index, db::now()],
    )?;
    let item_id = tx.last_insert_rowid();
    for (pos, author) in g.authors.iter().enumerate() {
        tx.execute(
            "INSERT INTO people (name, sort_name) VALUES (?1, ?2) ON CONFLICT(name) DO NOTHING",
            params![author, names::sort_name(author)],
        )?;
        tx.execute(
            "INSERT OR IGNORE INTO item_people (item_id, person_id, role, position)
             SELECT ?1, id, 'author', ?2 FROM people WHERE name = ?3",
            params![item_id, pos as i64, author],
        )?;
    }
    Ok(item_id)
}

fn find_folder_audiobook(tx: &Transaction, root_id: i64, dir: &str) -> Result<Option<i64>> {
    let prefix = if dir.is_empty() { String::new() } else { format!("{dir}\\") };
    Ok(tx
        .query_row(
            "SELECT i.id FROM items i
             JOIN item_files f ON f.item_id = i.id
             JOIN files fl ON fl.id = f.file_id
             WHERE i.kind = 'audiobook' AND fl.root_id = ?1
               AND substr(fl.rel_path, 1, length(?2)) = ?2
               AND instr(substr(fl.rel_path, length(?2) + 1), '\\') = 0
             LIMIT 1",
            params![root_id, prefix],
            |r| r.get(0),
        )
        .optional()?)
}

fn record_error(tx: &Transaction, root_id: i64, gen: i64, c: &Candidate, msg: &str) -> Result<()> {
    tx.execute(
        "INSERT INTO files (root_id, rel_path, size, mtime, format, status, error, scan_gen, added_at)
         VALUES (?1, ?2, ?3, ?4, ?5, 'error', ?6, ?7, ?8)
         ON CONFLICT(root_id, rel_path) DO UPDATE SET status = 'error', error = excluded.error,
                    scan_gen = excluded.scan_gen",
        params![root_id, c.rel, c.size as i64, c.mtime, c.format, msg, gen, db::now()],
    )?;
    Ok(())
}

/// Fingerprint: xxh3-64 over the size, the first 64 KB and the last 64 KB.
pub fn fingerprint(path: &Path, size: u64) -> Result<String> {
    use xxhash_rust::xxh3::Xxh3;
    let mut f = File::open(path)?;
    let mut h = Xxh3::new();
    h.update(&size.to_le_bytes());
    let mut buf = vec![0u8; SAMPLE as usize];
    if size <= SAMPLE * 2 {
        let mut all = Vec::with_capacity(size as usize);
        f.read_to_end(&mut all)?;
        h.update(&all);
    } else {
        f.read_exact(&mut buf)?;
        h.update(&buf);
        f.seek(SeekFrom::Start(size - SAMPLE))?;
        f.read_exact(&mut buf)?;
        h.update(&buf);
    }
    Ok(format!("{:016x}", h.digest()))
}

fn supported_format(path: &Path) -> Option<String> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    if EBOOK_EXTS.contains(&ext.as_str()) || AUDIO_EXTS.contains(&ext.as_str()) {
        Some(ext)
    } else {
        None
    }
}

/// Skip hidden and system folders, dot folders and Windows housekeeping.
fn is_skipped_dir(e: &walkdir::DirEntry) -> bool {
    if e.depth() == 0 || !e.file_type().is_dir() {
        return false;
    }
    let name = e.file_name().to_string_lossy();
    if name.starts_with('.')
        || name.eq_ignore_ascii_case("$RECYCLE.BIN")
        || name.eq_ignore_ascii_case("System Volume Information")
        || name.eq_ignore_ascii_case(".noolagam")
    {
        return true;
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const HIDDEN: u32 = 0x2;
        const SYSTEM: u32 = 0x4;
        if let Ok(m) = e.metadata() {
            if m.file_attributes() & (HIDDEN | SYSTEM) != 0 {
                return true;
            }
        }
    }
    false
}

fn parent_rel(rel: &str) -> String {
    match rel.rfind(['\\', '/']) {
        Some(i) => rel[..i].to_string(),
        None => String::new(),
    }
}

/// Map of folder (relative) -> display name for folders that are one audiobook:
/// two or more mp3/m4a files and no other supported files.
fn is_track(format: &str) -> bool {
    format == "mp3" || format == "m4a"
}

fn audiobook_folders(cands: &[Candidate]) -> HashMap<String, String> {
    let mut stats: HashMap<String, (u32, u32)> = HashMap::new();
    for c in cands {
        let e = stats.entry(parent_rel(&c.rel)).or_default();
        if is_track(&c.format) {
            e.0 += 1;
        } else {
            e.1 += 1;
        }
    }
    stats
        .into_iter()
        // The ebook, a PDF or an .m4b kept next to the chapter files doesn't
        // stop them being one audiobook; those stay books of their own.
        .filter(|(dir, (audio, _other))| *audio >= 2 && !dir.is_empty())
        .map(|(dir, _)| {
            let name = dir.rsplit(['\\', '/']).next().unwrap_or(&dir).to_string();
            (dir, name)
        })
        .collect()
}

fn load_excludes(conn: &Connection, root_id: i64) -> Result<Vec<String>> {
    let mut stmt =
        conn.prepare("SELECT pattern FROM exclude_rules WHERE root_id IS NULL OR root_id = ?1")?;
    let v = stmt
        .query_map([root_id], |r| r.get::<_, String>(0))?
        .collect::<std::result::Result<Vec<_>, _>>()?;
    Ok(v)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn setup() -> (tempdir::Dir, PathBuf) {
        let dir = tempdir::Dir::new();
        let db_path = dir.path.join("test.db");
        let mut conn = db::open(&db_path).unwrap();
        db::migrate(&mut conn).unwrap();
        (dir, db_path)
    }

    /// Tiny self-cleaning temp dir, to avoid a dev-dependency.
    mod tempdir {
        pub struct Dir {
            pub path: std::path::PathBuf,
        }
        impl Dir {
            pub fn new() -> Self {
                let path = std::env::temp_dir().join(format!(
                    "noolagam-test-{}-{}",
                    std::process::id(),
                    std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .unwrap()
                        .as_nanos()
                ));
                std::fs::create_dir_all(&path).unwrap();
                Dir { path }
            }
        }
        impl Drop for Dir {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.path);
            }
        }
    }

    fn add_root(db_path: &Path, path: &Path) -> i64 {
        let conn = db::open(db_path).unwrap();
        conn.execute(
            "INSERT INTO library_roots (path, label, created_at) VALUES (?1, 'test', 0)",
            [path.to_string_lossy()],
        )
        .unwrap();
        conn.last_insert_rowid()
    }

    fn count(db_path: &Path, sql: &str) -> i64 {
        db::open(db_path).unwrap().query_row(sql, [], |r| r.get(0)).unwrap()
    }

    #[test]
    fn chapter_files_beside_the_ebook_are_one_audiobook() {
        let (tmp, db_path) = setup();
        let lib = tmp.path.join("lib");
        let book = lib.join("Ponniyin Selvan");
        fs::create_dir_all(&book).unwrap();
        crate::metadata::tests::make_epub(&book.join("Ponniyin Selvan.epub"), "<dc:title>Ponniyin Selvan</dc:title>", None);
        fs::write(book.join("01.mp3"), b"one").unwrap();
        fs::write(book.join("02.mp3"), b"two").unwrap();
        let root = add_root(&db_path, &lib);
        run(&db_path, &[root], &ScanControl::default(), &|_| {}).unwrap();
        assert_eq!(count(&db_path, "SELECT count(*) FROM items WHERE kind = 'audiobook'"), 1);
        assert_eq!(count(&db_path, "SELECT count(*) FROM items WHERE kind = 'ebook'"), 1);
        assert_eq!(
            count(&db_path, "SELECT count(*) FROM item_files x JOIN items i ON i.id = x.item_id WHERE i.kind = 'audiobook'"),
            2
        );
    }

    #[test]
    fn scans_rescans_moves_and_marks_missing() {
        let (tmp, db_path) = setup();
        let lib = tmp.path.join("lib");
        fs::create_dir_all(lib.join("Tamil")).unwrap();
        fs::create_dir_all(lib.join("Moby Dick Audio")).unwrap();
        fs::create_dir_all(lib.join(".hidden")).unwrap();
        crate::metadata::tests::make_epub(
            &lib.join("Tamil").join("Kalki - Ponniyin Selvan (Ponniyin Selvan 1).epub"),
            r#"<dc:title>பொன்னியின் செல்வன்</dc:title><dc:creator>Kalki Krishnamurthy</dc:creator>
               <dc:language>ta</dc:language><dc:subject>Historical</dc:subject>
               <meta name="calibre:series" content="Ponniyin Selvan"/><meta name="calibre:series_index" content="1"/>"#,
            None,
        );
        fs::write(lib.join("notes.txt"), b"ignored").unwrap();
        fs::write(lib.join("Big.pdf"), vec![7u8; 300 * 1024]).unwrap();
        fs::write(lib.join("Moby Dick Audio").join("Track 10.mp3"), b"t10").unwrap();
        fs::write(lib.join("Moby Dick Audio").join("Track 2.mp3"), b"t2").unwrap();
        fs::write(lib.join(".hidden").join("skip.epub"), b"x").unwrap();
        let root = add_root(&db_path, &lib);
        let ctl = ScanControl::default();

        run(&db_path, &[root], &ctl, &|_| {}).unwrap();
        assert_eq!(count(&db_path, "SELECT count(*) FROM files"), 4);
        assert_eq!(count(&db_path, "SELECT count(*) FROM items"), 3); // epub, pdf, 1 audiobook
        assert_eq!(count(&db_path, "SELECT count(*) FROM items WHERE kind = 'audiobook'"), 1);
        assert_eq!(
            count(&db_path, "SELECT track_no FROM item_files JOIN files ON files.id = file_id WHERE rel_path LIKE '%Track 2.mp3'"),
            1
        );
        // Real EPUB metadata wins over the filename guess.
        assert_eq!(count(&db_path, "SELECT count(*) FROM items WHERE title = 'பொன்னியின் செல்வன்' AND series_index = 1 AND language = 'ta'"), 1);
        assert_eq!(count(&db_path, "SELECT count(*) FROM item_people ip JOIN people p ON p.id = ip.person_id WHERE p.name = 'Kalki Krishnamurthy'"), 1);
        assert_eq!(count(&db_path, "SELECT count(*) FROM item_categories ic JOIN categories c ON c.id = ic.category_id WHERE c.name IN ('Tamil', 'Historical', 'Audiobooks')"), 3);
        assert_eq!(count(&db_path, "SELECT count(*) FROM items_fts WHERE items_fts MATCH '\"Krishna\"'"), 1);
        assert_eq!(count(&db_path, "SELECT count(*) FROM files WHERE extract_state IS NULL"), 4);

        // Rescan with no changes keeps everything and reads nothing new.
        let last = std::cell::RefCell::new(Progress::default());
        run(&db_path, &[root], &ctl, &|p| *last.borrow_mut() = p.clone()).unwrap();
        assert_eq!(count(&db_path, "SELECT count(*) FROM files WHERE status = 'ok'"), 4);
        assert_eq!(last.borrow().phase, "done");
        assert_eq!(last.borrow().new + last.borrow().changed, 0);

        // Rename a file: same item, new path.
        let item_before = count(&db_path, "SELECT item_id FROM item_files JOIN files ON files.id = file_id WHERE rel_path = 'Big.pdf'");
        fs::rename(lib.join("Big.pdf"), lib.join("Tamil").join("Renamed.pdf")).unwrap();
        run(&db_path, &[root], &ctl, &|_| {}).unwrap();
        let item_after = count(&db_path, "SELECT item_id FROM item_files JOIN files ON files.id = file_id WHERE rel_path LIKE '%Renamed.pdf' AND status = 'ok'");
        assert_eq!(item_before, item_after);

        // Delete a file: it is marked missing, not removed.
        fs::remove_file(lib.join("Tamil").join("Kalki - Ponniyin Selvan (Ponniyin Selvan 1).epub")).unwrap();
        run(&db_path, &[root], &ctl, &|_| {}).unwrap();
        assert_eq!(count(&db_path, "SELECT count(*) FROM files WHERE status = 'missing'"), 1);
        assert_eq!(count(&db_path, "SELECT count(*) FROM items"), 3);
    }

    #[test]
    fn broken_file_gets_error_badge_and_scan_continues() {
        let (tmp, db_path) = setup();
        let lib = tmp.path.join("lib");
        fs::create_dir_all(&lib).unwrap();
        fs::write(lib.join("Broken.epub"), b"not a zip").unwrap();
        fs::write(lib.join("Fine.cbz"), b"comic").unwrap();
        let root = add_root(&db_path, &lib);
        run(&db_path, &[root], &ScanControl::default(), &|_| {}).unwrap();
        assert_eq!(count(&db_path, "SELECT count(*) FROM items"), 2);
        assert_eq!(count(&db_path, "SELECT count(*) FROM items WHERE badges = 'error'"), 1);
        assert_eq!(count(&db_path, "SELECT count(*) FROM files WHERE status = 'error' AND error IS NOT NULL"), 1);
        assert_eq!(count(&db_path, "SELECT count(*) FROM item_categories ic JOIN categories c ON c.id = ic.category_id WHERE c.name = 'Comics'"), 1);
    }

    #[test]
    fn offline_root_marks_nothing_missing() {
        let (tmp, db_path) = setup();
        let lib = tmp.path.join("gone");
        let root = add_root(&db_path, &lib);
        let conn = db::open(&db_path).unwrap();
        conn.execute(
            "INSERT INTO files (root_id, rel_path, size, mtime, format, added_at) VALUES (?1, 'a.epub', 1, 1, 'epub', 0)",
            [root],
        )
        .unwrap();
        let phase = std::cell::RefCell::new(String::new());
        run(&db_path, &[root], &ScanControl::default(), &|p| *phase.borrow_mut() = p.phase.clone()).unwrap();
        assert_eq!(*phase.borrow(), "offline");
        assert_eq!(count(&db_path, "SELECT count(*) FROM files WHERE status = 'ok'"), 1);
    }
}
