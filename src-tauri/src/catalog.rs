//! Writing metadata into the library: items, people, tags, starter categories,
//! badges and the search index. Fields Subbu edited by hand (edited_fields)
//! are never overwritten.

use std::collections::HashSet;

use rusqlite::{params, Connection, OptionalExtension};

use crate::error::Result;
use crate::metadata::Meta;
use crate::names;

fn edited(conn: &Connection, item_id: i64) -> Result<HashSet<String>> {
    let mut stmt = conn.prepare_cached("SELECT field FROM edited_fields WHERE item_id = ?1")?;
    let set = stmt
        .query_map([item_id], |r| r.get::<_, String>(0))?
        .collect::<std::result::Result<_, _>>()?;
    Ok(set)
}

/// Apply metadata read from the file to an item.
/// `kind` is the item's kind; `rel_path` is used for the Tamil folder hint.
pub fn apply_meta(conn: &Connection, item_id: i64, kind: &str, m: &Meta, rel_path: &str) -> Result<()> {
    let ed = edited(conn, item_id)?;
    let keep = |f: &str| ed.contains(f);

    if let (Some(t), false) = (&m.title, keep("title")) {
        conn.execute(
            "UPDATE items SET title = ?1, sort_title = ?2 WHERE id = ?3",
            params![t, names::sort_title(t), item_id],
        )?;
    }
    if !m.authors.is_empty() && !keep("authors") {
        set_people(conn, item_id, "author", &m.authors)?;
    }
    if !m.narrators.is_empty() && !keep("narrators") {
        set_people(conn, item_id, "narrator", &m.narrators)?;
    }
    let set_text = |field: &str, v: &Option<String>| -> Result<()> {
        if let (Some(v), false) = (v, keep(field)) {
            conn.execute(&format!("UPDATE items SET {field} = ?1 WHERE id = ?2"), params![v, item_id])?;
        }
        Ok(())
    };
    set_text("language", &m.language)?;
    set_text("description", &m.description)?;
    set_text("publisher", &m.publisher)?;
    set_text("published", &m.published)?;
    if let (Some(s), false) = (&m.series, keep("series")) {
        conn.execute(
            "UPDATE items SET series = ?1, series_index = ?2 WHERE id = ?3",
            params![s, m.series_index, item_id],
        )?;
    }
    if let Some(d) = m.duration_secs {
        conn.execute("UPDATE items SET pages_or_duration = ?1 WHERE id = ?2", params![d, item_id])?;
    }
    set_badge(conn, item_id, "drm", m.drm)?;
    if m.drm {
        conn.execute(
            "UPDATE files SET status = 'drm' WHERE id IN (SELECT file_id FROM item_files WHERE item_id = ?1)",
            [item_id],
        )?;
    }
    if !keep("tags") {
        for s in &m.subjects {
            add_category(conn, item_id, s, "tag")?;
        }
    }
    assign_starter_categories(conn, item_id, kind, rel_path)?;
    reindex(conn, item_id)?;
    Ok(())
}

fn set_people(conn: &Connection, item_id: i64, role: &str, names_: &[String]) -> Result<()> {
    conn.execute("DELETE FROM item_people WHERE item_id = ?1 AND role = ?2", params![item_id, role])?;
    for (pos, name) in names_.iter().enumerate() {
        conn.execute(
            "INSERT INTO people (name, sort_name) VALUES (?1, ?2) ON CONFLICT(name) DO NOTHING",
            params![name, names::sort_name(name)],
        )?;
        conn.execute(
            "INSERT OR IGNORE INTO item_people (item_id, person_id, role, position)
             SELECT ?1, id, ?2, ?3 FROM people WHERE name = ?4",
            params![item_id, role, pos as i64, name],
        )?;
    }
    Ok(())
}

/// Badges are a comma list on the item: drm, legacy_tamil, image_only, error.
pub fn set_badge(conn: &Connection, item_id: i64, badge: &str, on: bool) -> Result<()> {
    let current: String = conn.query_row("SELECT badges FROM items WHERE id = ?1", [item_id], |r| r.get(0))?;
    let mut list: Vec<&str> = current.split(',').filter(|b| !b.is_empty() && *b != badge).collect();
    if on {
        list.push(badge);
    }
    let next = list.join(",");
    if next != current {
        conn.execute("UPDATE items SET badges = ?1 WHERE id = ?2", params![next, item_id])?;
    }
    Ok(())
}

fn add_category(conn: &Connection, item_id: i64, name: &str, kind: &str) -> Result<()> {
    let id = category_id(conn, name, kind)?;
    conn.execute(
        "INSERT OR IGNORE INTO item_categories (item_id, category_id) VALUES (?1, ?2)",
        params![item_id, id],
    )?;
    Ok(())
}

/// First-pass categories the spec asks for: Tamil by language, title or folder;
/// Comics; Audiobooks. Subbu edits them later. Skipped once categories were edited.
fn assign_starter_categories(conn: &Connection, item_id: i64, kind: &str, rel_path: &str) -> Result<()> {
    let ed = edited(conn, item_id)?;
    if ed.contains("categories") {
        return Ok(());
    }
    if is_tamil(conn, item_id, rel_path)? {
        add_category(conn, item_id, "Tamil", "category")?;
    }
    match kind {
        "comic" => add_category(conn, item_id, "Comics", "category")?,
        "audiobook" => add_category(conn, item_id, "Audiobooks", "category")?,
        "magazine_issue" => add_category(conn, item_id, "Magazines", "category")?,
        _ => {}
    }
    // Folder rules from Settings, e.g. a "Novels" folder anywhere in the path.
    let mut stmt = conn.prepare(
        "SELECT c.name FROM folder_category_rules r JOIN categories c ON c.id = r.category_id
         WHERE instr(char(92) || lower(?1), char(92) || lower(r.folder_name) || char(92)) > 0",
    )?;
    let names = stmt
        .query_map([rel_path.replace('/', "\\")], |r| r.get::<_, String>(0))?
        .collect::<std::result::Result<Vec<_>, _>>()?;
    for name in names {
        add_category(conn, item_id, &name, "category")?;
    }
    Ok(())
}

/// Find or create a category or tag by name (case-insensitive).
pub fn category_id(conn: &Connection, name: &str, kind: &str) -> Result<i64> {
    let id: Option<i64> = conn
        .query_row(
            "SELECT id FROM categories WHERE name = ?1 COLLATE NOCASE AND kind = ?2",
            params![name, kind],
            |r| r.get(0),
        )
        .optional()?;
    Ok(match id {
        Some(id) => id,
        None => {
            conn.execute("INSERT INTO categories (name, kind) VALUES (?1, ?2)", params![name, kind])?;
            conn.last_insert_rowid()
        }
    })
}

/// Apply one folder rule to books already in the library. Books whose
/// categories were edited by hand are left alone. Returns how many changed.
pub fn apply_folder_rule(conn: &Connection, folder: &str, category_id: i64) -> Result<usize> {
    let mut stmt = conn.prepare(
        "SELECT DISTINCT x.item_id FROM item_files x JOIN files f ON f.id = x.file_id
         WHERE instr(char(92) || lower(f.rel_path), char(92) || lower(?1) || char(92)) > 0
           AND x.item_id NOT IN (SELECT item_id FROM edited_fields WHERE field = 'categories')
           AND x.item_id NOT IN (SELECT item_id FROM item_categories WHERE category_id = ?2)",
    )?;
    let ids = stmt
        .query_map(params![folder, category_id], |r| r.get::<_, i64>(0))?
        .collect::<std::result::Result<Vec<_>, _>>()?;
    for id in &ids {
        conn.execute(
            "INSERT OR IGNORE INTO item_categories (item_id, category_id) VALUES (?1, ?2)",
            params![id, category_id],
        )?;
        reindex(conn, *id)?;
    }
    Ok(ids.len())
}

/// Tamil by language tag, Tamil script in the title, or "tamil" in the folder path.
pub fn is_tamil(conn: &Connection, item_id: i64, rel_path: &str) -> Result<bool> {
    let (lang, title): (Option<String>, String) =
        conn.query_row("SELECT language, title FROM items WHERE id = ?1", [item_id], |r| Ok((r.get(0)?, r.get(1)?)))?;
    Ok(lang.as_deref().is_some_and(|l| l == "ta" || l.starts_with("ta-") || l == "tam")
        || names::has_tamil(&title)
        || rel_path.to_lowercase().contains("tamil")
        || names::has_tamil(rel_path))
}

/// Rebuild one item's search row from the database.
pub fn reindex(conn: &Connection, item_id: i64) -> Result<()> {
    let (title, series): (String, Option<String>) =
        conn.query_row("SELECT title, series FROM items WHERE id = ?1", [item_id], |r| Ok((r.get(0)?, r.get(1)?)))?;
    let people: String = conn.query_row(
        "SELECT COALESCE(group_concat(p.name, ', '), '') FROM item_people ip
         JOIN people p ON p.id = ip.person_id WHERE ip.item_id = ?1",
        [item_id],
        |r| r.get(0),
    )?;
    let tags: String = conn.query_row(
        "SELECT COALESCE(group_concat(c.name, ', '), '') FROM item_categories ic
         JOIN categories c ON c.id = ic.category_id WHERE ic.item_id = ?1",
        [item_id],
        |r| r.get(0),
    )?;
    let files: String = conn.query_row(
        "SELECT COALESCE(group_concat(f.rel_path, char(31)), '') FROM item_files x
         JOIN files f ON f.id = x.file_id WHERE x.item_id = ?1",
        [item_id],
        |r| r.get(0),
    )?;
    let filenames = files
        .split('\u{1f}')
        .map(|p| p.rsplit(['\\', '/']).next().unwrap_or(p))
        .collect::<Vec<_>>()
        .join(" ");
    conn.execute("DELETE FROM items_fts WHERE rowid = ?1", [item_id])?;
    conn.execute(
        "INSERT INTO items_fts (rowid, title, authors, series, tags, filename) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![item_id, title, people, series.unwrap_or_default(), tags, filenames],
    )?;
    Ok(())
}
