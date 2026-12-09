//! Backups: one .zip with the SQLite database, a JSON copy of every table
//! for safety, a manifest and (Full only) the covers. Book files are never
//! included. Restore replaces the data in place, after an automatic backup.

use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;

use base64::Engine;
use rusqlite::{backup::Backup, types::ValueRef, Connection};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use tauri::State;
use zip::write::SimpleFileOptions;

use crate::commands::AppState;
use crate::db::{self, now, SCHEMA_VERSION};
use crate::error::{Error, Result};

/// Automatic backups kept (made before scans and restores).
const AUTO_KEEP: usize = 5;
/// A scan right after another doesn't need its own backup.
const AUTO_MIN_GAP_SECS: i64 = 6 * 3600;
const DB_NAME: &str = "noolagam.db";

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Manifest {
    pub app: String,
    pub app_version: String,
    pub schema_version: i64,
    /// full (database and covers) or data (database only)
    pub kind: String,
    pub created_at: i64,
    /// Why it was made: manual, scan or restore.
    pub reason: String,
    pub books: i64,
    pub covers: i64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupInfo {
    pub path: String,
    pub size: u64,
    pub manifest: Manifest,
}

fn auto_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("backups")
}

/// Every table as {columns, rows}; FTS shadow tables are rebuilt, not copied.
fn json_dump(conn: &Connection) -> Result<Value> {
    let tables: Vec<String> = {
        let mut stmt = conn.prepare(
            "SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%'
               AND name NOT LIKE '%_fts%' ORDER BY name",
        )?;
        let v = stmt.query_map([], |r| r.get(0))?.collect::<std::result::Result<Vec<_>, _>>()?;
        v
    };
    let mut out = Map::new();
    for t in tables {
        let mut stmt = conn.prepare(&format!("SELECT * FROM \"{}\"", t.replace('"', "\"\"")))?;
        let cols: Vec<String> = stmt.column_names().map(|c| c.to_string()).collect();
        let n = cols.len();
        let mut rows = Vec::new();
        let mut q = stmt.query([])?;
        while let Some(r) = q.next()? {
            let mut row = Vec::with_capacity(n);
            for i in 0..n {
                row.push(match r.get_ref(i)? {
                    ValueRef::Null => Value::Null,
                    ValueRef::Integer(v) => json!(v),
                    ValueRef::Real(v) => json!(v),
                    ValueRef::Text(v) => Value::String(String::from_utf8_lossy(v).into_owned()),
                    ValueRef::Blob(v) => json!({ "base64": base64::engine::general_purpose::STANDARD.encode(v) }),
                });
            }
            rows.push(Value::Array(row));
        }
        out.insert(t, json!({ "columns": cols, "rows": rows }));
    }
    Ok(Value::Object(out))
}

/// Writes a backup zip to `dest` from the live database.
pub fn write(conn: &Connection, data_dir: &Path, dest: &Path, full: bool, reason: &str) -> Result<Manifest> {
    let tmp = data_dir.join(format!("backup-{}.tmp.db", std::process::id()));
    let _ = fs::remove_file(&tmp);
    // A consistent copy even while the app keeps writing.
    conn.execute("VACUUM INTO ?1", [tmp.to_string_lossy()])?;
    let result = (|| -> Result<Manifest> {
        let books: i64 = conn.query_row("SELECT count(*) FROM items", [], |r| r.get(0))?;
        let covers_dir = data_dir.join("covers");
        let covers: Vec<PathBuf> = if full && covers_dir.is_dir() {
            fs::read_dir(&covers_dir)?.filter_map(|e| e.ok()).map(|e| e.path()).filter(|p| p.is_file()).collect()
        } else {
            Vec::new()
        };
        let manifest = Manifest {
            app: "Noolagam".into(),
            app_version: env!("CARGO_PKG_VERSION").into(),
            schema_version: SCHEMA_VERSION,
            kind: if full { "full" } else { "data" }.into(),
            created_at: now(),
            reason: reason.into(),
            books,
            covers: covers.len() as i64,
        };
        if let Some(parent) = dest.parent() {
            fs::create_dir_all(parent)?;
        }
        let part = dest.with_extension("zip.part");
        let file = File::create(&part)?;
        let mut zip = zip::ZipWriter::new(file);
        let deflate = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        // Covers are already compressed images.
        let stored = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
        let ze = |e: zip::result::ZipError| Error::msg(format!("Couldn't write the backup: {e}"));
        zip.start_file("manifest.json", deflate).map_err(ze)?;
        zip.write_all(&serde_json::to_vec_pretty(&manifest).map_err(|e| Error::msg(e.to_string()))?)?;
        zip.start_file(DB_NAME, deflate).map_err(ze)?;
        std::io::copy(&mut File::open(&tmp)?, &mut zip)?;
        {
            let copy = Connection::open(&tmp)?;
            zip.start_file("data.json", deflate).map_err(ze)?;
            serde_json::to_writer(&mut zip, &json_dump(&copy)?).map_err(|e| Error::msg(e.to_string()))?;
        }
        for c in &covers {
            if let Some(name) = c.file_name().and_then(|n| n.to_str()) {
                zip.start_file(format!("covers/{name}"), stored).map_err(ze)?;
                std::io::copy(&mut File::open(c)?, &mut zip)?;
            }
        }
        zip.finish().map_err(ze)?;
        fs::rename(&part, dest)?;
        Ok(manifest)
    })();
    let _ = fs::remove_file(&tmp);
    result
}

pub fn read_manifest(path: &Path) -> Result<Manifest> {
    let mut zip = zip::ZipArchive::new(File::open(path)?).map_err(|_| Error::msg("This isn't a Noolagam backup (not a zip file)."))?;
    let mut s = String::new();
    zip.by_name("manifest.json")
        .map_err(|_| Error::msg("This isn't a Noolagam backup (no manifest)."))?
        .read_to_string(&mut s)?;
    let m: Manifest = serde_json::from_str(&s).map_err(|_| Error::msg("This backup's manifest can't be read."))?;
    if m.app != "Noolagam" {
        return Err(Error::msg("This isn't a Noolagam backup."));
    }
    if zip.by_name(DB_NAME).is_err() {
        return Err(Error::msg("This backup has no database in it."));
    }
    Ok(m)
}

pub fn list_auto(data_dir: &Path) -> Vec<BackupInfo> {
    let mut v: Vec<BackupInfo> = fs::read_dir(auto_dir(data_dir))
        .map(|rd| {
            rd.filter_map(|e| e.ok())
                .map(|e| e.path())
                .filter(|p| p.extension().is_some_and(|x| x == "zip"))
                .filter_map(|p| {
                    let manifest = read_manifest(&p).ok()?;
                    Some(BackupInfo { size: fs::metadata(&p).map(|m| m.len()).unwrap_or(0), path: p.to_string_lossy().into_owned(), manifest })
                })
                .collect()
        })
        .unwrap_or_default();
    v.sort_by_key(|b| std::cmp::Reverse(b.manifest.created_at));
    v
}

/// Data only backup into the app folder, keeping the newest five.
/// `force` skips the gap check (used before a restore).
pub fn auto(conn: &Connection, data_dir: &Path, reason: &str, force: bool) -> Result<Option<Manifest>> {
    let books: i64 = conn.query_row("SELECT count(*) FROM items", [], |r| r.get(0))?;
    if books == 0 {
        return Ok(None); // nothing worth keeping yet
    }
    let existing = list_auto(data_dir);
    if !force && existing.first().is_some_and(|b| now() - b.manifest.created_at < AUTO_MIN_GAP_SECS) {
        return Ok(None);
    }
    let dest = auto_dir(data_dir).join(format!("auto-{}-{reason}.zip", now()));
    let m = write(conn, data_dir, &dest, false, reason)?;
    for old in list_auto(data_dir).into_iter().skip(AUTO_KEEP) {
        let _ = fs::remove_file(old.path);
    }
    Ok(Some(m))
}

/// Replaces the live database with the backup's, in place, so every open
/// connection sees it. Returns the restored manifest.
pub fn restore(conn: &mut Connection, data_dir: &Path, path: &Path) -> Result<Manifest> {
    let manifest = read_manifest(path)?;
    if manifest.schema_version > SCHEMA_VERSION {
        return Err(Error::msg("This backup is from a newer version of Noolagam. Update the app first."));
    }
    let tmp = data_dir.join(format!("restore-{}.tmp.db", std::process::id()));
    let mut zip = zip::ZipArchive::new(File::open(path)?).map_err(|e| Error::msg(e.to_string()))?;
    std::io::copy(&mut zip.by_name(DB_NAME).map_err(|e| Error::msg(e.to_string()))?, &mut File::create(&tmp)?)?;
    let result = (|| -> Result<()> {
        {
            let src = Connection::open(&tmp)?;
            let ok: String = src.query_row("PRAGMA integrity_check", [], |r| r.get(0))?;
            if ok != "ok" {
                return Err(Error::msg("The database in this backup is damaged, so nothing was changed."));
            }
            // Safety copy of what is about to be replaced.
            auto(conn, data_dir, "restore", true)?;
            let b = Backup::new(&src, conn)?;
            b.run_to_completion(512, std::time::Duration::ZERO, None)?;
        }
        db::migrate(conn)?;
        Ok(())
    })();
    let _ = fs::remove_file(&tmp);
    result?;

    let covers_dir = data_dir.join("covers");
    fs::create_dir_all(&covers_dir)?;
    if manifest.kind == "full" {
        for i in 0..zip.len() {
            let mut f = zip.by_index(i).map_err(|e| Error::msg(e.to_string()))?;
            let Some(name) = f.enclosed_name() else { continue };
            let Ok(rest) = name.strip_prefix("covers") else { continue };
            let Some(file) = rest.file_name().filter(|_| rest.components().count() == 1) else { continue };
            std::io::copy(&mut f, &mut File::create(covers_dir.join(file))?)?;
        }
    }
    // Covers this computer doesn't have are made again on the next scan.
    let missing: Vec<i64> = {
        let mut stmt = conn.prepare("SELECT id, thumbnail_path FROM files WHERE thumbnail_path IS NOT NULL")?;
        let v = stmt
            .query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))?
            .filter_map(|r| r.ok())
            .filter(|(_, p)| !covers_dir.join(p).is_file())
            .map(|(id, _)| id)
            .collect();
        v
    };
    let tx = conn.transaction()?;
    for id in missing {
        tx.execute("UPDATE files SET thumbnail_path = NULL, extract_state = NULL WHERE id = ?1", [id])?;
    }
    tx.commit()?;
    Ok(manifest)
}

fn busy(state: &AppState) -> Result<()> {
    if state.scan.running.load(Ordering::SeqCst) {
        return Err(Error::msg("A scan is running. Wait for it to finish, or stop it, then try again."));
    }
    Ok(())
}

#[tauri::command]
pub async fn export_backup(state: State<'_, AppState>, path: String, full: bool) -> Result<BackupInfo> {
    let dest = PathBuf::from(&path);
    let manifest = write(&state.conn(), &state.data_dir, &dest, full, "manual")?;
    Ok(BackupInfo { size: fs::metadata(&dest)?.len(), path, manifest })
}

#[tauri::command]
pub fn backup_info(path: String) -> Result<BackupInfo> {
    let p = PathBuf::from(&path);
    Ok(BackupInfo { manifest: read_manifest(&p)?, size: fs::metadata(&p)?.len(), path })
}

#[tauri::command]
pub fn list_auto_backups(state: State<'_, AppState>) -> Vec<BackupInfo> {
    list_auto(&state.data_dir)
}

#[tauri::command]
pub async fn restore_backup(state: State<'_, AppState>, path: String) -> Result<Manifest> {
    busy(&state)?;
    restore(&mut state.conn(), &state.data_dir, Path::new(&path))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backup_and_restore_round_trip() {
        let dir = std::env::temp_dir().join(format!("noolagam-backup-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("covers")).unwrap();
        fs::write(dir.join("covers").join("a.jpg"), b"jpeg").unwrap();
        let db_path = dir.join("noolagam.db");
        let mut conn = db::open(&db_path).unwrap();
        db::migrate(&mut conn).unwrap();
        conn.execute_batch(
            "INSERT INTO library_roots (id, path, label, created_at) VALUES (1, 'C:\\b', 'b', 0);
             INSERT INTO items (id, kind, title, sort_title, rating, added_at) VALUES (1, 'ebook', 'Kept', 'kept', 5, 0);
             INSERT INTO files (id, root_id, rel_path, size, mtime, format, thumbnail_path, extract_state, added_at)
               VALUES (1, 1, 'kept.epub', 1, 0, 'epub', 'a.jpg', 'done', 0), (2, 1, 'gone.epub', 1, 0, 'epub', 'gone.jpg', 'done', 0);",
        )
        .unwrap();

        let full = dir.join("out").join("full.zip");
        let m = write(&conn, &dir, &full, true, "manual").unwrap();
        assert_eq!((m.books, m.covers, m.kind.as_str()), (1, 1, "full"));
        let m2 = read_manifest(&full).unwrap();
        assert_eq!(m2.schema_version, SCHEMA_VERSION);
        // The JSON copy is there too.
        let mut z = zip::ZipArchive::new(File::open(&full).unwrap()).unwrap();
        let mut s = String::new();
        z.by_name("data.json").unwrap().read_to_string(&mut s).unwrap();
        let v: Value = serde_json::from_str(&s).unwrap();
        let cols = v["items"]["columns"].as_array().unwrap();
        let ti = cols.iter().position(|c| c == "title").unwrap();
        assert_eq!(v["items"]["rows"][0][ti], json!("Kept"));

        // Change things, then restore: the change goes and a safety backup appears.
        conn.execute("UPDATE items SET title = 'Changed', rating = NULL", []).unwrap();
        conn.execute("INSERT INTO items (kind, title, sort_title, added_at) VALUES ('ebook', 'New', 'new', 0)", []).unwrap();
        fs::remove_file(dir.join("covers").join("a.jpg")).unwrap();
        restore(&mut conn, &dir, &full).unwrap();
        let (title, n): (String, i64) =
            conn.query_row("SELECT (SELECT title FROM items WHERE id = 1), (SELECT count(*) FROM items)", [], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
        assert_eq!((title.as_str(), n), ("Kept", 1));
        assert!(dir.join("covers").join("a.jpg").is_file(), "full backup brings covers back");
        // The cover that exists nowhere is queued to be made again.
        let st: Option<String> = conn.query_row("SELECT extract_state FROM files WHERE id = 2", [], |r| r.get(0)).unwrap();
        assert_eq!(st, None);
        let autos = list_auto(&dir);
        assert_eq!(autos.len(), 1);
        assert_eq!(autos[0].manifest.reason, "restore");
        // Another connection sees the restored data.
        let other = db::open(&db_path).unwrap();
        let t: String = other.query_row("SELECT title FROM items WHERE id = 1", [], |r| r.get(0)).unwrap();
        assert_eq!(t, "Kept");

        // Auto backups respect the gap and keep only five.
        assert!(auto(&conn, &dir, "scan", false).unwrap().is_none());
        for i in 0..7 {
            let p = auto_dir(&dir).join(format!("auto-{}-scan.zip", i));
            write(&conn, &dir, &p, false, "scan").unwrap();
        }
        auto(&conn, &dir, "scan", true).unwrap();
        assert_eq!(list_auto(&dir).len(), AUTO_KEEP);
        assert!(read_manifest(&dir.join("covers").join("a.jpg")).is_err());
        drop(other);
        drop(conn);
        let _ = fs::remove_dir_all(&dir);
    }
}
