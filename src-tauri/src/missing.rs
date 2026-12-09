//! Books whose files are gone: purge them from the library, or point a
//! missing file at where it is now (Locate file).

use std::path::{Path, PathBuf};

use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;
use tauri::State;

use crate::commands::AppState;
use crate::error::{Error, Result};

/// Items whose every file is missing (a drive that is offline marks nothing missing).
const GONE: &str = "SELECT i.id FROM items i WHERE EXISTS (SELECT 1 FROM item_files x WHERE x.item_id = i.id)
    AND NOT EXISTS (SELECT 1 FROM item_files x JOIN files f ON f.id = x.file_id WHERE x.item_id = i.id AND f.status <> 'missing')";

#[derive(Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct PurgeInfo {
    pub books: i64,
    pub notes: i64,
    pub bookmarks: i64,
    pub links: i64,
    pub rated: i64,
}

pub fn info(conn: &Connection) -> Result<PurgeInfo> {
    Ok(conn.query_row(
        &format!(
            "WITH gone AS ({GONE}) SELECT
               (SELECT count(*) FROM gone),
               (SELECT count(*) FROM notes WHERE item_id IN gone),
               (SELECT count(*) FROM paired_bookmarks pb JOIN media_links ml ON ml.id = pb.link_id
                 WHERE ml.ebook_item_id IN gone OR ml.audio_item_id IN gone),
               (SELECT count(*) FROM media_links WHERE ebook_item_id IN gone OR audio_item_id IN gone),
               (SELECT count(*) FROM items WHERE id IN gone AND rating IS NOT NULL)"
        ),
        [],
        |r| Ok(PurgeInfo { books: r.get(0)?, notes: r.get(1)?, bookmarks: r.get(2)?, links: r.get(3)?, rated: r.get(4)? }),
    )?)
}

/// Removes missing books and their file rows. Returns how many books went.
pub fn purge(conn: &mut Connection) -> Result<i64> {
    let tx = conn.transaction()?;
    tx.execute(&format!("CREATE TEMP TABLE purge_ids AS {GONE}"), [])?;
    tx.execute(
        "DELETE FROM files WHERE id IN (SELECT file_id FROM item_files WHERE item_id IN (SELECT id FROM purge_ids))",
        [],
    )?;
    // Links and their bookmarks have no cascade from items.
    tx.execute(
        "DELETE FROM paired_bookmarks WHERE link_id IN (SELECT id FROM media_links
           WHERE ebook_item_id IN (SELECT id FROM purge_ids) OR audio_item_id IN (SELECT id FROM purge_ids))",
        [],
    )?;
    tx.execute(
        "DELETE FROM media_links WHERE ebook_item_id IN (SELECT id FROM purge_ids) OR audio_item_id IN (SELECT id FROM purge_ids)",
        [],
    )?;
    let n = tx.execute("DELETE FROM items WHERE id IN (SELECT id FROM purge_ids)", [])? as i64;
    tx.execute("DELETE FROM items_fts WHERE rowid IN (SELECT id FROM purge_ids)", []).ok();
    tx.execute("DROP TABLE purge_ids", [])?;
    // Groups left with no members go too.
    tx.execute("DELETE FROM groups WHERE NOT EXISTS (SELECT 1 FROM group_members m WHERE m.group_id = groups.id)", [])?;
    tx.commit()?;
    Ok(n)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Located {
    /// false: the picked file's fingerprint differs, so nothing was changed yet.
    pub matched: bool,
    pub done: bool,
}

/// The library folder a path is inside, and the path relative to it.
fn in_root(conn: &Connection, path: &Path) -> Result<Option<(i64, String)>> {
    let roots: Vec<(i64, String)> = {
        let mut stmt = conn.prepare("SELECT id, path FROM library_roots")?;
        let v = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<std::result::Result<Vec<_>, _>>()?;
        v
    };
    // The picker gives backslashes, but accept either.
    let full = path.to_string_lossy().replace('/', "\\");
    let mut best: Option<(i64, String, usize)> = None;
    for (id, root) in roots {
        let r = root.replace('/', "\\").trim_end_matches('\\').to_string();
        let prefix_ok = full.get(..r.len()).is_some_and(|p| p.eq_ignore_ascii_case(&r));
        if prefix_ok && full.len() > r.len() + 1 && full.as_bytes()[r.len()] == b'\\' {
            let rel = full[r.len() + 1..].to_string();
            if best.as_ref().is_none_or(|b| r.len() > b.2) {
                best = Some((id, rel, r.len()));
            }
        }
    }
    Ok(best.map(|(id, rel, _)| (id, rel)))
}

pub fn locate(conn: &mut Connection, file_id: i64, path: &Path, force: bool) -> Result<Located> {
    let meta = std::fs::metadata(path).map_err(|_| Error::msg("That file can't be read."))?;
    let (root_id, rel) = in_root(conn, path)?
        .ok_or_else(|| Error::msg("That file isn't inside one of your library folders. Add its folder in Settings first."))?;
    let (old_hash, old_format): (Option<String>, String) =
        conn.query_row("SELECT sample_hash, format FROM files WHERE id = ?1", [file_id], |r| Ok((r.get(0)?, r.get(1)?)))?;
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_lowercase();
    if ext != old_format {
        return Err(Error::msg(format!("Pick a .{old_format} file.")));
    }
    let hash = crate::scanner::fingerprint(path, meta.len())?;
    let matched = old_hash.as_deref() == Some(hash.as_str());
    if !matched && !force {
        return Ok(Located { matched, done: false });
    }
    let mtime = meta.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs() as i64).unwrap_or(0);
    let tx = conn.transaction()?;
    // A scan may already have added this path as a separate book; fold it in.
    let other: Option<i64> = tx
        .query_row("SELECT id FROM files WHERE root_id = ?1 AND rel_path = ?2 AND id <> ?3", params![root_id, rel, file_id], |r| r.get(0))
        .optional()?;
    if let Some(other) = other {
        let orphan: Option<i64> = tx
            .query_row(
                "SELECT x.item_id FROM item_files x WHERE x.file_id = ?1
                   AND (SELECT count(*) FROM item_files y WHERE y.item_id = x.item_id) = 1",
                [other],
                |r| r.get(0),
            )
            .optional()?;
        tx.execute("DELETE FROM files WHERE id = ?1", [other])?;
        if let Some(item) = orphan {
            tx.execute("DELETE FROM items WHERE id = ?1", [item])?;
        }
    }
    tx.execute(
        "UPDATE files SET root_id = ?1, rel_path = ?2, size = ?3, mtime = ?4, sample_hash = ?5, status = 'ok', error = NULL,
                full_hash = CASE WHEN ?6 THEN full_hash END,
                extract_state = CASE WHEN ?6 THEN extract_state END,
                thumbnail_path = CASE WHEN ?6 THEN thumbnail_path END
         WHERE id = ?7",
        params![root_id, rel, meta.len() as i64, mtime, hash, matched, file_id],
    )?;
    tx.commit()?;
    let item: i64 = conn.query_row("SELECT item_id FROM item_files WHERE file_id = ?1", [file_id], |r| r.get(0))?;
    crate::catalog::reindex(conn, item)?;
    Ok(Located { matched, done: true })
}

#[tauri::command]
pub fn missing_info(state: State<'_, AppState>) -> Result<PurgeInfo> {
    info(&state.conn())
}

#[tauri::command]
pub fn purge_missing(state: State<'_, AppState>) -> Result<i64> {
    if state.scan.running.load(std::sync::atomic::Ordering::SeqCst) {
        return Err(Error::msg("A scan is running. Wait for it to finish, then try again."));
    }
    let mut conn = state.conn();
    // A safety copy first, so a purge can be undone from Settings → Backup.
    crate::backup::auto(&conn, &state.data_dir, "purge", true)?;
    purge(&mut conn)
}

#[tauri::command]
pub fn locate_file(state: State<'_, AppState>, file_id: i64, path: String, force: bool) -> Result<Located> {
    locate(&mut state.conn(), file_id, &PathBuf::from(path), force)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn purge_and_locate() {
        let dir = std::env::temp_dir().join(format!("noolagam-missing-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("lib").join("moved")).unwrap();
        let book = dir.join("lib").join("moved").join("a.epub");
        std::fs::write(&book, b"epub bytes").unwrap();
        let hash = crate::scanner::fingerprint(&book, 10).unwrap();

        let mut c = Connection::open_in_memory().unwrap();
        crate::db::migrate(&mut c).unwrap();
        c.execute("INSERT INTO library_roots (id, path, label, created_at) VALUES (1, ?1, 'lib', 0)", [dir.join("lib").to_string_lossy()]).unwrap();
        c.execute_batch(&format!(
            "INSERT INTO items (id, kind, title, sort_title, added_at) VALUES (1, 'ebook', 'Gone', 'g', 0), (2, 'ebook', 'Moved', 'm', 0),
               (3, 'ebook', 'Here', 'h', 0), (4, 'audiobook', 'Tape', 't', 0);
             INSERT INTO files (id, root_id, rel_path, size, mtime, format, status, sample_hash, added_at) VALUES
               (1, 1, 'gone.epub', 5, 0, 'epub', 'missing', 'x', 0), (2, 1, 'a.epub', 10, 0, 'epub', 'missing', '{hash}', 0),
               (3, 1, 'here.epub', 5, 0, 'epub', 'ok', 'y', 0), (4, 1, 't1.mp3', 5, 0, 'mp3', 'missing', 'z', 0), (5, 1, 't2.mp3', 5, 0, 'mp3', 'ok', 'w', 0);
             INSERT INTO item_files (item_id, file_id, track_no) VALUES (1, 1, 0), (2, 2, 0), (3, 3, 0), (4, 4, 1), (4, 5, 2);
             INSERT INTO notes (item_id, kind, locator, created_at, updated_at) VALUES (1, 'bookmark', 'x', 0, 0);"
        ))
        .unwrap();

        // Locate the moved book: same fingerprint, so it just relinks.
        let r = locate(&mut c, 2, &book, false).unwrap();
        assert!(r.matched && r.done);
        let (rel, st): (String, String) = c.query_row("SELECT rel_path, status FROM files WHERE id = 2", [], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
        assert_eq!((rel.as_str(), st.as_str()), ("moved\\a.epub", "ok"));
        // A different file asks first; outside the library is refused.
        std::fs::write(dir.join("lib").join("other.epub"), b"something else").unwrap();
        c.execute("UPDATE files SET status = 'missing' WHERE id = 2", []).unwrap();
        let r = locate(&mut c, 2, &dir.join("lib").join("other.epub"), false).unwrap();
        assert!(!r.matched && !r.done);
        // Forward slashes work too.
        let fwd = book.to_string_lossy().replace('\\', "/");
        assert!(locate(&mut c, 2, Path::new(&fwd), false).unwrap().done);
        c.execute("UPDATE files SET status = 'missing' WHERE id = 2", []).unwrap();
        std::fs::write(dir.join("outside.epub"), b"x").unwrap();
        assert!(locate(&mut c, 2, &dir.join("outside.epub"), true).is_err());
        locate(&mut c, 2, &book, false).unwrap();

        // Purge takes only books with every file missing: not the half-missing audiobook.
        let i = info(&c).unwrap();
        assert_eq!((i.books, i.notes), (1, 1));
        assert_eq!(purge(&mut c).unwrap(), 1);
        let left: Vec<i64> = c.prepare("SELECT id FROM items ORDER BY id").unwrap().query_map([], |r| r.get(0)).unwrap().map(|r| r.unwrap()).collect();
        assert_eq!(left, vec![2, 3, 4]);
        assert_eq!(c.query_row("SELECT count(*) FROM files WHERE id = 1", [], |r| r.get::<_, i64>(0)).unwrap(), 0);
        drop(c);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
