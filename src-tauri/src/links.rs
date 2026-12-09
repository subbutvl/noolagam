//! Read and listen: an ebook linked by hand to one or more audiobooks, and
//! paired bookmarks (audio time plus ebook position) saved on every pause.

use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use tauri::State;

use crate::commands::AppState;
use crate::db::now;
use crate::error::{Error, Result};

/// Automatic bookmarks kept per link (named ones are never trimmed).
const AUTO_KEEP: i64 = 30;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Side {
    pub item_id: i64,
    pub title: String,
    pub people: String,
    pub cover: Option<String>,
    pub available: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Link {
    pub id: i64,
    pub active: bool,
    pub ebook: Side,
    pub audio: Side,
}

fn side(conn: &Connection, item_id: i64, role: &str) -> Result<Side> {
    Ok(conn.query_row(
        "SELECT i.title,
                COALESCE((SELECT group_concat(p.name, ', ') FROM item_people ip JOIN people p ON p.id = ip.person_id
                          WHERE ip.item_id = i.id AND ip.role = ?2), ''),
                (SELECT f.thumbnail_path FROM item_files x JOIN files f ON f.id = x.file_id WHERE x.item_id = i.id ORDER BY x.track_no LIMIT 1),
                EXISTS (SELECT 1 FROM item_files x JOIN files f ON f.id = x.file_id WHERE x.item_id = i.id AND f.status <> 'missing')
         FROM items i WHERE i.id = ?1",
        params![item_id, role],
        |r| Ok(Side { item_id, title: r.get(0)?, people: r.get(1)?, cover: r.get(2)?, available: r.get(3)? }),
    )?)
}

pub fn for_item(conn: &Connection, item_id: i64) -> Result<Vec<Link>> {
    let rows: Vec<(i64, i64, i64, bool)> = {
        let mut stmt = conn.prepare(
            "SELECT id, ebook_item_id, audio_item_id, active FROM media_links
             WHERE ebook_item_id = ?1 OR audio_item_id = ?1 ORDER BY active DESC, created_at",
        )?;
        let v = stmt.query_map([item_id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?.collect::<std::result::Result<Vec<_>, _>>()?;
        v
    };
    rows.into_iter()
        .map(|(id, e, a, active)| Ok(Link { id, active, ebook: side(conn, e, "author")?, audio: side(conn, a, "narrator")? }))
        .collect()
}

pub fn link(conn: &Connection, a: i64, b: i64) -> Result<i64> {
    let kind = |id: i64| -> Result<String> { Ok(conn.query_row("SELECT kind FROM items WHERE id = ?1", [id], |r| r.get(0))?) };
    let (ka, kb) = (kind(a)?, kind(b)?);
    let (ebook, audio) = match (ka == "audiobook", kb == "audiobook") {
        (false, true) => (a, b),
        (true, false) => (b, a),
        _ => return Err(Error::msg("Link an ebook to an audiobook.")),
    };
    conn.execute(
        "INSERT INTO media_links (ebook_item_id, audio_item_id, created_at) VALUES (?1, ?2, ?3)
         ON CONFLICT(ebook_item_id, audio_item_id) DO UPDATE SET active = 1",
        params![ebook, audio, now()],
    )?;
    Ok(conn.query_row(
        "SELECT id FROM media_links WHERE ebook_item_id = ?1 AND audio_item_id = ?2",
        params![ebook, audio],
        |r| r.get(0),
    )?)
}

#[derive(Serialize, Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Paired {
    #[serde(default)]
    pub id: i64,
    pub link_id: i64,
    pub audio_seconds: f64,
    pub audio_chapter: Option<String>,
    pub ebook_locator: String,
    pub ebook_label: Option<String>,
    pub name: Option<String>,
    /// auto (saved on pause) or manual (named by Subbu)
    pub kind: String,
    #[serde(default)]
    pub created_at: i64,
}

pub fn add_paired(conn: &Connection, p: &Paired) -> Result<i64> {
    if p.kind != "auto" && p.kind != "manual" {
        return Err(Error::msg("Unknown bookmark kind"));
    }
    if p.ebook_locator.trim().is_empty() || !p.audio_seconds.is_finite() || p.audio_seconds < 0.0 {
        return Err(Error::msg("This bookmark has no position."));
    }
    let name = p.name.as_ref().map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
    // A pause right after the last one at the same spot isn't worth a new row.
    if p.kind == "auto" {
        let last: Option<(f64, String)> = conn
            .query_row(
                "SELECT audio_seconds, ebook_locator FROM paired_bookmarks WHERE link_id = ?1 AND kind = 'auto'
                 ORDER BY created_at DESC, id DESC LIMIT 1",
                [p.link_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        if let Some((secs, loc)) = last {
            if (secs - p.audio_seconds).abs() < 2.0 && loc == p.ebook_locator {
                return Ok(0);
            }
        }
    }
    conn.execute(
        "INSERT INTO paired_bookmarks (link_id, audio_seconds, audio_chapter, ebook_locator, ebook_label, name, kind, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![p.link_id, p.audio_seconds, p.audio_chapter, p.ebook_locator, p.ebook_label, name, p.kind, now()],
    )?;
    let id = conn.last_insert_rowid();
    conn.execute(
        "DELETE FROM paired_bookmarks WHERE link_id = ?1 AND kind = 'auto' AND id NOT IN (
           SELECT id FROM paired_bookmarks WHERE link_id = ?1 AND kind = 'auto' ORDER BY created_at DESC, id DESC LIMIT ?2)",
        params![p.link_id, AUTO_KEEP],
    )?;
    Ok(id)
}

pub fn list_paired(conn: &Connection, link_id: i64) -> Result<Vec<Paired>> {
    let mut stmt = conn.prepare(
        "SELECT id, link_id, audio_seconds, audio_chapter, ebook_locator, ebook_label, name, kind, created_at
         FROM paired_bookmarks WHERE link_id = ?1 ORDER BY created_at DESC, id DESC",
    )?;
    let v = stmt
        .query_map([link_id], |r| {
            Ok(Paired {
                id: r.get(0)?,
                link_id: r.get(1)?,
                audio_seconds: r.get(2)?,
                audio_chapter: r.get(3)?,
                ebook_locator: r.get(4)?,
                ebook_label: r.get(5)?,
                name: r.get(6)?,
                kind: r.get(7)?,
                created_at: r.get(8)?,
            })
        })?
        .collect::<std::result::Result<Vec<_>, _>>()?;
    Ok(v)
}

#[tauri::command]
pub fn links_for_item(state: State<'_, AppState>, item_id: i64) -> Result<Vec<Link>> {
    for_item(&state.conn(), item_id)
}

#[tauri::command]
pub fn link_items(state: State<'_, AppState>, a: i64, b: i64) -> Result<i64> {
    link(&state.conn(), a, b)
}

/// Stops opening both together; the paired bookmarks are kept.
#[tauri::command]
pub fn unlink_items(state: State<'_, AppState>, link_id: i64) -> Result<()> {
    state.conn().execute("UPDATE media_links SET active = 0 WHERE id = ?1", [link_id])?;
    Ok(())
}

#[tauri::command]
pub fn add_paired_bookmark(state: State<'_, AppState>, bookmark: Paired) -> Result<i64> {
    add_paired(&state.conn(), &bookmark)
}

#[tauri::command]
pub fn list_paired_bookmarks(state: State<'_, AppState>, link_id: i64) -> Result<Vec<Paired>> {
    list_paired(&state.conn(), link_id)
}

#[tauri::command]
pub fn delete_paired_bookmark(state: State<'_, AppState>, id: i64) -> Result<()> {
    state.conn().execute("DELETE FROM paired_bookmarks WHERE id = ?1", [id])?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn link_and_pair() {
        let mut conn = Connection::open_in_memory().unwrap();
        crate::db::migrate(&mut conn).unwrap();
        conn.execute_batch(
            "INSERT INTO items (id, kind, title, sort_title, added_at) VALUES
               (1, 'ebook', 'Book', 'b', 0), (2, 'audiobook', 'Book (Narrator A)', 'b', 0),
               (3, 'audiobook', 'Book (Narrator B)', 'b', 0), (4, 'ebook', 'Other', 'o', 0);",
        )
        .unwrap();
        // Either order works; two narrators are allowed; two ebooks are not.
        let l1 = link(&conn, 2, 1).unwrap();
        let l2 = link(&conn, 1, 3).unwrap();
        assert_ne!(l1, l2);
        assert!(link(&conn, 1, 4).is_err());
        assert_eq!(for_item(&conn, 1).unwrap().len(), 2);
        assert_eq!(for_item(&conn, 2).unwrap()[0].ebook.item_id, 1);

        let p = |secs: f64, loc: &str, kind: &str| Paired {
            id: 0,
            link_id: l1,
            audio_seconds: secs,
            audio_chapter: Some("Ch 1".into()),
            ebook_locator: loc.into(),
            ebook_label: None,
            name: None,
            kind: kind.into(),
            created_at: 0,
        };
        assert!(add_paired(&conn, &p(10.0, "page:3", "auto")).unwrap() > 0);
        // Pausing again at the same spot adds nothing.
        assert_eq!(add_paired(&conn, &p(11.0, "page:3", "auto")).unwrap(), 0);
        for i in 0..40 {
            add_paired(&conn, &p(100.0 + i as f64 * 10.0, &format!("page:{i}"), "auto")).unwrap();
        }
        add_paired(&conn, &p(5.0, "page:1", "manual")).unwrap();
        let all = list_paired(&conn, l1).unwrap();
        assert_eq!(all.iter().filter(|b| b.kind == "auto").count() as i64, AUTO_KEEP);
        assert_eq!(all.iter().filter(|b| b.kind == "manual").count(), 1);
        assert!(add_paired(&conn, &p(f64::NAN, "page:1", "auto")).is_err());

        // Unlink keeps bookmarks; relinking brings the same link back.
        conn.execute("UPDATE media_links SET active = 0 WHERE id = ?1", [l1]).unwrap();
        assert_eq!(list_paired(&conn, l1).unwrap().len(), all.len());
        assert_eq!(link(&conn, 1, 2).unwrap(), l1);
        assert!(for_item(&conn, 1).unwrap().iter().all(|l| l.active));
    }
}
