//! System tray icon and close-to-tray, so an audiobook keeps playing with the
//! window hidden.
//!
//! The tray menu sends "tray-action" events to the UI, which owns the player.
//! The UI tells Rust what is playing (for the menu text and the close button).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, State, WindowEvent, Wry};

#[derive(Default)]
pub struct TrayState {
    pub playing: AtomicBool,
    items: Mutex<Option<TrayItems>>,
}

struct TrayItems {
    now: MenuItem<Wry>,
    play: MenuItem<Wry>,
}

pub fn show_main(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
        let _ = app.emit("window-shown", ());
    }
}

pub fn setup(app: &tauri::App) -> tauri::Result<()> {
    let now = MenuItem::with_id(app, "now", "Nothing playing", false, None::<&str>)?;
    let play = MenuItem::with_id(app, "toggle", "Play", true, None::<&str>)?;
    let back = MenuItem::with_id(app, "back15", "Back 15 s", true, None::<&str>)?;
    let fwd = MenuItem::with_id(app, "fwd30", "Forward 30 s", true, None::<&str>)?;
    let show = MenuItem::with_id(app, "show", "Show Noolagam", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;
    let sep = || PredefinedMenuItem::separator(app);
    let menu = Menu::with_items(app, &[&now, &sep()?, &play, &back, &fwd, &sep()?, &show, &quit])?;

    let mut tray = TrayIconBuilder::with_id("main")
        .tooltip("Noolagam")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, e| match e.id.as_ref() {
            "show" => show_main(app),
            "quit" => {
                // Let the UI save the listening position first.
                let _ = app.emit("tray-action", "quit");
                let app = app.clone();
                std::thread::spawn(move || {
                    std::thread::sleep(std::time::Duration::from_millis(600));
                    app.exit(0);
                });
            }
            other => {
                let _ = app.emit("tray-action", other);
            }
        })
        .on_tray_icon_event(|tray, e| {
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = e {
                show_main(tray.app_handle());
            }
        });
    if let Some(icon) = app.default_window_icon() {
        tray = tray.icon(icon.clone());
    }
    tray.build(app)?;
    app.state::<TrayState>().items.lock().unwrap_or_else(|e| e.into_inner()).replace(TrayItems { now, play });
    Ok(())
}

/// What the close button does: "quit", "tray", or "auto" (tray while audio plays).
pub fn on_window_event(window: &tauri::Window, event: &WindowEvent) {
    let WindowEvent::CloseRequested { api, .. } = event else { return };
    let app = window.app_handle();
    let setting = app
        .state::<crate::commands::AppState>()
        .conn()
        .query_row("SELECT value FROM settings WHERE key = 'close_action'", [], |r| r.get::<_, String>(0))
        .unwrap_or_else(|_| "auto".into());
    let playing = app.state::<TrayState>().playing.load(Ordering::Relaxed);
    if setting == "tray" || (setting == "auto" && playing) {
        api.prevent_close();
        let _ = window.hide();
        // The UI drops the grid and reader to save memory while hidden.
        let _ = app.emit("window-hidden", ());
    } else {
        let _ = app.emit("tray-action", "quit");
    }
}

/// The UI reports the player state: menu text and close behaviour follow it.
#[tauri::command]
pub fn set_now_playing(state: State<'_, TrayState>, title: Option<String>, playing: bool) {
    state.playing.store(playing, Ordering::Relaxed);
    if let Some(items) = state.items.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
        let text = title.map(|t| if t.chars().count() > 60 { t.chars().take(57).collect::<String>() + "…" } else { t });
        let _ = items.now.set_text(text.as_deref().unwrap_or("Nothing playing"));
        let _ = items.play.set_text(if playing { "Pause" } else { "Play" });
        let _ = items.play.set_enabled(text.is_some());
    }
}

#[tauri::command]
pub fn show_window(app: AppHandle) {
    show_main(&app);
}
