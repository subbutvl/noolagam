//! Commands the React UI calls through `invoke`.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};

use rusqlite::{params, params_from_iter, Connection};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, State};

use crate::catalog;
use crate::db;
use crate::error::{Error, Result};
use crate::extract;
use crate::scanner::{self, ScanControl};
use crate::volume;

pub struct AppState {
    pub db: Mutex<Connection>,
    pub db_path: PathBuf,
    pub data_dir: PathBuf,
    pub scan: Arc<ScanControl>,
    pub comics: crate::reader::ComicCache,
}

impl AppState {
    pub fn conn(&self) -> std::sync::MutexGuard<'_, Connection> {
        // A panic while holding the lock must not brick the app.
        self.db.lock().unwrap_or_else(|e| e.into_inner())
    }
}

// ---------- Library roots ----------

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RootInfo {
    pub id: i64,
    pub path: String,
    pub label: Option<String>,
    pub volume_label: Option<String>,
    pub online: bool,
    pub last_scan_at: Option<i64>,
    pub file_count: i64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Summary {
    pub total: i64,
    pub ebooks: i64,
    pub comics: i64,
    pub audiobooks: i64,
    pub missing: i64,
    pub errors: i64,
    pub series: i64,
    pub magazines: i64,
    pub suggestions: i64,
    pub duplicates: i64,
    pub linked: i64,
    pub roots: Vec<RootInfo>,
    pub categories: Vec<CategoryCount>,
    pub data_dir: String,
    pub schema_version: i64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CategoryCount {
    pub id: i64,
    pub name: String,
    /// category | tag
    pub kind: String,
    pub count: i64,
}

fn list_categories(conn: &Connection) -> Result<Vec<CategoryCount>> {
    let mut stmt = conn.prepare(
        "SELECT c.id, c.name, c.kind, count(ic.item_id) AS n
         FROM categories c LEFT JOIN item_categories ic ON ic.category_id = c.id
         GROUP BY c.id
         HAVING c.kind = 'category' OR n > 0
         ORDER BY c.kind, c.sort_order, c.name COLLATE NOCASE",
    )?;
    let rows = stmt
        .query_map([], |r| {
            Ok(CategoryCount { id: r.get(0)?, name: r.get(1)?, kind: r.get(2)?, count: r.get(3)? })
        })?
        .collect::<std::result::Result<Vec<_>, _>>()?;
    Ok(rows)
}

fn list_roots(conn: &Connection) -> Result<Vec<RootInfo>> {
    let mut stmt = conn.prepare(
        "SELECT r.id, r.path, r.label, r.volume_label, r.last_scan_at,
                (SELECT count(*) FROM files f WHERE f.root_id = r.id)
         FROM library_roots r ORDER BY r.label COLLATE NOCASE, r.path",
    )?;
    let rows = stmt
        .query_map([], |r| {
            Ok(RootInfo {
                id: r.get(0)?,
                path: r.get(1)?,
                label: r.get(2)?,
                volume_label: r.get(3)?,
                last_scan_at: r.get(4)?,
                file_count: r.get(5)?,
                online: false,
            })
        })?
        .collect::<std::result::Result<Vec<_>, _>>()?;
    let mut out = Vec::with_capacity(rows.len());
    for mut root in rows {
        // Also follows a drive that came back under another letter.
        if let Some(p) = scanner::resolve_root_path(conn, root.id)? {
            root.online = true;
            root.path = p.to_string_lossy().into_owned();
        }
        out.push(root);
    }
    Ok(out)
}

#[tauri::command]
pub fn library_summary(state: State<'_, AppState>) -> Result<Summary> {
    let conn = state.conn();
    let count = |sql: &str| -> Result<i64> { Ok(conn.query_row(sql, [], |r| r.get(0))?) };
    Ok(Summary {
        total: count("SELECT count(*) FROM items")?,
        ebooks: count("SELECT count(*) FROM items WHERE kind IN ('ebook', 'magazine_issue')")?,
        comics: count("SELECT count(*) FROM items WHERE kind = 'comic'")?,
        audiobooks: count("SELECT count(*) FROM items WHERE kind = 'audiobook'")?,
        missing: count(
            "SELECT count(*) FROM items i WHERE NOT EXISTS (
               SELECT 1 FROM item_files x JOIN files f ON f.id = x.file_id
               WHERE x.item_id = i.id AND f.status <> 'missing')",
        )?,
        errors: count("SELECT count(*) FROM files WHERE status = 'error'")?,
        series: count("SELECT count(*) FROM groups g WHERE status = 'accepted' AND type = 'series' AND EXISTS (SELECT 1 FROM group_members WHERE group_id = g.id)")?,
        magazines: count("SELECT count(*) FROM groups g WHERE status = 'accepted' AND type = 'magazine' AND EXISTS (SELECT 1 FROM group_members WHERE group_id = g.id)")?,
        duplicates: crate::dupes::open_count(&conn)?,
        linked: count("SELECT count(DISTINCT ebook_item_id) FROM media_links WHERE active = 1")?,
        suggestions: count("SELECT count(*) FROM groups g WHERE status = 'suggested' AND EXISTS (SELECT 1 FROM group_members WHERE group_id = g.id)")?,
        roots: list_roots(&conn)?,
        categories: list_categories(&conn)?,
        data_dir: state.data_dir.to_string_lossy().into_owned(),
        schema_version: db::SCHEMA_VERSION,
    })
}

fn norm(p: &str) -> String {
    let s = p.trim().replace('/', "\\");
    let s = s.trim_end_matches('\\').to_string();
    // Keep "E:\" for a whole drive.
    if s.len() == 2 && s.ends_with(':') {
        format!("{s}\\")
    } else {
        s
    }
}

fn is_inside(child: &str, parent: &str) -> bool {
    let (c, p) = (child.to_lowercase(), parent.to_lowercase());
    let p = p.trim_end_matches('\\');
    c == p || c.starts_with(&format!("{p}\\"))
}

/// Add a library root. A folder inside an existing root is refused; existing
/// roots inside the new one are merged into it so nothing is scanned twice.
#[tauri::command]
pub fn add_root(state: State<'_, AppState>, path: String) -> Result<RootInfo> {
    let path = norm(&path);
    if !Path::new(&path).is_dir() {
        return Err(Error::msg(format!("Folder not found: {path}")));
    }
    let mut conn = state.conn();
    let existing: Vec<(i64, String)> = conn
        .prepare("SELECT id, path FROM library_roots")?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<std::result::Result<_, _>>()?;
    if let Some((_, p)) = existing.iter().find(|(_, p)| is_inside(&path, p)) {
        return Err(Error::msg(format!("Already in your library as part of {p}")));
    }

    let vol = volume::volume_info(Path::new(&path));
    let rel = volume::split_volume(Path::new(&path)).map(|(_, r)| r);
    let label = Path::new(&path)
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .or_else(|| vol.as_ref().map(|v| v.label.clone()).filter(|l| !l.is_empty()))
        .unwrap_or_else(|| path.clone());

    let tx = conn.transaction()?;
    tx.execute(
        "INSERT INTO library_roots (path, label, volume_serial, volume_label, volume_rel_path, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![
            path,
            label,
            vol.as_ref().map(|v| v.serial as i64),
            vol.as_ref().map(|v| v.label.clone()),
            rel,
            db::now()
        ],
    )?;
    let new_id = tx.last_insert_rowid();
    for (child_id, child_path) in existing.iter().filter(|(_, p)| is_inside(p, &path)) {
        let prefix = child_path[path.trim_end_matches('\\').len()..].trim_start_matches('\\');
        tx.execute(
            "UPDATE files SET root_id = ?1, rel_path = ?2 || '\\' || rel_path WHERE root_id = ?3",
            params![new_id, prefix, child_id],
        )?;
        tx.execute(
            "UPDATE exclude_rules SET root_id = ?1 WHERE root_id = ?2",
            params![new_id, child_id],
        )?;
        tx.execute("DELETE FROM library_roots WHERE id = ?1", [child_id])?;
    }
    tx.commit()?;
    list_roots(&conn)?
        .into_iter()
        .find(|r| r.id == new_id)
        .ok_or_else(|| Error::msg("root vanished"))
}

/// Remove a root from the library. Book files are never touched; the
/// library forgets the root's files and any item left with no files.
#[tauri::command]
pub fn remove_root(state: State<'_, AppState>, id: i64) -> Result<()> {
    if state.scan.running.load(Ordering::Relaxed) {
        return Err(Error::msg("Wait for the scan to finish first."));
    }
    let mut conn = state.conn();
    let tx = conn.transaction()?;
    tx.execute("DELETE FROM library_roots WHERE id = ?1", [id])?;
    tx.execute(
        "DELETE FROM items_fts WHERE rowid IN (
           SELECT id FROM items WHERE NOT EXISTS (SELECT 1 FROM item_files WHERE item_id = items.id))",
        [],
    )?;
    tx.execute(
        "DELETE FROM items WHERE NOT EXISTS (SELECT 1 FROM item_files WHERE item_id = items.id)",
        [],
    )?;
    tx.commit()?;
    Ok(())
}

// ---------- Scanning ----------

#[tauri::command]
pub fn start_scan(app: AppHandle, state: State<'_, AppState>, root_ids: Vec<i64>) -> Result<bool> {
    spawn_scan(app, state.scan.clone(), state.db_path.clone(), state.data_dir.clone(), root_ids)
}

/// Scan in the background, then make covers. Returns false if a scan is
/// already running. Also used when a library drive is plugged in.
pub fn spawn_scan(
    app: AppHandle,
    ctl: Arc<ScanControl>,
    db_path: PathBuf,
    data_dir: PathBuf,
    root_ids: Vec<i64>,
) -> Result<bool> {
    if ctl.running.swap(true, Ordering::SeqCst) {
        return Ok(false); // already running
    }
    ctl.cancel.store(false, Ordering::SeqCst);
    let _ = app.emit("scan-started", ());
    std::thread::Builder::new()
        .name("noolagam-scan".into())
        .spawn(move || {
            let emit = |p: &scanner::Progress| {
                let _ = app.emit("scan-progress", p);
            };
            // A safety copy before the scan changes anything.
            if let Ok(conn) = db::open(&db_path) {
                if let Err(e) = crate::backup::auto(&conn, &data_dir, "scan", false) {
                    eprintln!("automatic backup failed: {e}");
                }
            }
            let mut result = scanner::run(&db_path, &root_ids, &ctl, &emit);
            // Suggest series and magazine groups from what the scan found.
            if result.is_ok() {
                if let Ok(conn) = db::open(&db_path) {
                    if let Err(e) = crate::groups::suggest(&conn) {
                        eprintln!("group suggestions failed: {e}");
                    }
                    // Confirms exact copies with a full hash (only for candidates).
                    if let Err(e) = crate::dupes::detect(&conn, &ctl.cancel) {
                        eprintln!("duplicate check failed: {e}");
                    }
                }
            }
            // Then covers and PDF checks for anything new or changed.
            if result.is_ok() && !ctl.cancel.load(Ordering::Relaxed) {
                let on_batch = || {
                    let _ = app.emit("library-updated", ());
                };
                result = extract::run(&db_path, &data_dir, &ctl, &emit, &on_batch);
            }
            ctl.running.store(false, Ordering::SeqCst);
            let _ = app.emit("scan-finished", result.err().map(|e| e.to_string()));
        })?;
    Ok(true)
}

#[tauri::command]
pub fn cancel_scan(state: State<'_, AppState>) {
    state.scan.cancel.store(true, Ordering::SeqCst);
}

#[tauri::command]
pub fn scan_running(state: State<'_, AppState>) -> bool {
    state.scan.running.load(Ordering::SeqCst)
}

// ---------- Items ----------

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct ListQuery {
    pub search: String,
    /// title | author | added | opened | size
    pub sort: String,
    /// all | ebook | comic | audiobook | missing | reading
    pub view: String,
    pub offset: i64,
    pub limit: i64,
    /// A category or tag from the sidebar.
    pub category_id: Option<i64>,
    pub filters: Filters,
    /// Show each accepted group as one tile (ignored while searching).
    #[serde(default)]
    pub stack: bool,
    /// The books of one group, in the group's order.
    #[serde(default)]
    pub group_id: Option<i64>,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct Filters {
    /// epub, pdf, azw3, cbz, cbr, mp3, m4a, m4b
    pub formats: Vec<String>,
    /// "" | ta | en | other
    pub language: String,
    /// unread | reading | finished
    pub read_status: Vec<String>,
    pub min_rating: Option<i64>,
    /// drm | legacy_tamil | image_only | error
    pub badges: Vec<String>,
    /// "" | available | offline | missing
    pub availability: String,
    /// Roots the UI shows as offline, for the availability filter.
    pub offline_roots: Vec<i64>,
}

const FORMATS: &[&str] = &["epub", "pdf", "azw3", "mobi", "cbz", "cbr", "mp3", "m4a", "m4b"];
const BADGES: &[&str] = &["drm", "legacy_tamil", "image_only", "error", "duplicate", "adapted", "linked"];
const READ: &[&str] = &["unread", "reading", "finished"];
// COALESCE so a book with no language is "not Tamil" rather than NULL.
const TAMIL_SQL: &str = "(COALESCE(i.language, '') IN ('ta', 'tam') OR COALESCE(i.language, '') LIKE 'ta-%'
    OR i.id IN (SELECT ic.item_id FROM item_categories ic JOIN categories c ON c.id = ic.category_id
                WHERE c.kind = 'category' AND c.name = 'Tamil'))";

/// Filter values are checked against fixed lists, so they can go in the SQL as is.
fn filter_clauses(f: &Filters, wheres: &mut Vec<String>) {
    let pick = |vals: &[String], allowed: &[&str]| -> Vec<String> {
        vals.iter()
            .map(|v| v.to_lowercase())
            .filter(|v| allowed.contains(&v.as_str()))
            .map(|v| format!("'{v}'"))
            .collect()
    };
    let formats = pick(&f.formats, FORMATS);
    if !formats.is_empty() {
        wheres.push(format!(
            "EXISTS (SELECT 1 FROM item_files x JOIN files ff ON ff.id = x.file_id
                     WHERE x.item_id = i.id AND ff.format IN ({}))",
            formats.join(", ")
        ));
    }
    match f.language.as_str() {
        "ta" => wheres.push(TAMIL_SQL.into()),
        "en" => wheres.push(format!("i.language LIKE 'en%' AND NOT {TAMIL_SQL}")),
        "other" => wheres.push(format!(
            "(i.language IS NULL OR i.language NOT LIKE 'en%') AND NOT {TAMIL_SQL}"
        )),
        _ => {}
    }
    let read = pick(&f.read_status, READ);
    if !read.is_empty() {
        wheres.push(format!("i.read_status IN ({})", read.join(", ")));
    }
    if let Some(r) = f.min_rating.filter(|r| (1..=5).contains(r)) {
        wheres.push(format!("i.rating >= {r}"));
    }
    let badges: Vec<String> = pick(&f.badges, BADGES)
        .iter()
        .map(|b| {
            // pick() returns quoted SQL literals.
            let b = b.trim_matches('\'');
            if b == "linked" {
                LINKED_SQL.to_string()
            } else if b == "adapted" {
                "EXISTS (SELECT 1 FROM adaptations a WHERE a.item_id = i.id)".to_string()
            } else if b == "duplicate" {
                // Not stored as a badge: any file of the book in an open duplicate set.
                "EXISTS (SELECT 1 FROM duplicate_members dm JOIN duplicate_sets ds ON ds.id = dm.set_id
                         WHERE dm.item_id = i.id AND ds.status = 'open'
                           AND (dm.decision IS NULL OR dm.decision <> 'not_duplicate'))"
                    .to_string()
            } else {
                format!("(',' || i.badges || ',') LIKE '%,{b},%'")
            }
        })
        .collect();
    if !badges.is_empty() {
        wheres.push(format!("({})", badges.join(" OR ")));
    }
    let offline = f.offline_roots.iter().map(|id| id.to_string()).collect::<Vec<_>>().join(", ");
    let not_offline = if offline.is_empty() { String::new() } else { format!(" AND ff.root_id NOT IN ({offline})") };
    match f.availability.as_str() {
        "available" => wheres.push(format!(
            "EXISTS (SELECT 1 FROM item_files x JOIN files ff ON ff.id = x.file_id
                     WHERE x.item_id = i.id AND ff.status <> 'missing'{not_offline})"
        )),
        "offline" if !offline.is_empty() => wheres.push(format!(
            "EXISTS (SELECT 1 FROM item_files x JOIN files ff ON ff.id = x.file_id
                     WHERE x.item_id = i.id AND ff.root_id IN ({offline}))"
        )),
        "offline" => wheres.push("0".into()),
        "missing" => wheres.push(MISSING_SQL.into()),
        _ => {}
    }
}

const LINKED_SQL: &str = "EXISTS (SELECT 1 FROM media_links ml WHERE ml.active = 1
                         AND (ml.ebook_item_id = i.id OR ml.audio_item_id = i.id))";

const MISSING_SQL: &str = "NOT EXISTS (SELECT 1 FROM item_files x JOIN files f ON f.id = x.file_id
                         WHERE x.item_id = i.id AND f.status <> 'missing')";

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ItemRow {
    pub id: i64,
    pub kind: String,
    pub title: String,
    pub authors: String,
    pub format: String,
    pub status: String,
    pub root_id: Option<i64>,
    pub read_status: String,
    pub language: Option<String>,
    pub badges: String,
    pub fingerprint: Option<String>,
    pub tracks: i64,
    pub cover: Option<String>,
    pub series: Option<String>,
    pub series_index: Option<f64>,
    pub size: i64,
    pub added_at: i64,
    pub rating: Option<i64>,
    /// Set when this row stands for a whole group.
    pub group_id: Option<i64>,
    pub group_name: Option<String>,
    pub group_type: Option<String>,
    pub group_count: Option<i64>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Page {
    pub total: i64,
    pub offset: i64,
    pub items: Vec<ItemRow>,
}

/// Turn what the user typed into an FTS5 query. Trigram search needs three or
/// more characters per word; shorter words fall back to a title LIKE.
fn search_clauses(search: &str) -> (Vec<String>, Vec<String>) {
    let mut sql = Vec::new();
    let mut args = Vec::new();
    let mut fts_terms = Vec::new();
    for word in search.split_whitespace() {
        if word.chars().count() >= 3 {
            fts_terms.push(format!("\"{}\"", word.replace('"', "\"\"")));
        } else {
            sql.push("i.title LIKE ? ESCAPE '\\'".to_string());
            let esc = word.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_");
            args.push(format!("%{esc}%"));
        }
    }
    if !fts_terms.is_empty() {
        sql.insert(0, "i.id IN (SELECT rowid FROM items_fts WHERE items_fts MATCH ?)".into());
        args.insert(0, fts_terms.join(" "));
    }
    (sql, args)
}

#[tauri::command]
pub fn list_items(state: State<'_, AppState>, query: ListQuery) -> Result<Page> {
    list_page(&state.conn(), &query)
}

pub fn list_page(conn: &Connection, query: &ListQuery) -> Result<Page> {
    let (mut wheres, args) = search_clauses(&query.search);
    match query.view.as_str() {
        "ebook" => wheres.push("i.kind IN ('ebook', 'magazine_issue')".into()),
        "comic" => wheres.push("i.kind = 'comic'".into()),
        "audiobook" => wheres.push("i.kind = 'audiobook'".into()),
        "reading" => wheres.push("i.read_status = 'reading'".into()),
        "missing" => wheres.push(MISSING_SQL.into()),
        // Read and listen: the ebook side of each active link.
        "linked" => wheres.push("i.kind <> 'audiobook' AND EXISTS (SELECT 1 FROM media_links ml WHERE ml.active = 1 AND ml.ebook_item_id = i.id)".into()),
        "series" | "magazines" => wheres.push(format!(
            "i.id IN (SELECT m.item_id FROM group_members m JOIN groups g ON g.id = m.group_id
                      WHERE g.status = 'accepted' AND g.type = '{}')",
            if query.view == "series" { "series" } else { "magazine" }
        )),
        _ => {}
    }
    if let Some(g) = query.group_id {
        wheres.push(format!("i.id IN (SELECT item_id FROM group_members WHERE group_id = {g})"));
    }
    if let Some(c) = query.category_id {
        wheres.push(format!("i.id IN (SELECT item_id FROM item_categories WHERE category_id = {c})"));
    }
    filter_clauses(&query.filters, &mut wheres);
    let where_sql = if wheres.is_empty() {
        String::new()
    } else {
        format!("WHERE {}", wheres.join(" AND "))
    };
    // Continue reading always lists the most recently opened first.
    let sort = if query.view == "reading" { "opened" } else { query.sort.as_str() };
    let grouped_view = matches!(query.view.as_str(), "series" | "magazines");
    let stack = query.group_id.is_none() && (query.stack || grouped_view) && query.search.trim().is_empty() && query.view != "reading";
    let gid_sql = if stack {
        let only = match query.view.as_str() {
            "series" => "AND g.type = 'series'",
            "magazines" => "AND g.type = 'magazine'",
            _ => "",
        };
        format!(
            "(SELECT min(m.group_id) FROM group_members m JOIN groups g ON g.id = m.group_id
              WHERE m.item_id = i.id AND g.status = 'accepted' {only})"
        )
    } else {
        "NULL".to_string()
    };
    let order = match sort {
        _ if query.group_id.is_some() => {
            "vm.issue_date IS NULL, vm.issue_date, vm.position IS NULL, vm.position, i.sort_title COLLATE NOCASE"
        }
        "title" | "series" if stack => "COALESCE(gg.name, i.sort_title) COLLATE NOCASE, i.id",
        "author" => "author_sort IS NULL, author_sort COLLATE NOCASE, i.sort_title COLLATE NOCASE",
        "added" => "i.added_at DESC, i.id DESC",
        "opened" => "i.last_opened_at IS NULL, i.last_opened_at DESC, i.sort_title COLLATE NOCASE",
        "size" => "size DESC",
        "series" => "i.series IS NULL, i.series COLLATE NOCASE, i.series_index, i.sort_title COLLATE NOCASE",
        _ => "i.sort_title COLLATE NOCASE, i.id",
    };
    let ranked = format!(
        "WITH base AS (SELECT i.*, {gid_sql} AS gid FROM items i {where_sql}),
         ranked AS (
           SELECT b.*,
                  ROW_NUMBER() OVER (PARTITION BY b.gid ORDER BY gm.issue_date IS NULL, gm.issue_date,
                                     gm.position IS NULL, gm.position, b.sort_title) AS grn,
                  COUNT(*) OVER (PARTITION BY b.gid) AS gcount
           FROM base b LEFT JOIN group_members gm ON gm.group_id = b.gid AND gm.item_id = b.id)"
    );
    let total: i64 = conn.query_row(
        &format!("{ranked} SELECT count(*) FROM ranked WHERE gid IS NULL OR grn = 1"),
        params_from_iter(args.iter()),
        |r| r.get(0),
    )?;
    let limit = query.limit.clamp(1, 1000);
    let offset = query.offset.max(0);
    let view_join = match query.group_id {
        Some(g) => format!("LEFT JOIN group_members vm ON vm.group_id = {g} AND vm.item_id = i.id"),
        None => String::new(),
    };
    let sql = format!(
        "{ranked}
         SELECT i.id, i.kind, i.title,
                COALESCE((SELECT group_concat(p.name, ', ') FROM item_people ip
                          JOIN people p ON p.id = ip.person_id
                          WHERE ip.item_id = i.id AND ip.role = 'author'), '') AS authors,
                (SELECT min(p.sort_name) FROM item_people ip JOIN people p ON p.id = ip.person_id
                 WHERE ip.item_id = i.id AND ip.role = 'author') AS author_sort,
                f.format, f.status, f.root_id, f.sample_hash,
                i.read_status, i.language,
                i.badges || CASE WHEN EXISTS (SELECT 1 FROM adaptations a WHERE a.item_id = i.id) THEN ',adapted' ELSE '' END
                         || CASE WHEN EXISTS (SELECT 1 FROM media_links ml WHERE ml.active = 1
                                              AND (ml.ebook_item_id = i.id OR ml.audio_item_id = i.id)) THEN ',linked' ELSE '' END,
                (SELECT count(*) FROM item_files WHERE item_id = i.id) AS tracks,
                (SELECT COALESCE(sum(ff.size), 0) FROM item_files x JOIN files ff ON ff.id = x.file_id
                 WHERE x.item_id = i.id) AS size,
                f.thumbnail_path, i.series, i.series_index, i.added_at, i.rating,
                i.gid, gg.name, gg.type, CASE WHEN i.gid IS NULL THEN NULL ELSE i.gcount END
         FROM ranked i
         LEFT JOIN groups gg ON gg.id = i.gid
         LEFT JOIN files f ON f.id = (SELECT file_id FROM item_files WHERE item_id = i.id
                                      ORDER BY track_no LIMIT 1)
         {view_join}
         WHERE i.gid IS NULL OR i.grn = 1
         ORDER BY {order}
         LIMIT {limit} OFFSET {offset}"
    );
    let mut stmt = conn.prepare(&sql)?;
    let items = stmt
        .query_map(params_from_iter(args.iter()), |r| {
            Ok(ItemRow {
                id: r.get(0)?,
                kind: r.get(1)?,
                title: r.get(2)?,
                authors: r.get(3)?,
                format: r.get::<_, Option<String>>(5)?.unwrap_or_default(),
                status: r.get::<_, Option<String>>(6)?.unwrap_or_else(|| "missing".into()),
                root_id: r.get(7)?,
                fingerprint: r.get(8)?,
                read_status: r.get(9)?,
                language: r.get(10)?,
                badges: r.get(11)?,
                tracks: r.get(12)?,
                cover: r.get(14)?,
                series: r.get(15)?,
                series_index: r.get(16)?,
                size: r.get(13)?,
                added_at: r.get(17)?,
                rating: r.get(18)?,
                group_id: r.get(19)?,
                group_name: r.get(20)?,
                group_type: r.get(21)?,
                group_count: r.get(22)?,
            })
        })?
        .collect::<std::result::Result<Vec<_>, _>>()?;
    Ok(Page { total, offset, items })
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FileInfo {
    pub id: i64,
    pub path: String,
    pub size: i64,
    pub format: String,
    pub status: String,
    pub error: Option<String>,
    pub track_no: i64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ItemDetail {
    pub id: i64,
    pub kind: String,
    pub title: String,
    pub authors: Vec<String>,
    pub language: Option<String>,
    pub description: Option<String>,
    pub read_status: String,
    pub rating: Option<i64>,
    pub added_at: i64,
    pub narrators: Vec<String>,
    pub series: Option<String>,
    pub series_index: Option<f64>,
    pub publisher: Option<String>,
    pub published: Option<String>,
    pub pages_or_duration: Option<i64>,
    pub badges: String,
    pub tags: Vec<String>,
    pub categories: Vec<String>,
    pub cover: Option<String>,
    pub files: Vec<FileInfo>,
}

#[tauri::command]
pub fn get_item(state: State<'_, AppState>, id: i64) -> Result<ItemDetail> {
    let conn = state.conn();
    let mut d: ItemDetail = conn.query_row(
        "SELECT id, kind, title, language, description, read_status, rating, added_at,
                series, series_index, publisher, published, pages_or_duration, badges,
                (SELECT f.thumbnail_path FROM item_files x JOIN files f ON f.id = x.file_id
                 WHERE x.item_id = items.id ORDER BY x.track_no LIMIT 1)
         FROM items WHERE id = ?1",
        [id],
        |r| {
            Ok(ItemDetail {
                id: r.get(0)?,
                kind: r.get(1)?,
                title: r.get(2)?,
                language: r.get(3)?,
                description: r.get(4)?,
                read_status: r.get(5)?,
                rating: r.get(6)?,
                added_at: r.get(7)?,
                series: r.get(8)?,
                series_index: r.get(9)?,
                publisher: r.get(10)?,
                published: r.get(11)?,
                pages_or_duration: r.get(12)?,
                badges: r.get(13)?,
                cover: r.get(14)?,
                narrators: vec![],
                tags: vec![],
                categories: vec![],
                authors: vec![],
                files: vec![],
            })
        },
    )?;
    d.authors = conn
        .prepare(
            "SELECT p.name FROM item_people ip JOIN people p ON p.id = ip.person_id
             WHERE ip.item_id = ?1 AND ip.role = 'author' ORDER BY ip.position",
        )?
        .query_map([id], |r| r.get(0))?
        .collect::<std::result::Result<_, _>>()?;
    d.narrators = conn
        .prepare(
            "SELECT p.name FROM item_people ip JOIN people p ON p.id = ip.person_id
             WHERE ip.item_id = ?1 AND ip.role = 'narrator' ORDER BY ip.position",
        )?
        .query_map([id], |r| r.get(0))?
        .collect::<std::result::Result<_, _>>()?;
    let cats: Vec<(String, String)> = conn
        .prepare(
            "SELECT c.name, c.kind FROM item_categories ic JOIN categories c ON c.id = ic.category_id
             WHERE ic.item_id = ?1 ORDER BY c.kind, c.sort_order, c.name",
        )?
        .query_map([id], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<std::result::Result<_, _>>()?;
    for (name, kind) in cats {
        if kind == "tag" { d.tags.push(name) } else { d.categories.push(name) }
    }
    #[allow(clippy::type_complexity)]
    let rows: Vec<(i64, i64, String, i64, String, String, Option<String>, i64)> = conn
        .prepare(
            "SELECT f.id, f.root_id, f.rel_path, f.size, f.format, f.status, f.error, x.track_no
             FROM item_files x JOIN files f ON f.id = x.file_id
             WHERE x.item_id = ?1 ORDER BY x.track_no",
        )?
        .query_map([id], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?, r.get(7)?))
        })?
        .collect::<std::result::Result<_, _>>()?;
    for (fid, root_id, rel, size, format, status, error, track_no) in rows {
        let root: String = conn.query_row(
            "SELECT path FROM library_roots WHERE id = ?1",
            [root_id],
            |r| r.get(0),
        )?;
        d.files.push(FileInfo {
            id: fid,
            path: Path::new(&root).join(rel).to_string_lossy().into_owned(),
            size,
            format,
            status,
            error,
            track_no,
        });
    }
    Ok(d)
}

#[tauri::command]
pub fn reveal_file(state: State<'_, AppState>, file_id: i64) -> Result<()> {
    let (root, rel): (String, String) = state.conn().query_row(
        "SELECT r.path, f.rel_path FROM files f JOIN library_roots r ON r.id = f.root_id WHERE f.id = ?1",
        [file_id],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    let p = Path::new(&root).join(rel);
    if !p.exists() {
        return Err(Error::msg("The file is not available. Is its drive connected?"));
    }
    tauri_plugin_opener::reveal_item_in_dir(p).map_err(|e| Error::msg(e.to_string()))
}

// ---------- Settings ----------

const SETTING_KEYS: &[&str] = &["theme", "ui_font", "ui_text_size", "grid_density", "sort", "view_mode", "scan_on_plugin", "close_action"];

#[tauri::command]
pub fn get_settings(state: State<'_, AppState>) -> Result<HashMap<String, String>> {
    let conn = state.conn();
    let mut stmt = conn.prepare("SELECT key, value FROM settings")?;
    let map = stmt
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<std::result::Result<_, _>>()?;
    Ok(map)
}

#[tauri::command]
pub fn set_setting(state: State<'_, AppState>, key: String, value: String) -> Result<()> {
    if !SETTING_KEYS.contains(&key.as_str()) {
        return Err(Error::msg(format!("Unknown setting: {key}")));
    }
    state.conn().execute(
        "INSERT INTO settings (key, value) VALUES (?1, ?2)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![key, value],
    )?;
    Ok(())
}

#[tauri::command]
pub fn list_excludes(state: State<'_, AppState>) -> Result<Vec<(i64, Option<i64>, String)>> {
    let conn = state.conn();
    let mut stmt = conn.prepare("SELECT id, root_id, pattern FROM exclude_rules ORDER BY id")?;
    let v = stmt
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
        .collect::<std::result::Result<_, _>>()?;
    Ok(v)
}

#[tauri::command]
pub fn add_exclude(state: State<'_, AppState>, pattern: String) -> Result<()> {
    let pattern = pattern.trim();
    if pattern.is_empty() {
        return Err(Error::msg("Pattern is empty"));
    }
    state
        .conn()
        .execute("INSERT INTO exclude_rules (root_id, pattern) VALUES (NULL, ?1)", [pattern])?;
    Ok(())
}

#[tauri::command]
pub fn remove_exclude(state: State<'_, AppState>, id: i64) -> Result<()> {
    state.conn().execute("DELETE FROM exclude_rules WHERE id = ?1", [id])?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nesting_rules() {
        assert!(is_inside(r"E:\Books\Tamil", r"E:\Books"));
        assert!(is_inside(r"e:\books", r"E:\Books"));
        assert!(!is_inside(r"E:\Books2", r"E:\Books"));
        assert!(is_inside(r"E:\Books", r"E:\"));
        assert_eq!(norm("E:"), r"E:\");
        assert_eq!(norm(r"E:\Books\"), r"E:\Books");
    }

    #[test]
    fn search_split() {
        let (sql, args) = search_clauses("Ponni ab");
        assert_eq!(sql.len(), 2);
        assert_eq!(args[0], "\"Ponni\"");
        assert_eq!(args[1], "%ab%");
    }
}

// ---------- Folder to category rules ----------

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FolderRule {
    pub id: i64,
    pub folder_name: String,
    pub category: String,
}

#[tauri::command]
pub fn list_folder_rules(state: State<'_, AppState>) -> Result<Vec<FolderRule>> {
    let conn = state.conn();
    let mut stmt = conn.prepare(
        "SELECT r.id, r.folder_name, c.name FROM folder_category_rules r
         JOIN categories c ON c.id = r.category_id ORDER BY r.folder_name COLLATE NOCASE",
    )?;
    let rows = stmt
        .query_map([], |r| Ok(FolderRule { id: r.get(0)?, folder_name: r.get(1)?, category: r.get(2)? }))?
        .collect::<std::result::Result<Vec<_>, _>>()?;
    Ok(rows)
}

/// Books in any folder with this name get the category, now and in later scans.
/// Returns how many books already in the library were added to it.
#[tauri::command]
pub fn add_folder_rule(state: State<'_, AppState>, folder_name: String, category: String) -> Result<usize> {
    let folder = folder_name.trim().trim_matches(['\\', '/']).to_string();
    let category = category.trim().to_string();
    if folder.is_empty() || category.is_empty() || folder.contains(['\\', '/']) {
        return Err(Error::Msg("Enter one folder name (not a path) and a category.".into()));
    }
    let mut conn = state.conn();
    let tx = conn.transaction()?;
    let cat = catalog::category_id(&tx, &category, "category")?;
    tx.execute(
        "INSERT INTO folder_category_rules (folder_name, category_id) VALUES (?1, ?2)",
        params![folder, cat],
    )?;
    let changed = catalog::apply_folder_rule(&tx, &folder, cat)?;
    tx.commit()?;
    Ok(changed)
}

/// Stops the rule for later scans. Books keep the category they already have.
#[tauri::command]
pub fn remove_folder_rule(state: State<'_, AppState>, id: i64) -> Result<()> {
    state.conn().execute("DELETE FROM folder_category_rules WHERE id = ?1", [id])?;
    Ok(())
}

#[cfg(test)]
mod filter_tests {
    use super::*;

    /// Three books: a Tamil EPUB with DRM, an English PDF that is offline,
    /// and a missing CBZ in a "Comics\Novels" folder.
    fn library() -> Connection {
        let mut conn = Connection::open_in_memory().unwrap();
        db::migrate(&mut conn).unwrap();
        conn.execute_batch(
            r"INSERT INTO library_roots (id, path, created_at) VALUES (1, 'E:\Books', 0), (2, 'F:\More', 0);
             INSERT INTO items (id, kind, title, sort_title, language, read_status, rating, added_at, badges) VALUES
               (1, 'ebook', 'Ponniyin Selvan', 'ponniyin selvan', 'ta', 'reading', 5, 0, 'drm'),
               (2, 'ebook', 'Moby-Dick', 'moby-dick', 'en', 'finished', 3, 0, ''),
               (3, 'comic', 'Tintin', 'tintin', NULL, 'unread', NULL, 0, 'error,image_only');
             INSERT INTO files (id, root_id, rel_path, size, mtime, format, status, scan_gen, added_at) VALUES
               (1, 1, 'Tamil\Kalki\ps.epub', 1, 0, 'epub', 'drm', 0, 0),
               (2, 2, 'English\moby.pdf', 1, 0, 'pdf', 'ok', 0, 0),
               (3, 1, 'Comics\Novels\tintin.cbz', 1, 0, 'cbz', 'missing', 0, 0);
             INSERT INTO item_files (item_id, file_id) VALUES (1, 1), (2, 2), (3, 3);",
        )
        .unwrap();
        conn
    }

    fn ids(conn: &Connection, f: Filters) -> Vec<i64> {
        let mut wheres = Vec::new();
        filter_clauses(&f, &mut wheres);
        let w = if wheres.is_empty() { "1".into() } else { wheres.join(" AND ") };
        let mut stmt = conn.prepare(&format!("SELECT i.id FROM items i WHERE {w} ORDER BY i.id")).unwrap();
        stmt.query_map([], |r| r.get(0)).unwrap().map(|r| r.unwrap()).collect()
    }

    #[test]
    fn groups_stack_into_one_tile() {
        let c = library();
        let g = crate::groups::create(&c, "series", "Mixed", &[3, 1]).unwrap();
        let q = |stack: bool, group: Option<i64>| {
            let p = list_page(&c, &ListQuery { sort: "title".into(), view: "all".into(), limit: 50, stack, group_id: group, ..Default::default() }).unwrap();
            (p.total, p.items.iter().map(|i| (i.id, i.group_id, i.group_count)).collect::<Vec<_>>())
        };
        assert_eq!(q(false, None).0, 3);
        let (total, rows) = q(true, None);
        assert_eq!(total, 2);
        // Book 3 was added first, so it is number 1 and fronts the tile.
        assert!(rows.contains(&(3, Some(g), Some(2))));
        assert!(rows.contains(&(2, None, None)));
        let (_, members) = q(true, Some(g));
        assert_eq!(members.iter().map(|r| r.0).collect::<Vec<_>>(), vec![3, 1]);
    }

    #[test]
    fn filters_combine() {
        let c = library();
        assert_eq!(ids(&c, Filters::default()), vec![1, 2, 3]);
        assert_eq!(ids(&c, Filters { formats: vec!["EPUB".into(), "cbz".into()], ..Default::default() }), vec![1, 3]);
        assert_eq!(ids(&c, Filters { language: "ta".into(), ..Default::default() }), vec![1]);
        assert_eq!(ids(&c, Filters { language: "en".into(), ..Default::default() }), vec![2]);
        assert_eq!(ids(&c, Filters { language: "other".into(), ..Default::default() }), vec![3]);
        assert_eq!(ids(&c, Filters { read_status: vec!["unread".into(), "reading".into()], ..Default::default() }), vec![1, 3]);
        assert_eq!(ids(&c, Filters { min_rating: Some(4), ..Default::default() }), vec![1]);
        assert_eq!(ids(&c, Filters { badges: vec!["image_only".into()], ..Default::default() }), vec![3]);
        c.execute("INSERT INTO adaptations (item_id, title, type, created_at) VALUES (2, 'Film', 'movie', 0)", []).unwrap();
        assert_eq!(ids(&c, Filters { badges: vec!["adapted".into()], ..Default::default() }), vec![2]);
        assert_eq!(ids(&c, Filters { badges: vec!["duplicate".into()], ..Default::default() }), Vec::<i64>::new());
        // Values not on the list are ignored, never put into the SQL.
        assert_eq!(ids(&c, Filters { badges: vec!["x' OR 1=1 --".into()], ..Default::default() }), vec![1, 2, 3]);
        let offline = vec![2];
        assert_eq!(
            ids(&c, Filters { availability: "offline".into(), offline_roots: offline.clone(), ..Default::default() }),
            vec![2]
        );
        assert_eq!(
            ids(&c, Filters { availability: "available".into(), offline_roots: offline, ..Default::default() }),
            vec![1]
        );
        assert_eq!(ids(&c, Filters { availability: "missing".into(), ..Default::default() }), vec![3]);
        assert_eq!(
            ids(&c, Filters { formats: vec!["epub".into()], min_rating: Some(5), language: "en".into(), ..Default::default() }),
            Vec::<i64>::new()
        );
    }

    #[test]
    fn folder_rule_applies_to_existing_books_and_later_scans() {
        let c = library();
        let novels = catalog::category_id(&c, "Novels", "category").unwrap();
        c.execute("INSERT INTO folder_category_rules (folder_name, category_id) VALUES ('novels', ?1)", [novels])
            .unwrap();
        // Existing books: only the one inside a folder named Novels (any case).
        assert_eq!(catalog::apply_folder_rule(&c, "novels", novels).unwrap(), 1);
        assert_eq!(catalog::apply_folder_rule(&c, "novels", novels).unwrap(), 0);
        // A file name containing the word does not count; it must be a folder.
        let kalki = catalog::category_id(&c, "Kalki", "category").unwrap();
        assert_eq!(catalog::apply_folder_rule(&c, "ps.epub", kalki).unwrap(), 0);
        assert_eq!(catalog::apply_folder_rule(&c, "KALKI", kalki).unwrap(), 1);
        let cats = list_categories(&c).unwrap();
        let count = |n: &str| cats.iter().find(|x| x.name == n).map(|x| x.count);
        assert_eq!(count("Novels"), Some(1));
        assert_eq!(count("Kalki"), Some(1));
    }
}
