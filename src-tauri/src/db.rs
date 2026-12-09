//! SQLite access: opening, pragmas and schema migrations.

use rusqlite::Connection;
use std::path::Path;

use crate::error::Result;

/// Ordered list of migrations. Index + 1 is the schema version it produces.
/// Never edit a shipped migration: add a new one.
const MIGRATIONS: &[&str] = &[
    include_str!("../migrations/0001_init.sql"),
    include_str!("../migrations/0002_metadata.sql"),
    include_str!("../migrations/0003_sessions.sql"),
    include_str!("../migrations/0004_audio.sql"),
    include_str!("../migrations/0005_notes.sql"),
    include_str!("../migrations/0006_groups.sql"),
    include_str!("../migrations/0007_duplicates.sql"),
    include_str!("../migrations/0008_adaptations.sql"),
    include_str!("../migrations/0009_links.sql"),
    include_str!("../migrations/0010_reports.sql"),
];

pub const SCHEMA_VERSION: i64 = MIGRATIONS.len() as i64;

/// Open a connection with the pragmas every connection needs.
pub fn open(path: &Path) -> Result<Connection> {
    let conn = Connection::open(path)?;
    conn.execute_batch(
        "PRAGMA journal_mode = WAL;
         PRAGMA synchronous = NORMAL;
         PRAGMA foreign_keys = ON;
         PRAGMA temp_store = MEMORY;
         PRAGMA cache_size = -16000;   -- 16 MB page cache
         PRAGMA busy_timeout = 5000;",
    )?;
    Ok(conn)
}

/// Bring the database up to the latest schema. Records the version both in
/// `PRAGMA user_version` and in `settings.schema_version`.
pub fn migrate(conn: &mut Connection) -> Result<()> {
    let current: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    for (i, sql) in MIGRATIONS.iter().enumerate() {
        let version = i as i64 + 1;
        if version <= current {
            continue;
        }
        let tx = conn.transaction()?;
        tx.execute_batch(sql)?;
        tx.execute_batch(&format!("PRAGMA user_version = {version};"))?;
        tx.execute(
            "INSERT INTO settings(key, value) VALUES('schema_version', ?1)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            [version.to_string()],
        )?;
        tx.commit()?;
    }
    Ok(())
}

pub fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn migrates_fresh_database() {
        let mut conn = Connection::open_in_memory().unwrap();
        migrate(&mut conn).unwrap();
        let v: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0)).unwrap();
        assert_eq!(v, SCHEMA_VERSION);
        let cats: i64 = conn
            .query_row("SELECT count(*) FROM categories", [], |r| r.get(0))
            .unwrap();
        assert_eq!(cats, 13);
        // Running again is a no-op.
        migrate(&mut conn).unwrap();
    }

    #[test]
    fn trigram_search_matches_tamil() {
        let mut conn = Connection::open_in_memory().unwrap();
        migrate(&mut conn).unwrap();
        conn.execute(
            "INSERT INTO items_fts(rowid, title, authors, series, tags, filename)
             VALUES (1, 'பொன்னியின் செல்வன்', 'Kalki', '', '', 'ponniyin.epub')",
            [],
        )
        .unwrap();
        let n: i64 = conn
            .query_row(
                "SELECT count(*) FROM items_fts WHERE items_fts MATCH ?1",
                ["\"செல்வ\""],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(n, 1);
    }
}
