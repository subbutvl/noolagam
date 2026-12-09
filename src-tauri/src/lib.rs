//! Noolagam core: library roots, scanning and the SQLite database.

mod adaptations;
mod catalog;
mod chapters;
mod commands;
mod db;
mod drives;
mod dupes;
mod error;
mod extract;
mod backup;
mod edit;
mod combine;
mod groups;
mod missing;
mod reports;
mod links;
mod metadata;
mod names;
mod notes;
mod reader;
mod scanner;
mod tray;
mod volume;

use std::sync::{Arc, Mutex};

use tauri::Manager;

use commands::AppState;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        // Second launch focuses the first window instead of opening another.
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            tray::show_main(app);
        }))
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        // Book files and comic pages for the readers (see reader.rs).
        .register_asynchronous_uri_scheme_protocol("book", |ctx, request, responder| {
            let app = ctx.app_handle().clone();
            std::thread::spawn(move || responder.respond(reader::handle(&app, &request)));
        })
        .manage(tray::TrayState::default())
        .on_window_event(tray::on_window_event)
        .setup(|app| {
            // Database and covers live in the app data folder, never in book folders.
            let data_dir = app.path().app_data_dir()?;
            std::fs::create_dir_all(data_dir.join("covers"))?;
            let db_path = data_dir.join("noolagam.db");
            let mut conn = db::open(&db_path)?;
            db::migrate(&mut conn)?;
            let scan = Arc::new(scanner::ScanControl::default());
            drives::watch(app.handle().clone(), scan.clone(), db_path.clone(), data_dir.clone());
            app.manage(AppState { db: Mutex::new(conn), db_path, data_dir, scan, comics: Default::default() });
            tray::setup(app)?;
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
            commands::list_folder_rules,
            commands::add_folder_rule,
            commands::remove_folder_rule,
            reader::open_book,
            reader::close_book,
            reader::open_audiobook,
            tray::set_now_playing,
            notes::list_notes,
            groups::list_groups,
            backup::export_backup,
            backup::backup_info,
            backup::list_auto_backups,
            backup::restore_backup,
            reports::get_report,
            reports::clear_sessions,
            reports::save_csv,
            edit::save_item_edit,
            edit::create_category,
            edit::rename_category,
            edit::delete_category,
            edit::add_to_category,
            edit::get_edited_fields,
            edit::revert_item_edits,
            missing::missing_info,
            missing::purge_missing,
            missing::locate_file,
            combine::combine_audiobooks,
            links::links_for_item,
            links::link_items,
            links::unlink_items,
            links::add_paired_bookmark,
            links::list_paired_bookmarks,
            links::delete_paired_bookmark,
            adaptations::list_adaptations,
            adaptations::save_adaptation,
            adaptations::delete_adaptation,
            adaptations::set_item_status,
            dupes::find_duplicates,
            dupes::list_duplicates,
            dupes::decide_duplicate,
            dupes::resolve_duplicate_set,
            dupes::recycle_duplicate,
            groups::get_group,
            groups::suggest_groups,
            groups::accept_groups,
            groups::remove_group,
            groups::update_group,
            groups::create_group,
            groups::add_to_group,
            groups::remove_from_group,
            groups::reorder_group,
            groups::set_group_member,
            groups::merge_groups,
            groups::split_group,
            groups::groups_for_item,
            notes::add_note,
            notes::update_note,
            notes::delete_note,
            tray::show_window,
            reader::save_position,
            reader::log_session,
            reader::get_reader_settings,
            reader::set_reader_settings,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Noolagam");
}
