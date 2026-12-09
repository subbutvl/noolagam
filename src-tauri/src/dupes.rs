//! Duplicate finder.
//!
//! - Exact: same size and same sample fingerprint, then confirmed with a hash
//!   of the whole file (only these candidates are read in full).
//! - Likely: same normalised title and first author, different files (EPUB and
//!   PDF of one book, two editions). Audiobooks are only compared with
//!   audiobooks, so a book and its audiobook are never called duplicates.
//!
//! Deleting always goes to the Recycle Bin. Drives without one (USB sticks,
//! network shares) are refused, so nothing is ever deleted for good.

use std::collections::HashMap;
use std::fs::File;
use std::io::Read;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;
use tauri::State;

use crate::commands::AppState;
use crate::db::now;
use crate::error::{Error, Result};
use crate::groups::match_key;

/// xxh3-128 of the whole file, read in 1 MB pieces.
pub fn full_hash(path: &Path, cancel: &AtomicBool) -> Result<Option<String>> {
    use xxhash_rust::xxh3::Xxh3;
    let mut f = File::open(path)?;
    let mut h = Xxh3::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Ok(None);
        }
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(Some(format!("{:032x}", h.digest128())))
}

fn family(kind: &str) -> &'static str {
    if kind == "audiobook" {
        "audio"
    } else {
        "book"
    }
}

fn upsert_set(conn: &Connection, kind: &str, key: &str, members: &[(i64, i64)]) -> Result<()> {
    let id: i64 = match conn.query_row("SELECT id FROM duplicate_sets WHERE match_key = ?1", [key], |r| r.get(0)).optional()? {
        Some(id) => id,
        None => {
            conn.execute(
                "INSERT INTO duplicate_sets (kind, match_key, created_at) VALUES (?1, ?2, ?3)",
                params![kind, key, now()],
            )?;
            conn.last_insert_rowid()
        }
    };
    for (file, item) in members {
        conn.execute(
            "INSERT OR IGNORE INTO duplicate_members (set_id, file_id, item_id) VALUES (?1, ?2, ?3)",
            params![id, file, item],
        )?;
    }
    Ok(())
}

/// Find exact and likely duplicates. Returns the number of open sets.
pub fn detect(conn: &Connection, cancel: &AtomicBool) -> Result<i64> {
    // 1. Exact: candidates share size and fingerprint; confirm with a full hash.
    let cands: Vec<(i64, i64, i64, Option<String>)> = {
        let mut stmt = conn.prepare(
            "SELECT f.id, x.item_id, f.size, f.full_hash FROM files f JOIN item_files x ON x.file_id = f.id
             WHERE f.status <> 'missing' AND f.sample_hash IS NOT NULL AND (f.size, f.sample_hash) IN (
                 SELECT size, sample_hash FROM files WHERE status <> 'missing' AND sample_hash IS NOT NULL
                 GROUP BY size, sample_hash HAVING count(*) > 1)
             ORDER BY f.size DESC",
        )?;
        let v = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?.collect::<std::result::Result<Vec<_>, _>>()?;
        v
    };
    let mut by_hash: HashMap<String, Vec<(i64, i64)>> = HashMap::new();
    for (file, item, _, known) in cands {
        let hash = match known {
            Some(h) => h,
            None => {
                let Ok((path, _)) = crate::reader::file_path(conn, file) else { continue };
                match full_hash(&path, cancel)? {
                    Some(h) => {
                        conn.execute("UPDATE files SET full_hash = ?1 WHERE id = ?2", params![h, file])?;
                        h
                    }
                    None => return open_count(conn), // cancelled
                }
            }
        };
        by_hash.entry(hash).or_default().push((file, item));
    }
    for (hash, members) in &by_hash {
        if members.len() > 1 {
            upsert_set(conn, "exact", &format!("exact:{hash}"), members)?;
        }
    }

    // 2. Likely: same title and first author, different items.
    let rows: Vec<(i64, i64, String, String, Option<String>)> = {
        let mut stmt = conn.prepare(
            "SELECT i.id, f.id, i.kind, i.title,
                    (SELECT p.name FROM item_people ip JOIN people p ON p.id = ip.person_id
                     WHERE ip.item_id = i.id AND ip.role = 'author' ORDER BY ip.position LIMIT 1)
             FROM items i JOIN files f ON f.id = (SELECT file_id FROM item_files WHERE item_id = i.id ORDER BY track_no LIMIT 1)
             WHERE f.status <> 'missing'",
        )?;
        let v = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)))?.collect::<std::result::Result<Vec<_>, _>>()?;
        v
    };
    let mut by_title: HashMap<String, Vec<(i64, i64)>> = HashMap::new();
    for (item, file, kind, title, author) in rows {
        let t = match_key(&title);
        if t.chars().count() < 3 {
            continue;
        }
        let a = author.as_deref().map(match_key).unwrap_or_default();
        by_title.entry(format!("likely:{t}|{a}|{}", family(&kind))).or_default().push((file, item));
    }
    for (key, members) in &by_title {
        if members.len() < 2 {
            continue;
        }
        // Copies that are already an exact set don't need a second listing.
        let mut hashes: Vec<Option<String>> = Vec::new();
        for (file, _) in members {
            hashes.push(conn.query_row("SELECT full_hash FROM files WHERE id = ?1", [file], |r| r.get(0))?);
        }
        let all_same = hashes.iter().all(|h| h.is_some() && *h == hashes[0]);
        if !all_same {
            upsert_set(conn, "likely", key, members)?;
        }
    }
    open_count(conn)
}

/// Sets still needing a decision: two or more files in play and at least one undecided.
const OPEN_SQL: &str = "s.status = 'open'
    AND (SELECT count(*) FROM duplicate_members m JOIN files f ON f.id = m.file_id
         WHERE m.set_id = s.id AND (m.decision IS NULL OR m.decision <> 'not_duplicate') AND f.status <> 'missing') >= 2
    AND EXISTS (SELECT 1 FROM duplicate_members m JOIN files f ON f.id = m.file_id
                WHERE m.set_id = s.id AND m.decision IS NULL AND f.status <> 'missing')";

pub fn open_count(conn: &Connection) -> Result<i64> {
    Ok(conn.query_row(&format!("SELECT count(*) FROM duplicate_sets s WHERE {OPEN_SQL}"), [], |r| r.get(0))?)
}

// ---------- listing ----------

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DupFile {
    pub file_id: i64,
    pub item_id: i64,
    pub title: String,
    pub authors: String,
    pub format: String,
    pub size: i64,
    pub path: String,
    pub pages: Option<i64>,
    pub added_at: i64,
    pub cover: Option<String>,
    pub decision: Option<String>,
    pub online: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DupSet {
    pub id: i64,
    pub kind: String,
    pub files: Vec<DupFile>,
}

pub fn list(conn: &Connection, kind: &str) -> Result<Vec<DupSet>> {
    let ids: Vec<i64> = {
        let mut stmt = conn.prepare(&format!("SELECT s.id FROM duplicate_sets s WHERE s.kind = ?1 AND {OPEN_SQL} ORDER BY s.id"))?;
        let v = stmt.query_map([kind], |r| r.get(0))?.collect::<std::result::Result<Vec<_>, _>>()?;
        v
    };
    let mut out = Vec::new();
    for id in ids {
        let mut stmt = conn.prepare(
            "SELECT m.file_id, m.item_id, i.title,
                    COALESCE((SELECT group_concat(p.name, ', ') FROM item_people ip JOIN people p ON p.id = ip.person_id
                              WHERE ip.item_id = i.id AND ip.role = 'author'), ''),
                    f.format, f.size, r.path, f.rel_path, i.pages_or_duration, f.added_at, f.thumbnail_path, m.decision, f.root_id
             FROM duplicate_members m JOIN files f ON f.id = m.file_id JOIN items i ON i.id = m.item_id
             JOIN library_roots r ON r.id = f.root_id
             WHERE m.set_id = ?1 AND (m.decision IS NULL OR m.decision <> 'not_duplicate') AND f.status <> 'missing'
             ORDER BY f.added_at, f.id",
        )?;
        let files = stmt
            .query_map([id], |r| {
                let root: String = r.get(6)?;
                let rel: String = r.get(7)?;
                Ok((
                    DupFile {
                        file_id: r.get(0)?,
                        item_id: r.get(1)?,
                        title: r.get(2)?,
                        authors: r.get(3)?,
                        format: r.get(4)?,
                        size: r.get(5)?,
                        path: Path::new(&root).join(rel).to_string_lossy().into_owned(),
                        pages: r.get(8)?,
                        added_at: r.get(9)?,
                        cover: r.get(10)?,
                        decision: r.get(11)?,
                        online: false,
                    },
                    r.get::<_, i64>(12)?,
                ))
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        let files = files
            .into_iter()
            .map(|(mut f, root_id)| {
                f.online = crate::scanner::resolve_root_path(conn, root_id).ok().flatten().is_some();
                f
            })
            .collect();
        out.push(DupSet { id, kind: kind.to_string(), files });
    }
    Ok(out)
}

// ---------- Recycle Bin ----------

/// Move one file to the Recycle Bin. Refuses drives that have none.
#[cfg(windows)]
pub fn recycle(path: &Path) -> Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::GetDriveTypeW;
    use windows_sys::Win32::UI::Shell::{
        SHFileOperationW, FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_SILENT, FOF_WANTNUKEWARNING, FO_DELETE, SHFILEOPSTRUCTW,
    };
    const DRIVE_REMOVABLE: u32 = 2;
    const DRIVE_FIXED: u32 = 3;

    let root: Vec<u16> = match path.components().next() {
        Some(std::path::Component::Prefix(p)) => {
            let mut s: Vec<u16> = p.as_os_str().encode_wide().collect();
            s.extend_from_slice(&[b'\\' as u16, 0]);
            s
        }
        _ => return Err(Error::msg("Only files on a drive letter can be deleted.")),
    };
    let kind = unsafe { GetDriveTypeW(root.as_ptr()) };
    if kind == DRIVE_REMOVABLE || kind != DRIVE_FIXED {
        return Err(Error::msg(
            "This drive has no Recycle Bin, so Noolagam won't delete from it. Use Show in Explorer to delete the file yourself.",
        ));
    }
    // Double-null-terminated list of one path.
    let mut from: Vec<u16> = path.as_os_str().encode_wide().collect();
    from.extend_from_slice(&[0, 0]);
    let mut op = SHFILEOPSTRUCTW {
        hwnd: std::ptr::null_mut(),
        wFunc: FO_DELETE,
        pFrom: from.as_ptr(),
        pTo: std::ptr::null(),
        // WANTNUKEWARNING: Windows asks before anything would be deleted for
        // good (for example a file too big for the Recycle Bin).
        fFlags: (FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_WANTNUKEWARNING | FOF_SILENT | FOF_NOERRORUI) as u16,
        fAnyOperationsAborted: 0,
        hNameMappings: std::ptr::null_mut(),
        lpszProgressTitle: std::ptr::null(),
    };
    let rc = unsafe { SHFileOperationW(&mut op) };
    if rc != 0 || op.fAnyOperationsAborted != 0 {
        return Err(Error::msg(format!("Windows couldn't move the file to the Recycle Bin (code {rc}).")));
    }
    if path.exists() {
        return Err(Error::msg("The file is still there; it was not deleted."));
    }
    Ok(())
}

#[cfg(not(windows))]
pub fn recycle(_path: &Path) -> Result<()> {
    Err(Error::msg("Deleting is only supported on Windows."))
}

/// After the file is in the Recycle Bin, forget it. An item left with no
/// files goes too (its notes and position were for this copy).
fn forget_file(conn: &Connection, file_id: i64) -> Result<()> {
    let items: Vec<i64> = {
        let mut stmt = conn.prepare("SELECT item_id FROM item_files WHERE file_id = ?1")?;
        let v = stmt.query_map([file_id], |r| r.get(0))?.collect::<std::result::Result<Vec<_>, _>>()?;
        v
    };
    conn.execute("DELETE FROM files WHERE id = ?1", [file_id])?;
    for item in items {
        let left: i64 = conn.query_row("SELECT count(*) FROM item_files WHERE item_id = ?1", [item], |r| r.get(0))?;
        if left == 0 {
            conn.execute("DELETE FROM items_fts WHERE rowid = ?1", [item])?;
            conn.execute("DELETE FROM items WHERE id = ?1", [item])?;
        }
    }
    Ok(())
}

// ---------- commands ----------

#[tauri::command]
pub async fn find_duplicates(app: tauri::AppHandle) -> Result<i64> {
    use tauri::Manager;
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let conn = crate::db::open(&state.db_path)?;
        detect(&conn, &state.scan.cancel)
    })
    .await
    .map_err(|e| Error::msg(e.to_string()))?
}

#[tauri::command]
pub fn list_duplicates(state: State<'_, AppState>, kind: String) -> Result<Vec<DupSet>> {
    if kind != "exact" && kind != "likely" {
        return Err(Error::msg("Unknown duplicate kind"));
    }
    list(&state.conn(), &kind)
}

/// keep | other_format | not_duplicate | null (undo)
#[tauri::command]
pub fn decide_duplicate(state: State<'_, AppState>, set_id: i64, file_id: i64, decision: Option<String>) -> Result<()> {
    if let Some(d) = &decision {
        if !["keep", "other_format", "not_duplicate"].contains(&d.as_str()) {
            return Err(Error::msg("Unknown decision"));
        }
    }
    state.conn().execute(
        "UPDATE duplicate_members SET decision = ?3 WHERE set_id = ?1 AND file_id = ?2",
        params![set_id, file_id, decision],
    )?;
    Ok(())
}

/// The whole set: "keep both as formats" or "not duplicates".
#[tauri::command]
pub fn resolve_duplicate_set(state: State<'_, AppState>, set_id: i64, how: String) -> Result<()> {
    let conn = state.conn();
    match how.as_str() {
        "formats" => conn.execute(
            "UPDATE duplicate_members SET decision = 'other_format' WHERE set_id = ?1 AND decision IS NULL",
            [set_id],
        )?,
        "ignore" => conn.execute("UPDATE duplicate_sets SET status = 'ignored' WHERE id = ?1", [set_id])?,
        _ => return Err(Error::msg("Unknown action")),
    };
    Ok(())
}

/// Move a duplicate file to the Recycle Bin (never a permanent delete).
#[tauri::command]
pub fn recycle_duplicate(state: State<'_, AppState>, file_id: i64) -> Result<()> {
    let conn = state.conn();
    // Only files listed as duplicates can be deleted from the app.
    let listed: bool = conn.query_row("SELECT EXISTS (SELECT 1 FROM duplicate_members WHERE file_id = ?1)", [file_id], |r| r.get(0))?;
    if !listed {
        return Err(Error::msg("Only duplicate files can be deleted here."));
    }
    let (path, _) = crate::reader::file_path(&conn, file_id)?;
    recycle(&path)?;
    forget_file(&conn, file_id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn exact_and_likely_sets() {
        let dir = std::env::temp_dir().join(format!("noolagam-dupes-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let write = |name: &str, body: &[u8]| {
            let mut f = File::create(dir.join(name)).unwrap();
            f.write_all(body).unwrap();
        };
        write("a.epub", b"same bytes");
        write("b.epub", b"same bytes");
        write("c.pdf", b"other bytes");
        write("d.mp3", b"audio");
        let mut conn = Connection::open_in_memory().unwrap();
        crate::db::migrate(&mut conn).unwrap();
        conn.execute("INSERT INTO library_roots (id, path, created_at) VALUES (1, ?1, 0)", [dir.to_string_lossy()]).unwrap();
        conn.execute_batch(
            "INSERT INTO files (id, root_id, rel_path, size, mtime, sample_hash, format, added_at) VALUES
               (1, 1, 'a.epub', 10, 0, 'h1', 'epub', 0), (2, 1, 'b.epub', 10, 0, 'h1', 'epub', 0),
               (3, 1, 'c.pdf', 11, 0, 'h2', 'pdf', 0), (4, 1, 'd.mp3', 5, 0, 'h3', 'mp3', 0);
             INSERT INTO items (id, kind, title, sort_title, added_at) VALUES
               (1, 'ebook', 'The Hobbit', 'hobbit', 0), (2, 'ebook', 'Hobbit, The', 'hobbit', 0),
               (3, 'ebook', 'The Hobbit', 'hobbit', 0), (4, 'audiobook', 'The Hobbit', 'hobbit', 0);
             INSERT INTO item_files (item_id, file_id) VALUES (1, 1), (2, 2), (3, 3), (4, 4);",
        )
        .unwrap();
        let cancel = AtomicBool::new(false);
        assert_eq!(detect(&conn, &cancel).unwrap(), 2);
        let exact = list(&conn, "exact").unwrap();
        assert_eq!(exact.len(), 1);
        assert_eq!(exact[0].files.iter().map(|f| f.file_id).collect::<Vec<_>>(), vec![1, 2]);
        // EPUB and PDF of "The Hobbit" are likely; the audiobook is not.
        let likely = list(&conn, "likely").unwrap();
        assert_eq!(likely.len(), 1);
        assert_eq!(likely[0].files.iter().map(|f| f.file_id).collect::<Vec<_>>(), vec![1, 3]);

        // Decisions survive a second detection, and a decided set closes.
        let set = likely[0].id;
        conn.execute("UPDATE duplicate_members SET decision = 'other_format' WHERE set_id = ?1", [set]).unwrap();
        assert_eq!(detect(&conn, &cancel).unwrap(), 1);
        // Not a duplicate takes a file out of the set for good.
        conn.execute("UPDATE duplicate_members SET decision = 'not_duplicate' WHERE file_id = 2", []).unwrap();
        assert_eq!(detect(&conn, &cancel).unwrap(), 0);
        forget_file(&conn, 2).unwrap();
        let items: i64 = conn.query_row("SELECT count(*) FROM items", [], |r| r.get(0)).unwrap();
        assert_eq!(items, 3);
        std::fs::remove_dir_all(&dir).ok();
    }
}
