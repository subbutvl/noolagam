//! Reading and listening reports, from the sessions table.

use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use tauri::State;

use crate::commands::AppState;
use crate::error::{Error, Result};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Range {
    /// Unix seconds, inclusive; 0 for all time.
    pub from: i64,
    /// Unix seconds, exclusive.
    pub to: i64,
    /// Minutes east of UTC, so days start at local midnight.
    pub tz_minutes: i64,
}

#[derive(Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Totals {
    pub read_seconds: i64,
    pub listen_seconds: i64,
    pub pages: i64,
    pub books_finished: i64,
    pub audiobooks_finished: i64,
    pub sessions: i64,
    pub days_active: i64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Day {
    /// Local date, YYYY-MM-DD.
    pub date: String,
    pub read_seconds: i64,
    pub listen_seconds: i64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Bucket {
    pub name: String,
    pub read_seconds: i64,
    pub listen_seconds: i64,
    pub finished: i64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Top {
    pub item_id: Option<i64>,
    pub name: String,
    pub detail: String,
    pub value: i64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    pub totals: Totals,
    /// Consecutive days up to today (or yesterday) with any session; not tied to the range.
    pub streak: i64,
    pub longest_streak: i64,
    pub days: Vec<Day>,
    pub by_category: Vec<Bucket>,
    pub by_language: Vec<Bucket>,
    pub by_format: Vec<Bucket>,
    pub by_author: Vec<Bucket>,
    pub top_authors: Vec<Top>,
    pub longest_finished: Vec<Top>,
    pub most_returned: Vec<Top>,
}

/// Days since 1970-01-01 to a civil date (Howard Hinnant's algorithm).
fn civil(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

fn date(day: i64) -> String {
    let (y, m, d) = civil(day);
    format!("{y:04}-{m:02}-{d:02}")
}

/// Current and longest run of consecutive active days, given sorted unique days.
fn streaks(days: &[i64], today: i64) -> (i64, i64) {
    let (mut longest, mut run, mut prev) = (0, 0, i64::MIN);
    for &d in days {
        run = if d == prev + 1 { run + 1 } else { 1 };
        longest = longest.max(run);
        prev = d;
    }
    let current = match days.last() {
        Some(&last) if last == today || last == today - 1 => run,
        _ => 0,
    };
    (current, longest)
}

/// Time is credited to the day a session started.
const BUCKETS: &str = "SELECT {key} AS name,
        COALESCE(sum(CASE WHEN s.kind = 'read' THEN s.seconds END), 0),
        COALESCE(sum(CASE WHEN s.kind = 'listen' THEN s.seconds END), 0)
     FROM sessions s JOIN items i ON i.id = s.item_id {join}
     WHERE s.started_at >= ?1 AND s.started_at < ?2
     GROUP BY 1 ORDER BY 2 + 3 DESC LIMIT 12";

const FINISHED: &str = "SELECT {key} AS name, count(DISTINCT i.id)
     FROM items i {join}
     WHERE i.finished_at >= ?1 AND i.finished_at < ?2 GROUP BY 1";

fn buckets(conn: &Connection, r: &Range, key: &str, join: &str) -> Result<Vec<Bucket>> {
    let mut out: Vec<Bucket> = {
        let mut stmt = conn.prepare(&BUCKETS.replace("{key}", key).replace("{join}", join))?;
        let v = stmt
            .query_map(params![r.from, r.to], |row| {
                Ok(Bucket { name: row.get(0)?, read_seconds: row.get(1)?, listen_seconds: row.get(2)?, finished: 0 })
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        v
    };
    let mut stmt = conn.prepare(&FINISHED.replace("{key}", key).replace("{join}", join))?;
    let finished = stmt.query_map(params![r.from, r.to], |row| Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?)))?;
    for f in finished {
        let (name, n) = f?;
        match out.iter_mut().find(|b| b.name == name) {
            Some(b) => b.finished = n,
            None => out.push(Bucket { name, read_seconds: 0, listen_seconds: 0, finished: n }),
        }
    }
    Ok(out)
}

fn tops(conn: &Connection, sql: &str, r: &Range) -> Result<Vec<Top>> {
    let mut stmt = conn.prepare(sql)?;
    let v = stmt
        .query_map(params![r.from, r.to], |row| Ok(Top { item_id: row.get(0)?, name: row.get(1)?, detail: row.get(2)?, value: row.get(3)? }))?
        .collect::<std::result::Result<Vec<_>, _>>()?;
    Ok(v)
}

pub fn build(conn: &Connection, r: &Range, now: i64) -> Result<Report> {
    if r.to <= r.from {
        return Err(Error::msg("Pick a date range."));
    }
    let off = r.tz_minutes * 60;
    let p = params![r.from, r.to];
    let mut totals: Totals = conn.query_row(
        "SELECT COALESCE(sum(CASE WHEN kind = 'read' THEN seconds END), 0),
                COALESCE(sum(CASE WHEN kind = 'listen' THEN seconds END), 0),
                COALESCE(sum(pages), 0), count(*)
         FROM sessions WHERE started_at >= ?1 AND started_at < ?2",
        p,
        |row| Ok(Totals { read_seconds: row.get(0)?, listen_seconds: row.get(1)?, pages: row.get(2)?, sessions: row.get(3)?, ..Default::default() }),
    )?;
    (totals.books_finished, totals.audiobooks_finished) = conn.query_row(
        "SELECT count(CASE WHEN kind <> 'audiobook' THEN 1 END), count(CASE WHEN kind = 'audiobook' THEN 1 END)
         FROM items WHERE finished_at >= ?1 AND finished_at < ?2",
        p,
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;

    let days: Vec<Day> = {
        let mut stmt = conn.prepare(
            "SELECT (started_at + ?3) / 86400 AS d,
                    COALESCE(sum(CASE WHEN kind = 'read' THEN seconds END), 0),
                    COALESCE(sum(CASE WHEN kind = 'listen' THEN seconds END), 0)
             FROM sessions WHERE started_at >= ?1 AND started_at < ?2 GROUP BY d ORDER BY d",
        )?;
        let v = stmt
            .query_map(params![r.from, r.to, off], |row| Ok(Day { date: date(row.get(0)?), read_seconds: row.get(1)?, listen_seconds: row.get(2)? }))?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        v
    };
    totals.days_active = days.len() as i64;

    let all_days: Vec<i64> = {
        let mut stmt = conn.prepare("SELECT DISTINCT (started_at + ?1) / 86400 FROM sessions ORDER BY 1")?;
        let v = stmt.query_map([off], |row| row.get(0))?.collect::<std::result::Result<Vec<_>, _>>()?;
        v
    };
    let (streak, longest_streak) = streaks(&all_days, (now + off).div_euclid(86400));

    const AUTHOR_JOIN: &str = "JOIN item_people ip ON ip.item_id = i.id AND ip.role = 'author' JOIN people p ON p.id = ip.person_id";
    Ok(Report {
        totals,
        streak,
        longest_streak,
        days,
        by_category: buckets(
            conn,
            r,
            "COALESCE(c.name, 'No category')",
            "LEFT JOIN item_categories ic ON ic.item_id = i.id LEFT JOIN categories c ON c.id = ic.category_id",
        )?,
        by_language: buckets(conn, r, "COALESCE(NULLIF(i.language, ''), 'Unknown')", "")?,
        by_format: buckets(
            conn,
            r,
            "COALESCE(upper((SELECT f.format FROM item_files x JOIN files f ON f.id = x.file_id WHERE x.item_id = i.id ORDER BY x.track_no LIMIT 1)), 'Other')",
            "",
        )?,
        by_author: buckets(conn, r, "p.name", AUTHOR_JOIN)?,
        top_authors: tops(
            conn,
            "SELECT NULL, p.name, count(DISTINCT i.id) || CASE WHEN count(DISTINCT i.id) = 1 THEN ' book' ELSE ' books' END, sum(s.seconds)
             FROM sessions s JOIN items i ON i.id = s.item_id
             JOIN item_people ip ON ip.item_id = i.id AND ip.role = 'author' JOIN people p ON p.id = ip.person_id
             WHERE s.started_at >= ?1 AND s.started_at < ?2 GROUP BY p.id ORDER BY 4 DESC LIMIT 10",
            r,
        )?,
        longest_finished: tops(
            conn,
            "SELECT i.id, i.title, i.kind, COALESCE(i.pages_or_duration, 0)
             FROM items i WHERE i.finished_at >= ?1 AND i.finished_at < ?2 AND i.pages_or_duration > 0
             ORDER BY i.pages_or_duration DESC LIMIT 10",
            r,
        )?,
        most_returned: tops(
            conn,
            "SELECT i.id, i.title, i.kind, count(DISTINCT (s.started_at + ?3) / 86400)
             FROM sessions s JOIN items i ON i.id = s.item_id
             WHERE s.started_at >= ?1 AND s.started_at < ?2 GROUP BY i.id HAVING count(DISTINCT (s.started_at + ?3) / 86400) > 1
             ORDER BY 4 DESC LIMIT 10"
                .replace("?3", &off.to_string())
                .as_str(),
            r,
        )?,
    })
}

#[tauri::command]
pub fn get_report(state: State<'_, AppState>, range: Range) -> Result<Report> {
    build(&state.conn(), &range, crate::db::now())
}

/// Settings: clear the reading and listening history.
#[tauri::command]
pub fn clear_sessions(state: State<'_, AppState>) -> Result<i64> {
    Ok(state.conn().execute("DELETE FROM sessions", [])? as i64)
}

/// Saves a report as CSV where Subbu picked.
#[tauri::command]
pub fn save_csv(path: String, contents: String) -> Result<()> {
    if !path.to_lowercase().ends_with(".csv") {
        return Err(Error::msg("Save the report as a .csv file."));
    }
    // A BOM so Excel reads Tamil names correctly.
    std::fs::write(&path, format!("\u{feff}{contents}"))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_and_streaks() {
        assert_eq!(date(0), "1970-01-01");
        assert_eq!(date(20_796), "2026-12-09");
        assert_eq!(streaks(&[1, 2, 3, 7, 8], 8), (2, 3));
        assert_eq!(streaks(&[1, 2, 3, 7, 8], 9), (2, 3)); // yesterday still counts
        assert_eq!(streaks(&[1, 2, 3], 9), (0, 3));
        assert_eq!(streaks(&[], 9), (0, 0));
    }

    #[test]
    fn builds_a_report() {
        let mut c = Connection::open_in_memory().unwrap();
        crate::db::migrate(&mut c).unwrap();
        let day = 86_400;
        c.execute_batch(&format!(
            "INSERT INTO items (id, kind, title, sort_title, language, pages_or_duration, added_at) VALUES
               (1, 'ebook', 'Ponniyin Selvan', 'p', 'ta', 2400, 0), (2, 'audiobook', 'Mort', 'm', 'en', 36000, 0);
             INSERT INTO people (id, name, sort_name) VALUES (1, 'Kalki', 'kalki');
             INSERT INTO item_people (item_id, person_id, role) VALUES (1, 1, 'author');
             INSERT INTO sessions (item_id, started_at, seconds, from_locator, to_locator, kind) VALUES
               (1, {d1}, 600, 'page:10', 'page:30', 'read'),
               (1, {d2}, 300, 'page:30', 'page:35', 'read'),
               (2, {d2}, 1200, '0', '1200', 'listen');",
            d1 = 10 * day + 100,
            d2 = 11 * day + 100,
        ))
        .unwrap();
        // The migration's backfill has run already; page counts come from log_session for new rows.
        c.execute("UPDATE sessions SET pages = 20 WHERE id = 1", []).unwrap();
        c.execute("UPDATE sessions SET pages = 5 WHERE id = 2", []).unwrap();
        c.execute("UPDATE items SET read_status = 'finished' WHERE id = 1", []).unwrap();
        let fin: Option<i64> = c.query_row("SELECT finished_at FROM items WHERE id = 1", [], |r| r.get(0)).unwrap();
        assert!(fin.is_some(), "the trigger records when a book was finished");
        c.execute("UPDATE items SET finished_at = ?1 WHERE id = 1", [11 * day]).unwrap();

        let r = build(&c, &Range { from: 0, to: 20 * day, tz_minutes: 0 }, 11 * day + 500).unwrap();
        assert_eq!((r.totals.read_seconds, r.totals.listen_seconds, r.totals.pages), (900, 1200, 25));
        assert_eq!((r.totals.books_finished, r.totals.audiobooks_finished, r.totals.days_active), (1, 0, 2));
        assert_eq!((r.streak, r.longest_streak), (2, 2));
        assert_eq!(r.days[0].date, "1970-01-11");
        assert_eq!(r.top_authors[0].name, "Kalki");
        assert_eq!(r.longest_finished[0].name, "Ponniyin Selvan");
        assert_eq!(r.most_returned[0].value, 2);
        assert_eq!(r.by_language.iter().find(|b| b.name == "ta").unwrap().finished, 1);
        // A late-evening session in India falls on the next local day.
        let r2 = build(&c, &Range { from: 0, to: 20 * day, tz_minutes: -14 * 60 }, 11 * day + 500).unwrap();
        assert_eq!(r2.days[0].date, "1970-01-10");
        // Un-finishing clears the date.
        c.execute("UPDATE items SET read_status = 'reading' WHERE id = 1", []).unwrap();
        let fin: Option<i64> = c.query_row("SELECT finished_at FROM items WHERE id = 1", [], |r| r.get(0)).unwrap();
        assert_eq!(fin, None);
    }
}
