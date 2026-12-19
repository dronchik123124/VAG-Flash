use super::*;
use tauri::test::{MockRuntime, mock_builder, mock_context, noop_assets};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

fn desktop(version: &str) -> Result<tauri::App<MockRuntime>> {
    let mut context = mock_context(noop_assets());
    context.package_info_mut().version = version.parse()?;
    let config: serde_json::Value = serde_json::from_str(include_str!("../../tauri.conf.json"))?;
    context.config_mut().plugins = serde_json::from_value(config["plugins"].clone())?;
    Ok(mock_builder()
        .plugin(tauri_plugin_updater::Builder::new().build())
        .build(context)?)
}

#[test]
fn development_build_starts_with_updates_disabled() -> Result<()> {
    let app = desktop("0.1.0")?;
    for key in [None, Some("  ")] {
        let result = configured(app.handle(), key, "https://example.invalid/latest.json");
        assert!(matches!(result, Err(err) if err.code == "update_disabled"));
    }
    Ok(())
}

#[cfg(any(target_os = "macos", windows))]
#[tokio::test]
#[ignore = "installs signed release artifacts in the desktop verification workflow"]
async fn signed_desktop_update() -> Result<()> {
    use std::env::var;
    let from = var("VAGFLASH_FROM")?;
    let to = var("VAGFLASH_TO")?;
    let app = desktop(&from)?;
    let endpoint = format!(
        "http://127.0.0.1:{}/latest.json",
        var("VAGFLASH_TEST_PORT")?.parse::<u16>()?
    );
    let key = var("VAGFLASH_UPDATER_PUBLIC_KEY")?;
    let builder = configured(app.handle(), Some(&key), &endpoint)?.no_proxy();
    #[cfg(target_os = "macos")]
    let builder = {
        let exe = std::fs::canonicalize(var("VAGFLASH_TEST_EXE")?)?;
        assert!(exe.starts_with(std::env::temp_dir().canonicalize()?));
        assert!(exe.ends_with("VAG Flash.app/Contents/MacOS/vagflash-app"));
        builder.executable_path(exe)
    };
    #[cfg(windows)]
    assert_eq!(var("RUNNER_ENVIRONMENT")?, "github-hosted");
    let updater = builder.build()?;
    let update = updater.check().await?.ok_or("missing update")?;
    assert_eq!(update.version, to);
    let current = desktop(&to)?;
    assert!(
        configured(current.handle(), Some(&key), &endpoint)?
            .build()?
            .restore_update(update.raw_json.clone())?
            .is_none()
    );
    let mut bytes = update.download(|_, _| {}, || {}).await?;
    let mut mismatch = update.raw_json.clone();
    mismatch["version"] = serde_json::json!("9999.0.0");
    assert!(
        updater
            .restore_update(mismatch)?
            .ok_or("missing mismatched offer")?
            .verify(&bytes)
            .is_err()
    );
    bytes[0] ^= 1;
    assert!(update.verify(&bytes).is_err());
    bytes[0] ^= 1;
    println!("Verified {from} -> {to}, rejected modified bytes and mismatched version");
    update.restart_after_install(false).install(bytes)?;
    Ok(())
}
