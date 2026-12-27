pub mod ai;
mod boot;
pub mod cache;
pub mod catalog;
pub mod drives;
pub mod error;
pub mod garage;
pub mod help;
mod identify;
mod import;
mod ipc;
mod library;
mod locale;
mod manifest;
pub mod prepare;
mod quit;
mod settings;
pub mod skins;
mod theme;
mod updates;

use tauri::Manager;

pub use error::{CommandError, CommandResult};

pub fn run() {
    let _ = tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .try_init();
    let builder = ipc::builder();

    let result = tauri::Builder::default()
        // Must be registered first so a second launch exits before other plugins start.
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.unminimize();
                let _ = window.show();
                let _ = window.set_focus();
            }
        }))
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_store::Builder::new().build())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .invoke_handler(builder.invoke_handler())
        .on_window_event(quit::on_window_event)
        .setup(move |app| {
            builder.mount_events(app);
            cache::init(app.handle());
            import::init(app.handle());
            library::init(app.handle());
            catalog::init(app.handle())?;
            garage::init(app.handle())?;
            drives::init(app.handle())?;
            prepare::commands::init(app.handle())?;
            ai::init(app.handle())?;
            quit::init(app.handle())?;
            boot::create_main_window(app)?;
            Ok(())
        })
        .run(tauri::generate_context!());

    if let Err(err) = result {
        eprintln!("VAG Flash failed to start: {err}");
        std::process::exit(1);
    }
}
