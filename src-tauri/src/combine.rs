//! Combine audiobook items (for example one item per chapter file) into one
//! audiobook, so it plays continuously, keeps one position and can be linked
//! to its ebook. Times saved on the old items are moved to the new timeline.

use rusqlite::{params, Connection, OptionalExtension};
use tauri::State;

use crate::commands::AppState;
use crate::error::{Error, Result};

/// Length of an item in seconds: its files' cached durations when all are
/// known, otherwise what the scan read from the tags.
fn duration(conn: &Connection, item_id: i64) -> Result<f64> {
    let (files, known, ms): (i64, i64, i64) = conn.query_row(
        "SELECT count(*), count(f.duration_ms), COALESCE(sum(f.duration_ms), 0)
         FROM item_files x JOIN files f ON f.id = x.file_id WHERE x.item_id = ?1",
        [item_id],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )?;
    if files > 0 && files == known {
        return Ok(ms as f64 / 1000.0);
    }
    let secs: Option<i64> = conn.query_row("SELECT pages_or_duration FROM items WHERE id = ?1", [item_id], |r| r.get(0))?;
    Ok(secs.unwrap_or(0) as f64)
}

fn shift(locator: &str, by: f64) -> Option<String> {
    locator.parse::<f64>().ok().map(|s| format!("{:.1}", s + by))
}

/// Combines `item_ids`, in this order, into the first one. Returns its id.
pub fn combine(conn: &mut Connection, item_ids: &[i64], title: Option<&str>) -> Result<i64> {
    let mut ids: Vec<i64> = Vec::new();
    for id in item_ids {
        if !ids.contains(id) {
            ids.push(*id);
        }
    }
    if ids.len() < 2 {
        return Err(Error::msg("Pick at least two audiobooks to combine."));
    }
    let tx = conn.transaction()?;
    for id in &ids {
        let kind: Option<String> = tx.query_row("SELECT kind FROM items WHERE id = ?1", [id], |r| r.get(0)).optional()?;
        match kind.as_deref() {
            Some("audiobook") => {}
            Some(_) => return Err(Error::msg("Only audiobooks can be combined. Remove the ebooks from the selection.")),
            None => return Err(Error::msg("One of these books is no longer in the library.")),
        }
    }
    let target = ids[0];
    let mut offset = 0.0;
    let mut track = 0i64;
    let mut total = 0.0;
    let mut best_pos: Option<(i64, String, i64)> = None; // updated_at, locator, from item
    for (n, id) in ids.iter().enumerate() {
        let dur = duration(&tx, *id)?;
        // Renumber this item's files after the ones before it.
        let files: Vec<i64> = {
            let mut stmt = tx.prepare("SELECT file_id FROM item_files WHERE item_id = ?1 ORDER BY track_no, file_id")?;
            let v = stmt.query_map([id], |r| r.get(0))?.collect::<std::result::Result<Vec<_>, _>>()?;
            v
        };
        for f in files {
            track += 1;
            tx.execute("UPDATE item_files SET item_id = ?1, track_no = ?2 WHERE file_id = ?3", params![target, track, f])?;
        }
        // Times saved against this item move along by everything before it.
        let pos: Option<(String, i64)> = tx
            .query_row("SELECT locator, updated_at FROM positions WHERE item_id = ?1", [id], |r| Ok((r.get(0)?, r.get(1)?)))
            .optional()?;
        if let Some((loc, at)) = pos {
            if let Some(l) = shift(&loc, offset) {
                if best_pos.as_ref().is_none_or(|b| at > b.0) {
                    best_pos = Some((at, l, *id));
                }
            }
        }
        if n > 0 {
            let notes: Vec<(i64, String)> = {
                let mut stmt = tx.prepare("SELECT id, locator FROM notes WHERE item_id = ?1")?;
                let v = stmt.query_map([id], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<std::result::Result<Vec<_>, _>>()?;
                v
            };
            for (note, loc) in notes {
                tx.execute(
                    "UPDATE notes SET item_id = ?1, locator = ?2 WHERE id = ?3",
                    params![target, shift(&loc, offset).unwrap_or(loc), note],
                )?;
            }
            tx.execute("UPDATE paired_bookmarks SET audio_seconds = audio_seconds + ?1 WHERE link_id IN (SELECT id FROM media_links WHERE audio_item_id = ?2)", params![offset, id])?;
            // A link the target already has keeps the target's; the rest move.
            tx.execute("UPDATE OR IGNORE media_links SET audio_item_id = ?1 WHERE audio_item_id = ?2", params![target, id])?;
            tx.execute("UPDATE sessions SET item_id = ?1 WHERE item_id = ?2", params![target, id])?;
            tx.execute("UPDATE OR IGNORE adaptations SET item_id = ?1 WHERE item_id = ?2", params![target, id])?;
            tx.execute(
                "INSERT OR IGNORE INTO item_categories (item_id, category_id) SELECT ?1, category_id FROM item_categories WHERE item_id = ?2",
                params![target, id],
            )?;
        }
        offset += dur;
        total += dur;
    }
    if let Some((at, loc, _)) = best_pos {
        tx.execute(
            "INSERT INTO positions (item_id, locator, percent, updated_at) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(item_id) DO UPDATE SET locator = ?2, percent = ?3, updated_at = ?4",
            params![target, loc, if total > 0.0 { loc.parse::<f64>().map(|s| (s / total).min(1.0)).ok() } else { None }, at],
        )?;
    }
    // Groups that held only these items are no longer needed.
    let others = ids[1..].iter().map(|i| i.to_string()).collect::<Vec<_>>().join(",");
    tx.execute(&format!("DELETE FROM items WHERE id IN ({others})"), [])?;
    tx.execute(&format!("DELETE FROM items_fts WHERE rowid IN ({others})"), []).ok();
    tx.execute(
        "DELETE FROM groups WHERE id IN (SELECT group_id FROM group_members WHERE item_id = ?1)
           AND (SELECT count(*) FROM group_members m WHERE m.group_id = groups.id) < 2",
        [target],
    )?;
    tx.execute("UPDATE items SET pages_or_duration = ?1 WHERE id = ?2", params![total.round() as i64, target])?;
    if let Some(t) = title.map(str::trim).filter(|t| !t.is_empty()) {
        tx.execute("UPDATE items SET title = ?1, sort_title = ?2 WHERE id = ?3", params![t, crate::names::sort_title(t), target])?;
        tx.execute("INSERT OR IGNORE INTO edited_fields (item_id, field) VALUES (?1, 'title')", [target])?;
    }
    crate::catalog::reindex(&tx, target)?;
    tx.commit()?;
    Ok(target)
}

#[tauri::command]
pub fn combine_audiobooks(state: State<'_, AppState>, item_ids: Vec<i64>, title: Option<String>) -> Result<i64> {
    if state.scan.running.load(std::sync::atomic::Ordering::SeqCst) {
        return Err(Error::msg("A scan is running. Wait for it to finish, then try again."));
    }
    combine(&mut state.conn(), &item_ids, title.as_deref())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn combines_chapters_in_order() {
        let mut c = Connection::open_in_memory().unwrap();
        crate::db::migrate(&mut c).unwrap();
        c.execute_batch(
            "INSERT INTO library_roots (id, path, label, created_at) VALUES (1, 'C:\\a', 'a', 0);
             INSERT INTO items (id, kind, title, sort_title, pages_or_duration, added_at) VALUES
               (1, 'audiobook', 'Chapter 1', 'c1', 600, 0), (2, 'audiobook', 'Chapter 2', 'c2', 900, 0),
               (3, 'audiobook', 'Chapter 3', 'c3', 300, 0), (9, 'ebook', 'The Book', 'b', NULL, 0);
             INSERT INTO files (id, root_id, rel_path, size, mtime, format, duration_ms, added_at) VALUES
               (1, 1, 'c1.mp3', 1, 0, 'mp3', 600000, 0), (2, 1, 'c2.mp3', 1, 0, 'mp3', NULL, 0), (3, 1, 'c3.mp3', 1, 0, 'mp3', 300000, 0);
             INSERT INTO item_files (item_id, file_id, track_no) VALUES (1, 1, 0), (2, 2, 0), (3, 3, 0);
             INSERT INTO positions (item_id, locator, percent, updated_at) VALUES (1, '100.0', 0.1, 5), (2, '30.0', 0.1, 9);
             INSERT INTO notes (item_id, kind, locator, created_at, updated_at) VALUES (3, 'bookmark', '12.0', 0, 0);
             INSERT INTO media_links (id, ebook_item_id, audio_item_id, created_at) VALUES (1, 9, 2, 0);
             INSERT INTO paired_bookmarks (link_id, audio_seconds, ebook_locator, kind, created_at) VALUES (1, 30.0, 'page:4', 'auto', 0);
             INSERT INTO groups (id, type, name, source, status, created_at) VALUES (1, 'series', 'The Book chapters', 'manual', 'accepted', 0);
             INSERT INTO group_members (group_id, item_id, position) VALUES (1, 1, 1), (1, 2, 2), (1, 3, 3);",
        )
        .unwrap();
        // Order given by the group: 1, 2, 3.
        assert!(combine(&mut c, &[1, 9], None).is_err(), "an ebook can't be combined");
        assert_eq!(combine(&mut c, &[1, 2, 3], Some("The Book")).unwrap(), 1);
        let tracks: Vec<(i64, i64)> = c.prepare("SELECT file_id, track_no FROM item_files WHERE item_id = 1 ORDER BY track_no").unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?))).unwrap().map(|r| r.unwrap()).collect();
        assert_eq!(tracks, vec![(1, 1), (2, 2), (3, 3)]);
        let (title, total): (String, i64) = c.query_row("SELECT title, pages_or_duration FROM items WHERE id = 1", [], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
        assert_eq!((title.as_str(), total), ("The Book", 1800));
        assert_eq!(c.query_row("SELECT count(*) FROM items WHERE kind = 'audiobook'", [], |r| r.get::<_, i64>(0)).unwrap(), 1);
        // The newest position (chapter 2 at 0:30) is now 600 + 30 into the whole book.
        let pos: String = c.query_row("SELECT locator FROM positions WHERE item_id = 1", [], |r| r.get(0)).unwrap();
        assert_eq!(pos, "630.0");
        // Chapter 3's bookmark at 0:12 sits after 600 + 900 seconds.
        let note: (i64, String) = c.query_row("SELECT item_id, locator FROM notes", [], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
        assert_eq!(note, (1, "1512.0".to_string()));
        // The ebook link moved over with its paired bookmark shifted.
        let (audio, secs): (i64, f64) = c.query_row(
            "SELECT ml.audio_item_id, pb.audio_seconds FROM media_links ml JOIN paired_bookmarks pb ON pb.link_id = ml.id", [], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
        assert_eq!((audio, secs), (1, 630.0));
        // The group of chapters is gone now that they are one book.
        assert_eq!(c.query_row("SELECT count(*) FROM groups", [], |r| r.get::<_, i64>(0)).unwrap(), 0);
    }
}
