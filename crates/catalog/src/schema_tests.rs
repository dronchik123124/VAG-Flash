use std::path::Path;

use serde::{Serialize, de::DeserializeOwned};
use serde_json::{Value, json};

use crate::schema::{Entity, SchemaSet};
use crate::types::*;

fn schemas() -> SchemaSet {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../catalog/schema");
    SchemaSet::load(&dir).unwrap()
}

fn round_trip<T: Serialize + DeserializeOwned + PartialEq + std::fmt::Debug>(
    set: &SchemaSet,
    entity: Entity,
    example: &Value,
) {
    let typed: T = serde_path_to_error::deserialize(example)
        .unwrap_or_else(|e| panic!("{entity:?} example does not fit the Rust type: {e}"));
    let back = serde_json::to_value(&typed).unwrap();
    assert_eq!(&back, example, "{entity:?} example changed on the way back");
    assert!(set.validate(entity, &back).is_empty());
    assert_eq!(serde_json::from_value::<T>(back).unwrap(), typed);
}

fn rust_accepts(entity: Entity, value: &Value) -> Result<(), String> {
    fn parse<T: DeserializeOwned>(value: &Value) -> Result<(), String> {
        serde_path_to_error::deserialize::<_, T>(value)
            .map(|_| ())
            .map_err(|e| e.to_string())
    }
    match entity {
        Entity::Source => parse::<Source>(value),
        Entity::Family => parse::<Family>(value),
        Entity::Train => parse::<TrainInfo>(value),
        Entity::Build => parse::<Build>(value),
        Entity::Package => parse::<Package>(value),
        Entity::Toolbox => parse::<Toolbox>(value),
        Entity::Procedure => parse::<Procedure>(value),
        Entity::Note => parse::<Note>(value),
        Entity::KnownIssue => parse::<KnownIssue>(value),
        Entity::MapRelease => parse::<MapRelease>(value),
        Entity::Term => parse::<Term>(value),
        Entity::Skin => parse::<Skin>(value),
    }
}

#[test]
fn every_schema_example_loads_into_rust_types_and_back() {
    let set = schemas();
    for entity in Entity::ALL {
        let examples = set.examples(entity);
        assert!(!examples.is_empty(), "{entity:?} schema has no examples");
        for example in &examples {
            let errors = set.validate(entity, example);
            assert!(
                errors.is_empty(),
                "{entity:?} example is invalid: {errors:?}"
            );
            match entity {
                Entity::Source => round_trip::<Source>(&set, entity, example),
                Entity::Family => round_trip::<Family>(&set, entity, example),
                Entity::Train => round_trip::<TrainInfo>(&set, entity, example),
                Entity::Build => round_trip::<Build>(&set, entity, example),
                Entity::Package => round_trip::<Package>(&set, entity, example),
                Entity::Toolbox => round_trip::<Toolbox>(&set, entity, example),
                Entity::Procedure => round_trip::<Procedure>(&set, entity, example),
                Entity::Note => round_trip::<Note>(&set, entity, example),
                Entity::KnownIssue => round_trip::<KnownIssue>(&set, entity, example),
                Entity::MapRelease => round_trip::<MapRelease>(&set, entity, example),
                Entity::Term => round_trip::<Term>(&set, entity, example),
                Entity::Skin => round_trip::<Skin>(&set, entity, example),
            }
        }
    }
}

fn mutate(example: &Value, pointer: &str, value: Option<Value>) -> Value {
    let mut copy = example.clone();
    let (parent, key) = pointer.rsplit_once('/').unwrap();
    let target = copy.pointer_mut(parent).unwrap();
    match (target, value) {
        (Value::Object(map), Some(v)) => {
            map.insert(key.to_owned(), v);
        }
        (Value::Object(map), None) => {
            map.remove(key);
        }
        (Value::Array(items), Some(v)) => items[key.parse::<usize>().unwrap()] = v,
        _ => panic!("cannot mutate {pointer}"),
    }
    copy
}

#[test]
fn invalid_examples_are_rejected_with_readable_errors() {
    let set = schemas();
    // (entity, pointer, replacement or removal, text the schema error mentions, Rust rejects too)
    let cases: Vec<(Entity, &str, Option<Value>, &str, bool)> = vec![
        (
            Entity::Source,
            "/surprise",
            Some(json!(1)),
            "surprise",
            true,
        ),
        (
            Entity::Source,
            "/status",
            Some(json!("broken")),
            "/status",
            true,
        ),
        (
            Entity::Source,
            "/checked",
            Some(json!("2026-13-01")),
            "/checked",
            true,
        ),
        (
            Entity::Source,
            "/url",
            Some(json!("ftp://x")),
            "/url",
            false,
        ),
        (Entity::Source, "/id", Some(json!("Bad Id")), "/id", false),
        (Entity::Family, "/name/uk", None, "uk", true),
        (
            Entity::Family,
            "/suppliers",
            Some(json!([])),
            "/suppliers",
            false,
        ),
        (
            Entity::Train,
            "/builds/0",
            Some(json!("X1")),
            "/builds/0",
            false,
        ),
        (Entity::Build, "/kind", Some(json!("p")), "/kind", true),
        (
            Entity::Build,
            "/sources",
            Some(json!([])),
            "/sources",
            false,
        ),
        (
            Entity::Build,
            "/verified",
            Some(json!("yes")),
            "/verified",
            true,
        ),
        (
            Entity::Package,
            "/files/0/sha256",
            Some(json!("abc")),
            "/files/0/sha256",
            false,
        ),
        (
            Entity::Package,
            "/medium/mode",
            Some(json!("wipe")),
            "/medium/mode",
            true,
        ),
        (
            Entity::Package,
            "/requires/0",
            Some(json!({"nothing": 1})),
            "/requires/0",
            true,
        ),
        (
            Entity::Toolbox,
            "/asset",
            Some(json!("binary")),
            "/asset",
            true,
        ),
        (
            Entity::Procedure,
            "/steps/0/type",
            Some(json!("dance")),
            "/steps/0/type",
            true,
        ),
        (Entity::Procedure, "/steps/0/text/en", None, "en", true),
        (
            Entity::Procedure,
            "/steps",
            Some(json!([])),
            "/steps",
            false,
        ),
        (
            Entity::Note,
            "/points/0/source",
            Some(json!("not a url")),
            "/points/0/source",
            false,
        ),
        (
            Entity::KnownIssue,
            "/severity",
            Some(json!("fatal")),
            "/severity",
            true,
        ),
    ];
    for (entity, pointer, value, mention, rust_rejects) in cases {
        let example = &set.examples(entity)[0];
        let bad = mutate(example, pointer, value);
        let errors = set.validate(entity, &bad);
        assert!(
            !errors.is_empty(),
            "{entity:?} {pointer}: schema accepted it"
        );
        assert!(
            errors.iter().any(|e| e.contains(mention)),
            "{entity:?} {pointer}: errors do not point at the problem: {errors:?}"
        );
        if rust_rejects {
            let err = rust_accepts(entity, &bad).expect_err("Rust type accepted invalid data");
            assert!(!err.is_empty());
        }
    }
}

#[test]
fn verified_defaults_to_false() {
    let set = schemas();
    let example = &set.examples(Entity::Build)[0];
    let build: Build = serde_json::from_value(example.clone()).unwrap();
    assert!(!build.verified);
}

#[test]
fn dates_are_checked() {
    assert!(Date::parse("2024-02-29").is_some());
    assert!(Date::parse("2023-02-29").is_none());
    assert!(Date::parse("2026-1-01").is_none());
    assert!(Date::parse("2026-04-31").is_none());
}
