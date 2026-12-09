//! Notices when a drive is plugged in or removed, so the folder list stays
//! right and a library drive that comes back gets a quick rescan.
//!
//! Polls the drive-letter mask every few seconds. That costs nothing, needs no
//! window hooks, and also catches network drives being mapped.

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use tauri::{AppHandle, Emitter};

use crate::commands::spawn_scan;
use crate::scanner::{self, ScanControl};

#[cfg(windows)]
fn drive_mask() -> u32 {
    // SAFETY: no arguments; returns a bitmask of drive letters.
    unsafe { windows_sys::Win32::Storage::FileSystem::GetLogicalDrives() }
}

#[cfg(not(windows))]
fn drive_mask() -> u32 {
    0
}

/// Roots that can be reached now. Follows drives that changed letter.
fn online_roots(db_path: &PathBuf) -> HashSet<i64> {
    let Ok(conn) = crate::db::open(db_path) else { return HashSet::new() };
    let ids: Vec<i64> = conn
        .prepare("SELECT id FROM library_roots")
        .and_then(|mut s| s.query_map([], |r| r.get(0))?.collect())
        .unwrap_or_default();
    ids.into_iter()
        .filter(|id| matches!(scanner::resolve_root_path(&conn, *id), Ok(Some(_))))
        .collect()
}

pub fn watch(app: AppHandle, ctl: Arc<ScanControl>, db_path: PathBuf, data_dir: PathBuf) {
    let _ = std::thread::Builder::new().name("noolagam-drives".into()).spawn(move || {
        let mut mask = drive_mask();
        let mut online = online_roots(&db_path);
        loop {
            std::thread::sleep(Duration::from_secs(3));
            let now = drive_mask();
            if now == mask {
                continue;
            }
            mask = now;
            // Give a freshly plugged drive a moment to mount.
            std::thread::sleep(Duration::from_millis(1500));
            let next = online_roots(&db_path);
            let back: Vec<i64> = next.difference(&online).copied().collect();
            online = next;
            let _ = app.emit("drives-changed", ());
            if back.is_empty() || !scan_on_plugin(&db_path) {
                continue;
            }
            // Unchanged files are skipped by size and date, so this is quick.
            let _ = spawn_scan(app.clone(), ctl.clone(), db_path.clone(), data_dir.clone(), back);
        }
    });
}

fn scan_on_plugin(db_path: &PathBuf) -> bool {
    crate::db::open(db_path)
        .and_then(|c| {
            Ok(c.query_row("SELECT value FROM settings WHERE key = 'scan_on_plugin'", [], |r| r.get::<_, String>(0))
                .unwrap_or_else(|_| "1".into()))
        })
        .map(|v| v != "0")
        .unwrap_or(true)
}
