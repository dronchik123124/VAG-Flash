//! Holds the app open while a drive is written. On macOS the writing happens
//! in this very process, so quitting would leave the card half written.

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager, Runtime, Window, WindowEvent};
use tauri_specta::Event;

/// The user tried to close the app during a write; the UI says why it stays.
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type, tauri_specta::Event)]
pub struct CloseBlocked;

pub fn on_window_event<R: Runtime>(window: &Window<R>, event: &WindowEvent) {
    if let WindowEvent::CloseRequested { api, .. } = event
        && blocked(window.app_handle())
    {
        api.prevent_close();
    }
}

/// Whether to stay open, telling the UI when so.
fn blocked<R: Runtime>(app: &AppHandle<R>) -> bool {
    let busy = crate::drives::is_busy(app);
    if busy {
        let _ = CloseBlocked.emit(app);
    }
    busy
}

/// Cmd+Q ends a macOS app without asking it, so the menu gets its own item.
#[cfg(target_os = "macos")]
pub fn init<R: Runtime>(app: &AppHandle<R>) -> tauri::Result<()> {
    use tauri::menu::{Menu, MenuItem};
    const QUIT: &str = "quit";
    let menu = Menu::default(app)?;
    let first = menu.items()?.into_iter().next();
    if let Some(submenu) = first.as_ref().and_then(|item| item.as_submenu()) {
        let count = submenu.items()?.len();
        if count > 0 {
            submenu.remove_at(count - 1)?;
        }
        let title = format!("Quit {}", app.package_info().name);
        submenu.append(&MenuItem::with_id(app, QUIT, title, true, Some("Cmd+Q"))?)?;
    }
    app.set_menu(menu)?;
    app.on_menu_event(|app, event| {
        if event.id() == QUIT && !blocked(app) {
            app.exit(0);
        }
    });
    Ok(())
}

#[cfg(not(target_os = "macos"))]
pub fn init<R: Runtime>(_: &AppHandle<R>) -> tauri::Result<()> {
    Ok(())
}
