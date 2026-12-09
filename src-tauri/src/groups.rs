//! Series and magazine groups.
//!
//! Groups are virtual: they never move files. After each scan the app
//! suggests groups from the books' own series metadata (high confidence) and
//! from titles that end in an issue number or date (medium). Suggestions wait
//! in a review list; nothing is grouped silently. Any change Subbu makes turns
//! a group manual, and scans never touch manual or rejected groups.

use std::collections::HashMap;

use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;
use tauri::State;

use crate::commands::AppState;
use crate::db::now;
use crate::error::{Error, Result};

// ---------- title parsing ----------

const MONTHS: &[(&str, u32)] = &[
    ("january", 1), ("jan", 1), ("february", 2), ("feb", 2), ("march", 3), ("mar", 3), ("april", 4), ("apr", 4),
    ("may", 5), ("june", 6), ("jun", 6), ("july", 7), ("jul", 7), ("august", 8), ("aug", 8), ("september", 9),
    ("sept", 9), ("sep", 9), ("october", 10), ("oct", 10), ("november", 11), ("nov", 11), ("december", 12), ("dec", 12),
];
const ISSUE_WORDS: &[&str] = &["issue", "no", "number", "vol", "volume", "part", "book", "edition", "ed", "இதழ்", "பாகம்"];
const SEPARATORS: &[char] = &[' ', '-', '.', '_', '/', ',', '#', ':', '(', ')', '[', ']', '–', '—'];

#[derive(Debug, PartialEq)]
pub struct Issue {
    /// The title without the issue part, as written.
    pub base: String,
    /// YYYY-MM or YYYY-MM-DD when the title has a date.
    pub date: Option<String>,
    pub number: Option<f64>,
}

/// "Kumudam 2023-05", "India Today - May 2023", "Ponniyin Selvan Part 2",
/// "Tinkle #712". Returns None when nothing issue-like ends the title.
pub fn parse_issue(title: &str) -> Option<Issue> {
    // Word boundaries as byte offsets, so the base keeps its own spelling.
    let mut words: Vec<(usize, &str)> = Vec::new();
    let mut start = None;
    for (i, c) in title.char_indices() {
        if SEPARATORS.contains(&c) {
            if let Some(s) = start.take() {
                words.push((s, &title[s..i]));
            }
        } else if start.is_none() {
            start = Some(i);
        }
    }
    if let Some(s) = start {
        words.push((s, &title[s..]));
    }
    let (mut year, mut month, mut day, mut number) = (None::<u32>, None::<u32>, None::<u32>, None::<f64>);
    let mut nums: Vec<u32> = Vec::new();
    let mut cut = words.len();
    while cut > 0 {
        let w = words[cut - 1].1;
        let lw = w.to_lowercase();
        if let Some(&(_, m)) = MONTHS.iter().find(|(n, _)| *n == lw) {
            if month.is_some() {
                break;
            }
            month = Some(m);
        } else if ISSUE_WORDS.contains(&lw.as_str()) || lw == "no." {
            // An issue word only counts right before a number we took.
        } else if !w.is_empty() && w.chars().all(|c| c.is_ascii_digit()) && w.len() <= 4 {
            let n: u32 = w.parse().ok()?;
            if w.len() == 4 && (1900..=2100).contains(&n) && year.is_none() {
                year = Some(n);
            } else {
                nums.push(n);
            }
        } else {
            break;
        }
        cut -= 1;
    }
    if cut == 0 || (year.is_none() && month.is_none() && nums.is_empty()) {
        return None;
    }
    // Leading issue words that belong to the base ("Book Club") are fine;
    // trailing ones without a number after them are not part of the issue.
    let base = title[..words[cut].0].trim_end_matches(SEPARATORS).trim().to_string();
    if base.is_empty() {
        return None;
    }
    let date = match year {
        Some(y) => {
            // Numbers next to a year are month and day: 2023-05-01 or 01-05-2023.
            nums.reverse();
            let mut it = nums.iter().copied().filter(|n| *n >= 1);
            if month.is_none() {
                month = it.next().filter(|m| *m <= 12);
            }
            day = it.next().filter(|d| *d <= 31);
            Some(match (month, day) {
                (Some(m), Some(d)) => format!("{y:04}-{m:02}-{d:02}"),
                (Some(m), None) => format!("{y:04}-{m:02}"),
                _ => format!("{y:04}"),
            })
        }
        None => {
            if month.is_some() {
                return None; // "Something May" is not an issue
            }
            number = nums.first().map(|n| *n as f64);
            None
        }
    };
    let _ = day;
    Some(Issue { base, date, number })
}

/// Lower-case, punctuation-free, "the" dropped: the key two names share.
pub fn match_key(name: &str) -> String {
    let lower = name.to_lowercase();
    let words: Vec<&str> = lower.split(SEPARATORS).filter(|w| !w.is_empty() && *w != "'" && *w != "&").collect();
    let words = if words.first() == Some(&"the") && words.len() > 1 { &words[1..] } else { &words[..] };
    words.join(" ")
}

// ---------- suggestions ----------

struct Cand {
    kind: &'static str,
    name: String,
    confidence: &'static str,
    members: Vec<(i64, Option<f64>, Option<String>)>,
}

/// Build or extend suggested groups. Returns how many new suggestions appeared.
pub fn suggest(conn: &Connection) -> Result<usize> {
    let rows: Vec<(i64, String, Option<String>, Option<f64>)> = {
        let mut stmt = conn.prepare("SELECT id, title, series, series_index FROM items")?;
        let v = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?.collect::<std::result::Result<Vec<_>, _>>()?;
        v
    };
    let mut cands: HashMap<String, Cand> = HashMap::new();
    for (id, title, series, index) in rows {
        if let Some(s) = series.filter(|s| !s.trim().is_empty()) {
            let key = format!("series:{}", match_key(&s));
            let c = cands.entry(key).or_insert_with(|| Cand { kind: "series", name: s.trim().to_string(), confidence: "high", members: vec![] });
            c.confidence = "high";
            c.members.push((id, index, None));
        } else if let Some(issue) = parse_issue(&title) {
            let (kind, key) = if issue.date.is_some() {
                ("magazine", format!("magazine:{}", match_key(&issue.base)))
            } else {
                ("series", format!("series:{}", match_key(&issue.base)))
            };
            let c = cands.entry(key).or_insert_with(|| Cand { kind, name: issue.base.clone(), confidence: "medium", members: vec![] });
            c.members.push((id, issue.number, issue.date));
        }
    }
    let mut created = 0;
    for (key, c) in cands {
        let min = if c.confidence == "high" { 2 } else { 3 };
        let existing: Option<(i64, String, String)> = conn
            .query_row("SELECT id, source, status FROM groups WHERE match_key = ?1 ORDER BY id LIMIT 1", [&key], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?))
            })
            .optional()?;
        let gid = match existing {
            Some((_, source, status)) if source == "manual" || status == "rejected" => continue,
            Some((id, _, _)) => id,
            None => {
                if c.members.len() < min {
                    continue;
                }
                // Books already in an accepted group of the same name are not suggested again.
                conn.execute(
                    "INSERT INTO groups (type, name, source, status, match_key, confidence, created_at)
                     VALUES (?1, ?2, 'suggested', 'suggested', ?3, ?4, ?5)",
                    params![c.kind, c.name, key, c.confidence, now()],
                )?;
                created += 1;
                conn.last_insert_rowid()
            }
        };
        for (item, pos, date) in &c.members {
            conn.execute(
                "INSERT OR IGNORE INTO group_members (group_id, item_id, position, issue_date) VALUES (?1, ?2, ?3, ?4)",
                params![gid, item, pos, date],
            )?;
        }
    }
    Ok(created)
}

// ---------- reading ----------

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GroupSummary {
    pub id: i64,
    #[serde(rename = "type")]
    pub kind: String,
    pub name: String,
    pub source: String,
    pub status: String,
    pub confidence: String,
    pub count: i64,
    /// Thumbnails of the first few books, in order.
    pub covers: Vec<Option<String>>,
    pub titles: Vec<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Member {
    pub item_id: i64,
    pub title: String,
    pub authors: String,
    pub kind: String,
    pub format: String,
    pub cover: Option<String>,
    pub position: Option<f64>,
    pub issue_date: Option<String>,
}

const MEMBER_ORDER: &str = "m.issue_date IS NULL, m.issue_date, m.position IS NULL, m.position, i.sort_title COLLATE NOCASE";

pub fn members(conn: &Connection, group_id: i64) -> Result<Vec<Member>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT i.id, i.title,
                COALESCE((SELECT group_concat(p.name, ', ') FROM item_people ip JOIN people p ON p.id = ip.person_id
                          WHERE ip.item_id = i.id AND ip.role = 'author'), ''),
                i.kind, COALESCE(f.format, ''), f.thumbnail_path, m.position, m.issue_date
         FROM group_members m JOIN items i ON i.id = m.item_id
         LEFT JOIN files f ON f.id = (SELECT file_id FROM item_files WHERE item_id = i.id ORDER BY track_no LIMIT 1)
         WHERE m.group_id = ?1 ORDER BY {MEMBER_ORDER}"
    ))?;
    let v = stmt
        .query_map([group_id], |r| {
            Ok(Member {
                item_id: r.get(0)?,
                title: r.get(1)?,
                authors: r.get(2)?,
                kind: r.get(3)?,
                format: r.get(4)?,
                cover: r.get(5)?,
                position: r.get(6)?,
                issue_date: r.get(7)?,
            })
        })?
        .collect::<std::result::Result<Vec<_>, _>>()?;
    Ok(v)
}

pub fn list(conn: &Connection, status: Option<&str>, kind: Option<&str>) -> Result<Vec<GroupSummary>> {
    let mut stmt = conn.prepare(
        "SELECT g.id, g.type, g.name, g.source, g.status, g.confidence,
                (SELECT count(*) FROM group_members WHERE group_id = g.id)
         FROM groups g
         WHERE (?1 IS NULL OR g.status = ?1) AND (?2 IS NULL OR g.type = ?2) AND g.status <> 'rejected'
         ORDER BY g.confidence = 'high' DESC, g.name COLLATE NOCASE",
    )?;
    let rows = stmt
        .query_map(params![status, kind], |r| {
            Ok(GroupSummary {
                id: r.get(0)?,
                kind: r.get(1)?,
                name: r.get(2)?,
                source: r.get(3)?,
                status: r.get(4)?,
                confidence: r.get(5)?,
                count: r.get(6)?,
                covers: vec![],
                titles: vec![],
            })
        })?
        .collect::<std::result::Result<Vec<_>, _>>()?;
    let mut out = Vec::with_capacity(rows.len());
    for mut g in rows.into_iter().filter(|g| g.count > 0) {
        let m = members(conn, g.id)?;
        g.covers = m.iter().take(4).map(|m| m.cover.clone()).collect();
        g.titles = m.iter().take(8).map(|m| m.title.clone()).collect();
        out.push(g);
    }
    Ok(out)
}

fn touch(conn: &Connection, group_id: i64) -> Result<()> {
    // Any edit by Subbu makes the group his: scans never change it again.
    conn.execute("UPDATE groups SET source = 'manual' WHERE id = ?1", [group_id])?;
    Ok(())
}

fn check_type(t: &str) -> Result<()> {
    if t == "series" || t == "magazine" {
        Ok(())
    } else {
        Err(Error::msg(format!("Unknown group type: {t}")))
    }
}

pub fn create(conn: &Connection, kind: &str, name: &str, item_ids: &[i64]) -> Result<i64> {
    check_type(kind)?;
    let name = name.trim();
    if name.is_empty() {
        return Err(Error::msg("A group needs a name."));
    }
    conn.execute(
        "INSERT INTO groups (type, name, source, status, match_key, created_at) VALUES (?1, ?2, 'manual', 'accepted', ?3, ?4)",
        params![kind, name, format!("{kind}:{}", match_key(name)), now()],
    )?;
    let id = conn.last_insert_rowid();
    add_members(conn, id, item_ids)?;
    Ok(id)
}

pub fn add_members(conn: &Connection, group_id: i64, item_ids: &[i64]) -> Result<()> {
    for item in item_ids {
        let next: f64 = conn.query_row(
            "SELECT COALESCE(max(position), 0) + 1 FROM group_members WHERE group_id = ?1",
            [group_id],
            |r| r.get(0),
        )?;
        // A book's own series number wins over "next in line".
        let own: Option<f64> = conn.query_row("SELECT series_index FROM items WHERE id = ?1", [item], |r| r.get(0)).optional()?.flatten();
        conn.execute(
            "INSERT OR IGNORE INTO group_members (group_id, item_id, position) VALUES (?1, ?2, ?3)",
            params![group_id, item, own.unwrap_or(next)],
        )?;
    }
    Ok(())
}

pub fn merge(conn: &Connection, target: i64, sources: &[i64]) -> Result<()> {
    for s in sources.iter().filter(|s| **s != target) {
        conn.execute(
            "INSERT OR IGNORE INTO group_members (group_id, item_id, position, issue_date)
             SELECT ?1, item_id, position, issue_date FROM group_members WHERE group_id = ?2",
            params![target, s],
        )?;
        remove(conn, *s)?;
    }
    touch(conn, target)
}

/// Suggested groups become rejected (so the suggestion doesn't come back);
/// manual ones are deleted. Books are never touched.
pub fn remove(conn: &Connection, id: i64) -> Result<()> {
    let source: Option<String> = conn.query_row("SELECT source FROM groups WHERE id = ?1", [id], |r| r.get(0)).optional()?;
    conn.execute("DELETE FROM group_members WHERE group_id = ?1", [id])?;
    if source.as_deref() == Some("suggested") {
        conn.execute("UPDATE groups SET status = 'rejected' WHERE id = ?1", [id])?;
    } else {
        conn.execute("DELETE FROM groups WHERE id = ?1", [id])?;
    }
    Ok(())
}

// ---------- commands ----------

#[tauri::command]
pub fn list_groups(state: State<'_, AppState>, status: Option<String>, kind: Option<String>) -> Result<Vec<GroupSummary>> {
    list(&state.conn(), status.as_deref(), kind.as_deref())
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GroupDetail {
    pub id: i64,
    #[serde(rename = "type")]
    pub kind: String,
    pub name: String,
    pub source: String,
    pub status: String,
    pub members: Vec<Member>,
}

#[tauri::command]
pub fn get_group(state: State<'_, AppState>, id: i64) -> Result<GroupDetail> {
    let conn = state.conn();
    let (kind, name, source, status) = conn.query_row("SELECT type, name, source, status FROM groups WHERE id = ?1", [id], |r| {
        Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
    })?;
    Ok(GroupDetail { id, kind, name, source, status, members: members(&conn, id)? })
}

#[tauri::command]
pub fn suggest_groups(state: State<'_, AppState>) -> Result<usize> {
    suggest(&state.conn())
}

#[tauri::command]
pub fn accept_groups(state: State<'_, AppState>, ids: Vec<i64>) -> Result<()> {
    let conn = state.conn();
    for id in ids {
        conn.execute("UPDATE groups SET status = 'accepted' WHERE id = ?1 AND status = 'suggested'", [id])?;
    }
    Ok(())
}

#[tauri::command]
pub fn remove_group(state: State<'_, AppState>, id: i64) -> Result<()> {
    remove(&state.conn(), id)
}

#[tauri::command]
pub fn update_group(state: State<'_, AppState>, id: i64, name: String, kind: String) -> Result<()> {
    check_type(&kind)?;
    let name = name.trim();
    if name.is_empty() {
        return Err(Error::msg("A group needs a name."));
    }
    let conn = state.conn();
    conn.execute("UPDATE groups SET name = ?2, type = ?3 WHERE id = ?1", params![id, name, kind])?;
    touch(&conn, id)
}

#[tauri::command]
pub fn create_group(state: State<'_, AppState>, kind: String, name: String, item_ids: Vec<i64>) -> Result<i64> {
    create(&state.conn(), &kind, &name, &item_ids)
}

#[tauri::command]
pub fn add_to_group(state: State<'_, AppState>, group_id: i64, item_ids: Vec<i64>) -> Result<()> {
    let conn = state.conn();
    add_members(&conn, group_id, &item_ids)?;
    touch(&conn, group_id)
}

#[tauri::command]
pub fn remove_from_group(state: State<'_, AppState>, group_id: i64, item_ids: Vec<i64>) -> Result<()> {
    let conn = state.conn();
    for item in item_ids {
        conn.execute("DELETE FROM group_members WHERE group_id = ?1 AND item_id = ?2", params![group_id, item])?;
    }
    touch(&conn, group_id)
}

/// Number the books 1, 2, 3… in the order given (dates are kept).
#[tauri::command]
pub fn reorder_group(state: State<'_, AppState>, group_id: i64, item_ids: Vec<i64>) -> Result<()> {
    let conn = state.conn();
    for (i, item) in item_ids.iter().enumerate() {
        conn.execute(
            "UPDATE group_members SET position = ?3 WHERE group_id = ?1 AND item_id = ?2",
            params![group_id, item, (i + 1) as f64],
        )?;
    }
    // Dates would override the order; a hand-made order drops them.
    conn.execute("UPDATE group_members SET issue_date = NULL WHERE group_id = ?1", [group_id])?;
    touch(&conn, group_id)
}

#[tauri::command]
pub fn set_group_member(state: State<'_, AppState>, group_id: i64, item_id: i64, position: Option<f64>, issue_date: Option<String>) -> Result<()> {
    let conn = state.conn();
    let date = issue_date.map(|d| d.trim().to_string()).filter(|d| !d.is_empty());
    conn.execute(
        "UPDATE group_members SET position = ?3, issue_date = ?4 WHERE group_id = ?1 AND item_id = ?2",
        params![group_id, item_id, position, date],
    )?;
    touch(&conn, group_id)
}

#[tauri::command]
pub fn merge_groups(state: State<'_, AppState>, target: i64, sources: Vec<i64>) -> Result<()> {
    merge(&state.conn(), target, &sources)
}

/// Move some books into a new group of their own.
#[tauri::command]
pub fn split_group(state: State<'_, AppState>, group_id: i64, item_ids: Vec<i64>, name: String) -> Result<i64> {
    let conn = state.conn();
    let kind: String = conn.query_row("SELECT type FROM groups WHERE id = ?1", [group_id], |r| r.get(0))?;
    let id = create(&conn, &kind, &name, &item_ids)?;
    for item in &item_ids {
        conn.execute("DELETE FROM group_members WHERE group_id = ?1 AND item_id = ?2", params![group_id, item])?;
    }
    touch(&conn, group_id)?;
    Ok(id)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ItemGroup {
    pub id: i64,
    pub name: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub status: String,
}

#[tauri::command]
pub fn groups_for_item(state: State<'_, AppState>, item_id: i64) -> Result<Vec<ItemGroup>> {
    let conn = state.conn();
    let mut stmt = conn.prepare(
        "SELECT g.id, g.name, g.type, g.status FROM group_members m JOIN groups g ON g.id = m.group_id
         WHERE m.item_id = ?1 AND g.status <> 'rejected' ORDER BY g.name",
    )?;
    let v = stmt
        .query_map([item_id], |r| Ok(ItemGroup { id: r.get(0)?, name: r.get(1)?, kind: r.get(2)?, status: r.get(3)? }))?
        .collect::<std::result::Result<Vec<_>, _>>()?;
    Ok(v)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn issues_from_titles() {
        let p = |t: &str| parse_issue(t).map(|i| (i.base, i.date, i.number));
        assert_eq!(p("Kumudam 2023-05"), Some(("Kumudam".into(), Some("2023-05".into()), None)));
        assert_eq!(p("India Today - May 2023"), Some(("India Today".into(), Some("2023-05".into()), None)));
        assert_eq!(p("Ananda Vikatan 2024.01.17"), Some(("Ananda Vikatan".into(), Some("2024-01-17".into()), None)));
        assert_eq!(p("Ponniyin Selvan Part 2"), Some(("Ponniyin Selvan".into(), None, Some(2.0))));
        assert_eq!(p("Tinkle #712"), Some(("Tinkle".into(), None, Some(712.0))));
        assert_eq!(p("பொன்னியின் செல்வன் பாகம் 3"), Some(("பொன்னியின் செல்வன்".into(), None, Some(3.0))));
        assert_eq!(p("1984"), None);
        assert_eq!(p("Pride and Prejudice"), None);
        assert_eq!(p("The Girl Who Played in May"), None);
        assert_eq!(match_key("The Lord of the Rings"), "lord of the rings");
        assert_eq!(match_key("Discworld, "), "discworld");
    }

    fn library() -> Connection {
        let mut conn = Connection::open_in_memory().unwrap();
        crate::db::migrate(&mut conn).unwrap();
        conn.execute_batch(
            "INSERT INTO items (id, kind, title, sort_title, added_at, series, series_index) VALUES
               (1, 'ebook', 'Guards! Guards!', 'guards', 0, 'Discworld', 8),
               (2, 'ebook', 'Mort', 'mort', 0, 'Discworld', 4),
               (3, 'ebook', 'Kumudam 2023-05', 'k5', 0, NULL, NULL),
               (4, 'ebook', 'Kumudam 2023-06', 'k6', 0, NULL, NULL),
               (5, 'ebook', 'Kumudam 2023-04', 'k4', 0, NULL, NULL),
               (6, 'ebook', 'Lonely Book', 'l', 0, NULL, NULL),
               (7, 'ebook', 'Tinkle 1', 't1', 0, NULL, NULL),
               (8, 'ebook', 'Tinkle 2', 't2', 0, NULL, NULL);",
        )
        .unwrap();
        conn
    }

    #[test]
    fn suggestions_respect_rejections_and_manual_edits() {
        let conn = library();
        assert_eq!(suggest(&conn).unwrap(), 2); // Discworld (high), Kumudam (3 issues); Tinkle has only 2
        let groups = list(&conn, Some("suggested"), None).unwrap();
        let disc = groups.iter().find(|g| g.name == "Discworld").unwrap();
        assert_eq!(disc.confidence, "high");
        assert_eq!(disc.titles, vec!["Mort", "Guards! Guards!"]);
        let kum = groups.iter().find(|g| g.name == "Kumudam").unwrap();
        assert_eq!(kum.kind, "magazine");
        assert_eq!(kum.titles, vec!["Kumudam 2023-04", "Kumudam 2023-05", "Kumudam 2023-06"]);

        // Rejected stays rejected; a new Kumudam issue doesn't bring it back.
        remove(&conn, kum.id).unwrap();
        conn.execute("INSERT INTO items (id, kind, title, sort_title, added_at) VALUES (9, 'ebook', 'Kumudam 2023-07', 'k7', 0)", []).unwrap();
        assert_eq!(suggest(&conn).unwrap(), 0);
        assert!(list(&conn, None, Some("magazine")).unwrap().is_empty());

        // A manual edit (taking Mort out) survives the next scan.
        conn.execute("DELETE FROM group_members WHERE group_id = ?1 AND item_id = 2", [disc.id]).unwrap();
        touch(&conn, disc.id).unwrap();
        suggest(&conn).unwrap();
        assert_eq!(members(&conn, disc.id).unwrap().len(), 1);

        // New books in an untouched suggestion join it.
        let manual = create(&conn, "series", "Tinkle", &[7]).unwrap();
        assert_eq!(members(&conn, manual).unwrap().len(), 1);
        merge(&conn, manual, &[disc.id]).unwrap();
        assert_eq!(members(&conn, manual).unwrap().len(), 2);
    }
}
