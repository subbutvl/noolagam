//! Edit details by hand. Every changed field is recorded in edited_fields,
//! so later scans never overwrite it; Revert hands it back to the file.

use rusqlite::{params, Connection, OptionalExtension};
use serde::Deserialize;
use tauri::State;

use crate::catalog;
use crate::commands::AppState;
use crate::error::{Error, Result};
use crate::names;

#[derive(Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct ItemEdit {
    pub title: String,
    pub authors: Vec<String>,
    pub narrators: Vec<String>,
    pub series: Option<String>,
    pub series_index: Option<f64>,
    pub language: Option<String>,
    pub publisher: Option<String>,
    pub published: Option<String>,
    pub description: Option<String>,
    pub categories: Vec<String>,
    pub tags: Vec<String>,
}

fn clean(v: &Option<String>) -> Option<String> {
    v.as_ref().map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
}

fn clean_list(v: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for s in v.iter().map(|s| s.trim()).filter(|s| !s.is_empty()) {
        if !out.iter().any(|o| o.eq_ignore_ascii_case(s)) {
            out.push(s.to_string());
        }
    }
    out
}

fn people(conn: &Connection, item_id: i64, role: &str) -> Result<Vec<String>> {
    let mut stmt = conn.prepare(
        "SELECT p.name FROM item_people ip JOIN people p ON p.id = ip.person_id
         WHERE ip.item_id = ?1 AND ip.role = ?2 ORDER BY ip.position",
    )?;
    let v = stmt.query_map(params![item_id, role], |r| r.get(0))?.collect::<std::result::Result<Vec<_>, _>>()?;
    Ok(v)
}

fn cats(conn: &Connection, item_id: i64, kind: &str) -> Result<Vec<String>> {
    let mut stmt = conn.prepare(
        "SELECT c.name FROM item_categories ic JOIN categories c ON c.id = ic.category_id
         WHERE ic.item_id = ?1 AND c.kind = ?2 ORDER BY c.name",
    )?;
    let v = stmt.query_map(params![item_id, kind], |r| r.get(0))?.collect::<std::result::Result<Vec<_>, _>>()?;
    Ok(v)
}

fn same_set(a: &[String], b: &[String]) -> bool {
    a.len() == b.len() && a.iter().all(|x| b.iter().any(|y| y.eq_ignore_ascii_case(x)))
}

/// Saves the edit; returns the fields that changed.
pub fn save(conn: &mut Connection, item_id: i64, e: &ItemEdit) -> Result<Vec<String>> {
    let title = e.title.trim();
    if title.is_empty() {
        return Err(Error::msg("A book needs a title."));
    }
    if e.series_index.is_some_and(|n| !n.is_finite() || n < 0.0) {
        return Err(Error::msg("The series number must be a positive number."));
    }
    let tx = conn.transaction()?;
    type Cur = (String, Option<String>, Option<f64>, Option<String>, Option<String>, Option<String>, Option<String>);
    let cur: Cur = tx.query_row(
        "SELECT title, series, series_index, language, publisher, published, description FROM items WHERE id = ?1",
        [item_id],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?)),
    )?;
    let mut changed: Vec<String> = Vec::new();
    if cur.0 != title {
        tx.execute("UPDATE items SET title = ?1, sort_title = ?2 WHERE id = ?3", params![title, names::sort_title(title), item_id])?;
        changed.push("title".into());
    }
    let series = clean(&e.series);
    let index = if series.is_some() { e.series_index } else { None };
    if cur.1 != series || cur.2 != index {
        tx.execute("UPDATE items SET series = ?1, series_index = ?2 WHERE id = ?3", params![series, index, item_id])?;
        changed.push("series".into());
    }
    for (field, old, new) in [
        ("language", &cur.3, clean(&e.language).map(|s| s.to_lowercase())),
        ("publisher", &cur.4, clean(&e.publisher)),
        ("published", &cur.5, clean(&e.published)),
        ("description", &cur.6, clean(&e.description)),
    ] {
        if *old != new {
            tx.execute(&format!("UPDATE items SET {field} = ?1 WHERE id = ?2"), params![new, item_id])?;
            changed.push(field.into());
        }
    }
    for (field, role, list) in [("authors", "author", &e.authors), ("narrators", "narrator", &e.narrators)] {
        let new = clean_list(list);
        if people(&tx, item_id, role)? != new {
            tx.execute("DELETE FROM item_people WHERE item_id = ?1 AND role = ?2", params![item_id, role])?;
            for (pos, name) in new.iter().enumerate() {
                tx.execute("INSERT INTO people (name, sort_name) VALUES (?1, ?2) ON CONFLICT(name) DO NOTHING", params![name, names::sort_name(name)])?;
                tx.execute(
                    "INSERT OR IGNORE INTO item_people (item_id, person_id, role, position) SELECT ?1, id, ?2, ?3 FROM people WHERE name = ?4",
                    params![item_id, role, pos as i64, name],
                )?;
            }
            changed.push(field.into());
        }
    }
    for (field, kind, list) in [("categories", "category", &e.categories), ("tags", "tag", &e.tags)] {
        let new = clean_list(list);
        if !same_set(&cats(&tx, item_id, kind)?, &new) {
            tx.execute(
                "DELETE FROM item_categories WHERE item_id = ?1 AND category_id IN (SELECT id FROM categories WHERE kind = ?2)",
                params![item_id, kind],
            )?;
            for name in &new {
                let id = catalog::category_id(&tx, name, kind)?;
                tx.execute("INSERT OR IGNORE INTO item_categories (item_id, category_id) VALUES (?1, ?2)", params![item_id, id])?;
            }
            changed.push(field.into());
        }
    }
    for f in &changed {
        tx.execute("INSERT OR IGNORE INTO edited_fields (item_id, field) VALUES (?1, ?2)", params![item_id, f])?;
    }
    catalog::reindex(&tx, item_id)?;
    tx.commit()?;
    Ok(changed)
}

pub fn edited_fields(conn: &Connection, item_id: i64) -> Result<Vec<String>> {
    let mut stmt = conn.prepare("SELECT field FROM edited_fields WHERE item_id = ?1 ORDER BY field")?;
    let v = stmt.query_map([item_id], |r| r.get(0))?.collect::<std::result::Result<Vec<_>, _>>()?;
    Ok(v)
}

#[tauri::command]
pub fn save_item_edit(state: State<'_, AppState>, item_id: i64, edit: ItemEdit) -> Result<Vec<String>> {
    save(&mut state.conn(), item_id, &edit)
}

#[tauri::command]
pub fn get_edited_fields(state: State<'_, AppState>, item_id: i64) -> Result<Vec<String>> {
    edited_fields(&state.conn(), item_id)
}

/// Forget the hand edits and read the details from the book file again.
#[tauri::command]
pub fn revert_item_edits(state: State<'_, AppState>, item_id: i64) -> Result<()> {
    let conn = state.conn();
    let (file_id, kind, rel): (i64, String, String) = conn.query_row(
        "SELECT f.id, i.kind, f.rel_path FROM item_files x JOIN files f ON f.id = x.file_id JOIN items i ON i.id = x.item_id
         WHERE x.item_id = ?1 ORDER BY x.track_no LIMIT 1",
        [item_id],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )?;
    let (path, format) = crate::reader::file_path(&conn, file_id)?;
    let meta = crate::metadata::read(&path, &format).map_err(|e| Error::msg(format!("Couldn't read the book file, so nothing was changed: {e}")))?;
    conn.execute("DELETE FROM edited_fields WHERE item_id = ?1", [item_id])?;
    catalog::apply_meta(&conn, item_id, &kind, &meta, &rel)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::metadata::Meta;

    #[test]
    fn edits_survive_a_rescan() {
        let mut c = Connection::open_in_memory().unwrap();
        crate::db::migrate(&mut c).unwrap();
        c.execute("INSERT INTO items (id, kind, title, sort_title, added_at) VALUES (1, 'ebook', 'Ponniyin Selvn', 'p', 0)", []).unwrap();
        let file_meta = Meta { title: Some("Ponniyin Selvn".into()), authors: vec!["Kalki".into()], language: Some("en".into()), ..Default::default() };
        catalog::apply_meta(&c, 1, "ebook", &file_meta, "a.epub").unwrap();

        let e = ItemEdit {
            title: "Ponniyin Selvan".into(),
            authors: vec!["Kalki Krishnamurthy".into(), " ".into()],
            narrators: vec![],
            series: Some("Ponniyin Selvan".into()),
            series_index: Some(1.0),
            language: Some("TA".into()),
            publisher: None,
            published: None,
            description: None,
            categories: vec!["Fiction".into(), "fiction".into()],
            tags: vec![],
        };
        let changed = save(&mut c, 1, &e).unwrap();
        assert_eq!(changed, vec!["title", "series", "language", "authors", "categories"]);
        // Saving the same thing again changes nothing.
        assert!(save(&mut c, 1, &e).unwrap().is_empty());

        // A rescan with the file's own (wrong) details keeps the edits.
        catalog::apply_meta(&c, 1, "ebook", &file_meta, "a.epub").unwrap();
        let (t, l): (String, String) = c.query_row("SELECT title, language FROM items WHERE id = 1", [], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
        assert_eq!((t.as_str(), l.as_str()), ("Ponniyin Selvan", "ta"));
        assert_eq!(people(&c, 1, "author").unwrap(), vec!["Kalki Krishnamurthy"]);
        assert_eq!(cats(&c, 1, "category").unwrap(), vec!["Fiction"]);
        assert!(save(&mut c, 1, &ItemEdit { title: "  ".into(), ..e.clone() }).is_err());
        // Custom categories: no duplicates, no empty names.
        assert!(create_category_in(&c, "Kalki's novels").unwrap() > 0);
        assert!(create_category_in(&c, "kalki's NOVELS").is_err());
        assert!(create_category_in(&c, "  ").is_err());
        // Search finds the new title.
        let n: i64 = c.query_row("SELECT count(*) FROM items_fts WHERE items_fts MATCH 'Selvan'", [], |r| r.get(0)).unwrap();
        assert_eq!(n, 1);
    }
}

// ---------- Custom categories ----------

fn category_name(name: &str) -> Result<String> {
    let n = name.trim();
    if n.is_empty() {
        return Err(Error::msg("Give the category a name."));
    }
    if n.chars().count() > 60 {
        return Err(Error::msg("Keep the name under 60 characters."));
    }
    Ok(n.to_string())
}

pub fn create_category_in(conn: &Connection, name: &str) -> Result<i64> {
    let n = category_name(name)?;
    let exists: Option<i64> = conn
        .query_row("SELECT id FROM categories WHERE kind = 'category' AND name = ?1 COLLATE NOCASE", [&n], |r| r.get(0))
        .optional()?;
    if exists.is_some() {
        return Err(Error::msg(format!("There's already a category called {n}.")));
    }
    catalog::category_id(conn, &n, "category")
}

#[tauri::command]
pub fn create_category(state: State<'_, AppState>, name: String) -> Result<i64> {
    create_category_in(&state.conn(), &name)
}

#[tauri::command]
pub fn rename_category(state: State<'_, AppState>, id: i64, name: String) -> Result<()> {
    let n = category_name(&name)?;
    let conn = state.conn();
    let clash: Option<i64> = conn
        .query_row("SELECT id FROM categories WHERE kind = 'category' AND name = ?1 COLLATE NOCASE AND id <> ?2", params![n, id], |r| r.get(0))
        .optional()?;
    if clash.is_some() {
        return Err(Error::msg(format!("There's already a category called {n}.")));
    }
    conn.execute("UPDATE categories SET name = ?1 WHERE id = ?2", params![n, id])?;
    let items: Vec<i64> = {
        let mut stmt = conn.prepare("SELECT item_id FROM item_categories WHERE category_id = ?1")?;
        let v = stmt.query_map([id], |r| r.get(0))?.collect::<std::result::Result<Vec<_>, _>>()?;
        v
    };
    for i in items {
        catalog::reindex(&conn, i)?;
    }
    Ok(())
}

/// Removes the category; its books stay in the library.
#[tauri::command]
pub fn delete_category(state: State<'_, AppState>, id: i64) -> Result<()> {
    let conn = state.conn();
    let items: Vec<i64> = {
        let mut stmt = conn.prepare("SELECT item_id FROM item_categories WHERE category_id = ?1")?;
        let v = stmt.query_map([id], |r| r.get(0))?.collect::<std::result::Result<Vec<_>, _>>()?;
        v
    };
    conn.execute("DELETE FROM folder_category_rules WHERE category_id = ?1", [id]).ok();
    conn.execute("DELETE FROM categories WHERE id = ?1", [id])?;
    for i in items {
        catalog::reindex(&conn, i)?;
    }
    Ok(())
}

/// Adds several books to one category (from a multi-selection).
#[tauri::command]
pub fn add_to_category(state: State<'_, AppState>, category_id: i64, item_ids: Vec<i64>) -> Result<()> {
    let mut conn = state.conn();
    let tx = conn.transaction()?;
    for i in item_ids {
        tx.execute("INSERT OR IGNORE INTO item_categories (item_id, category_id) VALUES (?1, ?2)", params![i, category_id])?;
        tx.execute("INSERT OR IGNORE INTO edited_fields (item_id, field) VALUES (?1, 'categories')", [i])?;
        catalog::reindex(&tx, i)?;
    }
    tx.commit()?;
    Ok(())
}
