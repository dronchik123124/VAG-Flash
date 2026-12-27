use std::time::Duration;

use super::keys::MemoryStore;
use super::*;
use vagflash_ai::photo::Reading;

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

fn reading(train: Option<&str>, mu: Option<&str>, hw: &[&str]) -> photo::Outcome {
    photo::Outcome::Read(Reading {
        train: train.map(str::to_owned),
        mu_version: mu.map(str::to_owned),
        hardware_part_numbers: hw.iter().map(|s| (*s).to_owned()).collect(),
        software_part_number: None,
        confidence: Confidence::High,
        unreadable_reason: None,
    })
}

#[test]
fn good_photo_reading_is_parsed_with_our_own_parsers() {
    let r = photo_result(
        reading(Some("MHI2_ER_VWG11_K3342"), Some("1329"), &["3G0 035 816"]),
        AiUsage::default(),
    );
    let train = r.train.unwrap();
    assert_eq!(train.value.as_deref(), Some("MHI2_ER_VWG11_K3342"));
    assert_eq!(r.train_decoded.unwrap().family, "mib2_high");
    assert_eq!(r.mu_version.unwrap().value.as_deref(), Some("MU1329"));
    assert_eq!(
        r.hardware_part_numbers[0].value.as_deref(),
        Some("3G0035816")
    );
    assert_eq!(r.confidence, Some(PhotoConfidence::High));
    assert!(!r.refused);
}

#[test]
fn partial_and_unreadable_photos_keep_what_was_read() {
    let r = photo_result(
        reading(Some("MHI2_ER_VWG11_X1"), None, &[]),
        AiUsage::default(),
    );
    let train = r.train.unwrap();
    assert_eq!(train.read, "MHI2_ER_VWG11_X1");
    assert_eq!(train.value, None);
    assert_eq!(train.error.unwrap().code, "train_invalid_build");
    assert!(r.train_decoded.is_none());
    assert!(r.mu_version.is_none());

    let r = photo_result(
        photo::Outcome::Read(Reading {
            train: None,
            mu_version: None,
            hardware_part_numbers: vec![],
            software_part_number: None,
            confidence: Confidence::Low,
            unreadable_reason: Some("The photo is blurred.".into()),
        }),
        AiUsage::default(),
    );
    assert!(r.train.is_none());
    assert_eq!(
        r.unreadable_reason.as_deref(),
        Some("The photo is blurred.")
    );
}

#[test]
fn refused_photo_has_no_values() {
    let r = photo_result(
        photo::Outcome::Refused {
            category: Some("cyber".into()),
        },
        AiUsage::default(),
    );
    assert!(r.refused);
    assert!(r.train.is_none() && r.confidence.is_none());
}

#[test]
fn rate_limit_error_carries_the_wait() {
    let err = ai_error(&AiError::RateLimited {
        retry_after: Some(Duration::from_secs(20)),
    });
    assert_eq!(err.code, "ai_rate_limited");
    assert_eq!(err.params["seconds"], "20");
}

#[test]
fn a_saved_older_model_moves_to_its_successor() {
    assert_eq!(
        vagflash_ai::current_model("claude-sonnet-5-5"),
        Some("claude-sonnet-5-6")
    );
    assert_eq!(vagflash_ai::current_model("nonsense"), None);
}

/// Limits of Haiku 5.5, the default model, over all strict tools of a request:
/// https://platform.claude.com/docs/en/build-with-claude/structured-outputs
#[test]
fn tools_stay_within_the_default_models_schema_limits() {
    let strict: Vec<_> = tools::definitions()
        .into_iter()
        .filter(|t| t.strict)
        .collect();
    assert!(strict.len() <= 20, "{} strict tools", strict.len());
    let unions = |v: &serde_json::Value| {
        let text = v.to_string();
        text.matches("\"type\":[").count() + text.matches("\"anyOf\"").count()
    };
    let total: usize = strict.iter().map(|t| unions(&t.input_schema)).sum();
    assert!(total <= 16, "{total} nullable properties");
}

#[test]
fn a_refused_request_says_why() {
    let reason = |message: &str| {
        let err = ai_error(&AiError::BadRequest {
            message: message.into(),
        });
        assert_eq!(err.code, "ai_bad_request");
        err.params["reason"].clone()
    };
    assert_eq!(reason("tools: too complex"), "tools: too complex");
    assert_eq!(reason(""), "HTTP 400");
}
