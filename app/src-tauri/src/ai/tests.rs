use std::time::Duration;

use super::keys::MemoryStore;
use super::*;

const SECRET: &str = "sk-ant-api03-never-shown-again";

#[test]
fn saved_key_is_never_part_of_what_the_ui_gets() {
    let keys = MemoryStore::default();
    let before = status(&keys, vagflash_ai::DEFAULT_MODEL.into());
    assert!(!before.has_key);
    save_key(&keys, &format!("  {SECRET}\n")).unwrap();
    let after = status(&keys, vagflash_ai::DEFAULT_MODEL.into());
    assert!(after.has_key);
    assert!(after.keychain_available);
    let json = serde_json::to_string(&after).unwrap();
    assert!(!json.contains(SECRET));
    assert!(!json.contains("sk-ant"));
    assert_eq!(keys.get().unwrap().unwrap().expose(), SECRET);
}

#[test]
fn bad_keys_are_refused_before_the_keychain() {
    let keys = MemoryStore::default();
    assert_eq!(save_key(&keys, "  ").unwrap_err().code, "ai_key_empty");
    assert_eq!(save_key(&keys, "a b").unwrap_err().code, "ai_key_malformed");
    assert!(keys.get().unwrap().is_none());
}

/// The generated bindings are the whole command surface the UI has. No AI
/// command may return a type that could carry the key.
#[test]
fn command_surface_never_returns_the_key() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("bindings.ts");
    crate::ipc::builder()
        .export(specta_typescript::Typescript::default(), &path)
        .unwrap();
    let bindings = std::fs::read_to_string(&path).unwrap();

    let start = bindings
        .find("export type AiStatus = {")
        .expect("AiStatus is exported");
    let body = &bindings[start..];
    let body = &body[..body.find("};").unwrap()];
    let fields: Vec<&str> = body
        .lines()
        .skip(1)
        .map(str::trim)
        .filter(|l| !l.starts_with("/*") && !l.is_empty())
        .filter_map(|l| l.split(':').next())
        .collect();
    assert_eq!(fields, ["has_key", "keychain_available", "model", "models"]);

    for command in ["aiStatus", "aiSaveKey", "aiRemoveKey", "aiSetModel"] {
        let line = bindings
            .lines()
            .find(|l| l.trim_start().starts_with(&format!("{command}:")))
            .unwrap_or_else(|| panic!("{command} is exported"));
        assert!(
            line.contains("typedError<AiStatus, CommandError>"),
            "{line}"
        );
    }
    let test = bindings
        .lines()
        .find(|l| l.trim_start().starts_with("aiTestKey:"))
        .unwrap();
    assert!(test.contains("typedError<null, CommandError>"), "{test}");
}

#[test]
fn rate_limit_error_carries_the_wait() {
    let err = ai_error(&AiError::RateLimited {
        retry_after: Some(Duration::from_secs(20)),
    });
    assert_eq!(err.code, "ai_rate_limited");
    assert_eq!(err.params["seconds"], "20");
}
