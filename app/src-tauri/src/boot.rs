use tauri::{App, WebviewWindowBuilder};

use crate::{
    locale::{self, Locale},
    settings,
    theme::{self, Theme},
};

/// Builds the main window from its tauri.conf.json entry. Done here rather
/// than by Tauri because the initialization script depends on stored settings,
/// which can only be read once the app runs.
pub fn create_main_window(app: &App) -> tauri::Result<()> {
    let Some(config) = app.config().app.windows.iter().find(|w| w.label == "main") else {
        return Ok(());
    };
    let theme: Theme = settings::get(app.handle(), theme::SETTING_KEY);
    let locale = locale::current(app.handle());
    WebviewWindowBuilder::from_config(app.handle(), config)?
        .theme(theme::native_theme(theme))
        .initialization_script(init_script(theme, locale))
        .build()?;
    if settings::take_just_updated(app.handle()) {
        come_forward();
    }
    Ok(())
}

/// Tauri restarts the app with `open -g`, so its window opens behind the
/// others, and macOS ignores a background app that asks for focus itself.
/// Opening the running bundle once more brings it to the front.
#[cfg(target_os = "macos")]
fn come_forward() {
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    // <bundle>.app/Contents/MacOS/<binary>
    if let Some(bundle) = exe.ancestors().nth(3)
        && bundle.extension().is_some_and(|e| e == "app")
    {
        let mut open = std::process::Command::new("/usr/bin/open");
        open.arg(bundle);
        std::thread::spawn(move || open.status());
    }
}

#[cfg(not(target_os = "macos"))]
fn come_forward() {}

/// Runs before any page script, so the first paint already has the right theme and language.
fn init_script(theme: Theme, locale: Locale) -> String {
    format!(
        r"(() => {{
  const apply = () => {{
    const root = document.documentElement;
    root.dataset.theme = '{theme}';
    root.lang = '{locale}';
  }};
  if (document.documentElement) {{
    apply();
  }} else {{
    new MutationObserver((_, observer) => {{
      if (document.documentElement) {{
        observer.disconnect();
        apply();
      }}
    }}).observe(document, {{ childList: true }});
  }}
}})();",
        theme = theme.as_str(),
        locale = locale.as_str(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn init_script_sets_theme_and_lang() {
        let script = init_script(Theme::Dark, Locale::Uk);
        assert!(script.contains("root.dataset.theme = 'dark'"));
        assert!(script.contains("root.lang = 'uk'"));
    }
}
