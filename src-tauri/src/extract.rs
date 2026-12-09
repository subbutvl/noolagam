//! After a scan: run the Python extract utility for files that still need a
//! cover or PDF checks, and store what it reports.
//!
//! The utility ships as a sidecar exe (`noolagam-utils.exe`) next to the app.
//! In debug builds, when the exe hasn't been built, it falls back to the
//! project's venv: `utilities/.venv/Scripts/python.exe utilities/extract/noolagam_extract.py`.

use std::collections::HashMap;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::Ordering;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};

use crate::catalog;
use crate::db;
use crate::error::{Error, Result};
use crate::metadata::Meta;
use crate::scanner::{self, Progress, ScanControl};

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct JobEntry {
    file_id: i64,
    fingerprint: String,
    path: String,
    format: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Line {
    event: String,
    file_id: Option<i64>,
    cover: Option<String>,
    error: Option<String>,
    pdf: Option<PdfInfo>,
}

#[derive(Deserialize)]
struct PdfInfo {
    title: Option<String>,
    author: Option<String>,
    pages: Option<i64>,
    text: Option<String>,
    #[serde(default)]
    encrypted: bool,
}

/// How to start the utility, if we can find it.
fn utility_command() -> Option<Command> {
    let exe_dir = std::env::current_exe().ok()?.parent()?.to_path_buf();
    let sidecar = exe_dir.join("noolagam-utils.exe");
    if sidecar.is_file() {
        return Some(Command::new(sidecar));
    }
    if cfg!(debug_assertions) {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("utilities");
        let py = root.join(".venv").join("Scripts").join("python.exe");
        let script = root.join("extract").join("noolagam_extract.py");
        if py.is_file() && script.is_file() {
            let mut c = Command::new(py);
            c.arg(script);
            return Some(c);
        }
    }
    None
}

/// Process every file still waiting for its cover and checks. Offline drives are left for later.
pub fn run(
    db_path: &Path,
    data_dir: &Path,
    ctl: &ScanControl,
    emit: &dyn Fn(&Progress),
    on_batch: &dyn Fn(),
) -> Result<()> {
    let mut conn = db::open(db_path)?;
    let jobs = pending(&mut conn)?;
    if jobs.is_empty() {
        return Ok(());
    }
    let mut p = Progress {
        root_label: "covers".into(),
        phase: "covers".into(),
        found: jobs.len() as u64,
        ..Default::default()
    };
    emit(&p);

    let Some(mut cmd) = utility_command() else {
        p.phase = "error".into();
        p.message = Some("Cover utility not found, so covers were skipped. See the README to build it.".into());
        emit(&p);
        return Ok(());
    };

    let job_path = data_dir.join("extract-job.json");
    std::fs::write(&job_path, serde_json::to_vec(&jobs).map_err(|e| Error::msg(e.to_string()))?)?;
    cmd.arg("--job")
        .arg(&job_path)
        .arg("--out")
        .arg(data_dir.join("covers"))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let mut child = cmd.spawn()?;
    let stdout = child.stdout.take().ok_or_else(|| Error::msg("no stdout from utility"))?;
    let (tx, rx) = mpsc::channel::<String>();
    std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines().map_while(std::result::Result::ok) {
            if tx.send(line).is_err() {
                break;
            }
        }
    });

    let rel_paths: HashMap<i64, (i64, String)> = jobs_items(&conn)?;
    let mut batch: Vec<Line> = Vec::new();
    let mut last_flush = Instant::now();
    loop {
        if ctl.cancel.load(Ordering::Relaxed) {
            let _ = child.kill();
            flush(&mut conn, &mut batch, &rel_paths)?;
            p.phase = "cancelled".into();
            emit(&p);
            break;
        }
        match rx.recv_timeout(Duration::from_millis(200)) {
            Ok(line) => {
                let Ok(l) = serde_json::from_str::<Line>(&line) else { continue };
                if l.event == "item" {
                    p.done += 1;
                    if l.error.is_some() {
                        p.errors += 1;
                    }
                    batch.push(l);
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                flush(&mut conn, &mut batch, &rel_paths)?;
                on_batch();
                p.phase = "done".into();
                emit(&p);
                break;
            }
        }
        if last_flush.elapsed() > Duration::from_millis(1500) && !batch.is_empty() {
            flush(&mut conn, &mut batch, &rel_paths)?;
            on_batch();
            emit(&p);
            last_flush = Instant::now();
        }
    }
    let _ = child.wait();
    let _ = std::fs::remove_file(&job_path);
    Ok(())
}

/// Files waiting for the utility, on drives that are online now. Extra tracks
/// of a folder audiobook need nothing: the first track carries the cover.
fn pending(conn: &mut Connection) -> Result<Vec<JobEntry>> {
    conn.execute(
        "UPDATE files SET extract_state = 'done'
         WHERE extract_state IS NULL AND id IN (SELECT file_id FROM item_files WHERE track_no > 1)",
        [],
    )?;
    let rows: Vec<(i64, Option<String>, i64, String, String)> = conn
        .prepare(
            "SELECT f.id, f.sample_hash, f.root_id, f.rel_path, f.format FROM files f
             WHERE f.extract_state IS NULL AND f.status = 'ok' ORDER BY f.root_id, f.rel_path",
        )?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)))?
        .collect::<std::result::Result<_, _>>()?;
    let mut roots: HashMap<i64, Option<PathBuf>> = HashMap::new();
    let mut out = Vec::new();
    for (id, hash, root_id, rel, format) in rows {
        let Some(hash) = hash else { continue };
        let root = match roots.get(&root_id) {
            Some(r) => r.clone(),
            None => {
                let r = scanner::resolve_root_path(conn, root_id)?;
                roots.insert(root_id, r.clone());
                r
            }
        };
        let Some(root) = root else { continue }; // offline: try after the next scan
        out.push(JobEntry {
            file_id: id,
            fingerprint: hash,
            path: root.join(&rel).to_string_lossy().into_owned(),
            format,
        });
    }
    Ok(out)
}

/// file id -> (item id, rel path), for applying PDF results.
fn jobs_items(conn: &Connection) -> Result<HashMap<i64, (i64, String)>> {
    let map = conn
        .prepare(
            "SELECT f.id, x.item_id, f.rel_path FROM files f JOIN item_files x ON x.file_id = f.id
             WHERE f.extract_state IS NULL",
        )?
        .query_map([], |r| Ok((r.get(0)?, (r.get(1)?, r.get(2)?))))?
        .collect::<std::result::Result<_, _>>()?;
    Ok(map)
}

fn flush(conn: &mut Connection, batch: &mut Vec<Line>, items: &HashMap<i64, (i64, String)>) -> Result<()> {
    if batch.is_empty() {
        return Ok(());
    }
    let tx = conn.transaction()?;
    for l in batch.drain(..) {
        let Some(file_id) = l.file_id else { continue };
        let state = if l.error.is_some() { "failed" } else { "done" };
        tx.execute(
            "UPDATE files SET extract_state = ?1, thumbnail_path = ?2 WHERE id = ?3",
            params![state, l.cover, file_id],
        )?;
        if let (Some(pdf), Some((item_id, rel))) = (l.pdf, items.get(&file_id)) {
            apply_pdf(&tx, *item_id, rel, &pdf)?;
        }
    }
    tx.commit()?;
    Ok(())
}

/// PDF titles are often junk left by the tool that made them. Keep good ones.
fn useful_title(t: &str) -> bool {
    let l = t.trim().to_lowercase();
    l.chars().count() >= 3
        && !["untitled", "document", "title", "microsoft word", "untitled document"].iter().any(|j| l == *j)
        && !l.starts_with("microsoft word -")
        && ![".pdf", ".doc", ".docx", ".indd", ".qxd"].iter().any(|e| l.ends_with(e))
}

fn apply_pdf(conn: &Connection, item_id: i64, rel: &str, pdf: &PdfInfo) -> Result<()> {
    let meta = Meta {
        title: pdf.title.clone().filter(|t| useful_title(t)),
        authors: pdf
            .author
            .iter()
            .flat_map(|a| a.split([';', '&']))
            .map(|a| a.trim().to_string())
            .filter(|a| a.chars().count() >= 2)
            .collect(),
        ..Default::default()
    };
    catalog::apply_meta(conn, item_id, "ebook", &meta, rel)?;
    if let Some(pages) = pdf.pages {
        conn.execute("UPDATE items SET pages_or_duration = ?1 WHERE id = ?2", params![pages, item_id])?;
    }
    if pdf.encrypted {
        return Ok(()); // password-protected: asks on open, nothing to check
    }
    let text = pdf.text.as_deref().unwrap_or("");
    catalog::set_badge(conn, item_id, "image_only", text == "none")?;
    let legacy = text == "other" && catalog::is_tamil(conn, item_id, rel)?;
    catalog::set_badge(conn, item_id, "legacy_tamil", legacy)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn junk_pdf_titles() {
        assert!(useful_title("Pride and Prejudice"));
        assert!(useful_title("பொன்னியின் செல்வன்"));
        assert!(!useful_title("Microsoft Word - draft3.doc"));
        assert!(!useful_title("Untitled"));
        assert!(!useful_title("scan0001.pdf"));
    }

    #[test]
    fn legacy_tamil_and_image_only_badges() {
        let mut conn = Connection::open_in_memory().unwrap();
        db::migrate(&mut conn).unwrap();
        conn.execute("INSERT INTO items (kind, title, sort_title, added_at) VALUES ('ebook', 'x', 'x', 0)", []).unwrap();
        let pdf = |text: &str| PdfInfo { title: Some("Sivakamiyin Sabatham".into()), author: None, pages: Some(300), text: Some(text.into()), encrypted: false };
        // In a Tamil folder, Latin-only text means a legacy font.
        apply_pdf(&conn, 1, r"Tamil\Kalki\sivakami.pdf", &pdf("other")).unwrap();
        let badges: String = conn.query_row("SELECT badges FROM items WHERE id = 1", [], |r| r.get(0)).unwrap();
        assert_eq!(badges, "legacy_tamil");
        apply_pdf(&conn, 1, r"Tamil\Kalki\sivakami.pdf", &pdf("tamil")).unwrap();
        apply_pdf(&conn, 1, r"Scans\old.pdf", &pdf("none")).unwrap();
        let (badges, pages, title): (String, i64, String) = conn
            .query_row("SELECT badges, pages_or_duration, title FROM items WHERE id = 1", [], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .unwrap();
        assert_eq!(badges, "image_only");
        assert_eq!(pages, 300);
        assert_eq!(title, "Sivakamiyin Sabatham");
    }
}
