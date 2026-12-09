//! Noolagam core: library roots, scanning and the SQLite database.

mod catalog;
mod commands;
mod db;
mod error;
mod extract;
mod metadata;
mod names;
mod scanner;
mod volume;

use std::sync::{Arc, Mutex};

use tauri::Manager;

use commands::AppState;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        // Second launch focuses the first window instead of opening another.
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            if let Some(w) = app.get_webview_window("main") {
                let _ = w.unminimize();
                let _ = w.show();
                let _ = w.set_focus();
            }
        }))
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .setup(|app| {
            // Database and covers live in the app data folder, never in book folders.
            let data_dir = app.path().app_data_dir()?;
            std::fs::create_dir_all(data_dir.join("covers"))?;
            let db_path = data_dir.join("noolagam.db");
            let mut conn = db::open(&db_path)?;
            db::migrate(&mut conn)?;
            app.manage(AppState {
                db: Mutex::new(conn),
                db_path,
                data_dir,
                scan: Arc::new(scanner::ScanControl::default()),
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::library_summary,
            commands::add_root,
            commands::remove_root,
            commands::start_scan,
            commands::cancel_scan,
            commands::scan_running,
            commands::list_items,
            commands::get_item,
            commands::reveal_file,
            commands::get_settings,
            commands::set_setting,
            commands::list_excludes,
            commands::add_exclude,
            commands::remove_exclude,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Noolagam");
}
