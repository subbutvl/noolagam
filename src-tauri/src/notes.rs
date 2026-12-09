//! Highlights and bookmarks.

use rusqlite::params;
use serde::{Deserialize, Serialize};
use tauri::State;

use crate::commands::AppState;
use crate::error::{Error, Result};

const COLORS: &[&str] = &["yellow", "green", "blue", "pink"];

#[derive(Serialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Note {
    pub id: i64,
    pub item_id: i64,
    pub kind: String,
    pub locator: String,
    pub label: Option<String>,
    pub quote: Option<String>,
    pub note: Option<String>,
    pub color: String,
    pub percent: Option<f64>,
    pub created_at: i64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NewNote {
    pub item_id: i64,
    pub kind: String,
    pub locator: String,
    pub label: Option<String>,
    pub quote: Option<String>,
    pub note: Option<String>,
    pub color: Option<String>,
    pub percent: Option<f64>,
}

fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

fn clean(s: Option<String>) -> Option<String> {
    s.map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
}

fn check_color(c: &str) -> Result<()> {
    if COLORS.contains(&c) {
        Ok(())
    } else {
        Err(Error::msg(format!("Unknown colour: {c}")))
    }
}

pub fn list(conn: &rusqlite::Connection, item_id: i64) -> Result<Vec<Note>> {
    let mut stmt = conn.prepare(
        "SELECT id, item_id, kind, locator, label, quote, note, color, percent, created_at FROM notes
         WHERE item_id = ?1 ORDER BY percent IS NULL, percent, created_at",
    )?;
    let rows = stmt
        .query_map([item_id], |r| {
            Ok(Note {
                id: r.get(0)?,
                item_id: r.get(1)?,
                kind: r.get(2)?,
                locator: r.get(3)?,
                label: r.get(4)?,
                quote: r.get(5)?,
                note: r.get(6)?,
                color: r.get(7)?,
                percent: r.get(8)?,
                created_at: r.get(9)?,
            })
        })?
        .collect::<std::result::Result<Vec<_>, _>>()?;
    Ok(rows)
}

pub fn add(conn: &rusqlite::Connection, n: NewNote) -> Result<Note> {
    if n.kind != "highlight" && n.kind != "bookmark" {
        return Err(Error::msg("Unknown note kind"));
    }
    let color = n.color.unwrap_or_else(|| "yellow".into());
    check_color(&color)?;
    let t = now();
    conn.execute(
        "INSERT INTO notes (item_id, kind, locator, label, quote, note, color, percent, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?9)",
        params![n.item_id, n.kind, n.locator, clean(n.label), clean(n.quote), clean(n.note), color, n.percent, t],
    )?;
    let id = conn.last_insert_rowid();
    Ok(list(conn, n.item_id)?.into_iter().find(|x| x.id == id).ok_or_else(|| Error::msg("note vanished"))?)
}

#[tauri::command]
pub fn list_notes(state: State<'_, AppState>, item_id: i64) -> Result<Vec<Note>> {
    list(&state.conn(), item_id)
}

#[tauri::command]
pub fn add_note(state: State<'_, AppState>, note: NewNote) -> Result<Note> {
    add(&state.conn(), note)
}

#[tauri::command]
pub fn update_note(state: State<'_, AppState>, id: i64, note: Option<String>, color: Option<String>) -> Result<()> {
    let conn = state.conn();
    if let Some(c) = &color {
        check_color(c)?;
    }
    conn.execute(
        "UPDATE notes SET note = ?2, color = COALESCE(?3, color), updated_at = ?4 WHERE id = ?1",
        params![id, clean(note), color, now()],
    )?;
    Ok(())
}

/// Removes one highlight or bookmark (only the note, never a file).
#[tauri::command]
pub fn delete_note(state: State<'_, AppState>, id: i64) -> Result<()> {
    state.conn().execute("DELETE FROM notes WHERE id = ?1", [id])?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notes_sort_by_position_and_validate() {
        let mut conn = rusqlite::Connection::open_in_memory().unwrap();
        crate::db::migrate(&mut conn).unwrap();
        conn.execute("INSERT INTO items (id, kind, title, sort_title, added_at) VALUES (1, 'ebook', 'B', 'b', 0)", []).unwrap();
        let mk = |kind: &str, loc: &str, pct: f64, color: Option<&str>| NewNote {
            item_id: 1,
            kind: kind.into(),
            locator: loc.into(),
            label: Some("  Chapter 1 ".into()),
            quote: Some("text".into()),
            note: Some("   ".into()),
            color: color.map(Into::into),
            percent: Some(pct),
        };
        add(&conn, mk("highlight", "epubcfi(/6/4)", 0.5, Some("green"))).unwrap();
        let first = add(&conn, mk("bookmark", "epubcfi(/6/2)", 0.1, None)).unwrap();
        assert_eq!(first.label.as_deref(), Some("Chapter 1"));
        assert_eq!(first.note, None);
        assert!(add(&conn, mk("highlight", "x", 0.2, Some("red"))).is_err());
        assert!(add(&conn, mk("scribble", "x", 0.2, None)).is_err());
        let all = list(&conn, 1).unwrap();
        assert_eq!(all.iter().map(|n| n.percent.unwrap()).collect::<Vec<_>>(), vec![0.1, 0.5]);
    }
}
