//! Movie and TV adaptations, entered by hand in the details panel.
//! Manual entries are never overwritten (automatic lookup comes later).

use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use tauri::State;

use crate::commands::AppState;
use crate::db::now;
use crate::error::{Error, Result};

const TYPES: &[&str] = &["movie", "tv", "web", "play"];

#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Adaptation {
    #[serde(default)]
    pub id: i64,
    pub item_id: i64,
    pub title: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub year: Option<i64>,
    pub language: Option<String>,
    pub url: Option<String>,
}

fn clean(s: &Option<String>) -> Option<String> {
    s.as_ref().map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
}

fn check(a: &Adaptation) -> Result<()> {
    if a.title.trim().is_empty() {
        return Err(Error::msg("An adaptation needs a title."));
    }
    if !TYPES.contains(&a.kind.as_str()) {
        return Err(Error::msg(format!("Unknown adaptation type: {}", a.kind)));
    }
    if let Some(y) = a.year {
        if !(1850..=2200).contains(&y) {
            return Err(Error::msg("The year looks wrong."));
        }
    }
    if let Some(u) = clean(&a.url) {
        // Only web links: the app opens these in the browser.
        if !(u.starts_with("https://") || u.starts_with("http://")) {
            return Err(Error::msg("The link must start with https:// or http://"));
        }
    }
    Ok(())
}

pub fn list(conn: &Connection, item_id: i64) -> Result<Vec<Adaptation>> {
    let mut stmt = conn.prepare(
        "SELECT id, item_id, title, type, year, language, url FROM adaptations WHERE item_id = ?1
         ORDER BY year IS NULL, year, title COLLATE NOCASE",
    )?;
    let v = stmt
        .query_map([item_id], |r| {
            Ok(Adaptation {
                id: r.get(0)?,
                item_id: r.get(1)?,
                title: r.get(2)?,
                kind: r.get(3)?,
                year: r.get(4)?,
                language: r.get(5)?,
                url: r.get(6)?,
            })
        })?
        .collect::<std::result::Result<Vec<_>, _>>()?;
    Ok(v)
}

pub fn save(conn: &Connection, a: &Adaptation) -> Result<i64> {
    check(a)?;
    if a.id > 0 {
        conn.execute(
            "UPDATE adaptations SET title = ?2, type = ?3, year = ?4, language = ?5, url = ?6, source = 'manual' WHERE id = ?1",
            params![a.id, a.title.trim(), a.kind, a.year, clean(&a.language), clean(&a.url)],
        )?;
        Ok(a.id)
    } else {
        conn.execute(
            "INSERT INTO adaptations (item_id, title, type, year, language, url, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![a.item_id, a.title.trim(), a.kind, a.year, clean(&a.language), clean(&a.url), now()],
        )?;
        Ok(conn.last_insert_rowid())
    }
}

#[tauri::command]
pub fn list_adaptations(state: State<'_, AppState>, item_id: i64) -> Result<Vec<Adaptation>> {
    list(&state.conn(), item_id)
}

#[tauri::command]
pub fn save_adaptation(state: State<'_, AppState>, adaptation: Adaptation) -> Result<i64> {
    save(&state.conn(), &adaptation)
}

#[tauri::command]
pub fn delete_adaptation(state: State<'_, AppState>, id: i64) -> Result<()> {
    state.conn().execute("DELETE FROM adaptations WHERE id = ?1", [id])?;
    Ok(())
}

/// Star rating (1 to 5, or none) and read status, from the details panel.
#[tauri::command]
pub fn set_item_status(state: State<'_, AppState>, item_id: i64, rating: Option<i64>, read_status: Option<String>) -> Result<()> {
    let conn = state.conn();
    if let Some(r) = rating {
        if !(0..=5).contains(&r) {
            return Err(Error::msg("Ratings go from 1 to 5."));
        }
        let value = if r == 0 { None } else { Some(r) };
        conn.execute("UPDATE items SET rating = ?2 WHERE id = ?1", params![item_id, value])?;
    }
    if let Some(s) = read_status {
        if !["unread", "reading", "finished"].contains(&s.as_str()) {
            return Err(Error::msg("Unknown read status"));
        }
        conn.execute("UPDATE items SET read_status = ?2 WHERE id = ?1", params![item_id, s])?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saves_and_validates() {
        let mut conn = Connection::open_in_memory().unwrap();
        crate::db::migrate(&mut conn).unwrap();
        conn.execute("INSERT INTO items (id, kind, title, sort_title, added_at) VALUES (1, 'ebook', 'Ponniyin Selvan', 'p', 0)", []).unwrap();
        let mut a = Adaptation {
            id: 0,
            item_id: 1,
            title: " Ponniyin Selvan: I ".into(),
            kind: "movie".into(),
            year: Some(2022),
            language: Some("Tamil".into()),
            url: Some("  ".into()),
        };
        let id = save(&conn, &a).unwrap();
        let got = list(&conn, 1).unwrap();
        assert_eq!(got[0].title, "Ponniyin Selvan: I");
        assert_eq!(got[0].url, None);
        a.id = id;
        a.url = Some("javascript:alert(1)".into());
        assert!(save(&conn, &a).is_err());
        a.url = None;
        a.kind = "opera".into();
        assert!(save(&conn, &a).is_err());
        a.kind = "tv".into();
        a.year = Some(20222);
        assert!(save(&conn, &a).is_err());
    }
}
