//! Reads the YAML sources in `catalog/data/`.
//!
//! Layout: `sources.yaml`, `families.yaml`, `toolboxes.yaml`, `known_issues.yaml`,
//! `map_releases.yaml`, `glossary.yaml`, `skins.yaml` (lists), `trains/<family>.yaml`
//! (`trains` and `builds` lists),
//! `packages/<kind>/<id>.yaml`, `procedures/<id>.yaml` (the id may contain `/`)
//! and `notes/<id>.yaml` (one entity each). Every file is optional.
//! `notes/drafts/` holds unreviewed drafts from `cargo xtask notes draft` and is
//! never loaded.

use std::path::{Path, PathBuf};

use serde::de::DeserializeOwned;
use serde_json::Value;

use crate::bundle::Content;
use crate::check::{self, Problem};
use crate::types::*;

/// One entity as read from disk, kept as JSON for schema validation.
#[derive(Debug, Clone)]
pub struct Document {
    /// Path relative to the data directory, with `/` separators.
    pub file: String,
    /// JSON pointer inside the file; empty for single-entity files.
    pub pointer: String,
    pub entity: Entity,
    pub value: Value,
}

#[derive(Debug, Default)]
pub struct Loaded {
    pub content: Content,
    pub documents: Vec<Document>,
    /// Every file read, relative to the data directory.
    pub files: Vec<String>,
    pub problems: Vec<Problem>,
}

impl Loaded {
    fn problem(&mut self, location: impl Into<String>, message: impl Into<String>) {
        self.problems.push(Problem {
            location: location.into(),
            message: message.into(),
        });
    }
}

/// Unreviewed note drafts, relative to the data directory.
pub const DRAFTS: &str = "notes/drafts/";

fn walk(dir: &Path, out: &mut Vec<PathBuf>) -> std::io::Result<()> {
    let mut entries = std::fs::read_dir(dir)?
        .map(|e| e.map(|e| e.path()))
        .collect::<Result<Vec<_>, _>>()?;
    entries.sort();
    for path in entries {
        let hidden = path
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.starts_with('.'));
        if hidden {
            continue;
        }
        if path.is_dir() {
            walk(&path, out)?;
        } else {
            out.push(path);
        }
    }
    Ok(())
}

fn relative(dir: &Path, path: &Path) -> String {
    path.strip_prefix(dir)
        .unwrap_or(path)
        .components()
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join("/")
}

fn location(file: &str, pointer: &str) -> String {
    if pointer.is_empty() {
        file.to_owned()
    } else {
        format!("{file} {pointer}")
    }
}

fn typed<T: DeserializeOwned>(loaded: &mut Loaded, doc: &Document) -> Option<T> {
    match serde_path_to_error::deserialize::<_, T>(&doc.value) {
        Ok(value) => Some(value),
        Err(err) => {
            let path = err.path().to_string();
            let message = if path == "." {
                err.into_inner().to_string()
            } else {
                format!("{path}: {}", err.into_inner())
            };
            loaded.problem(location(&doc.file, &doc.pointer), message);
            None
        }
    }
}

fn push_doc(
    loaded: &mut Loaded,
    file: &str,
    pointer: String,
    entity: Entity,
    value: Value,
) -> Document {
    let doc = Document {
        file: file.to_owned(),
        pointer,
        entity,
        value,
    };
    loaded.documents.push(doc.clone());
    doc
}

fn list<T: DeserializeOwned>(
    loaded: &mut Loaded,
    file: &str,
    base: &str,
    value: &Value,
    entity: Entity,
) -> Vec<T> {
    let Some(items) = value.as_array() else {
        loaded.problem(location(file, base), "expected a list");
        return Vec::new();
    };
    let mut out = Vec::new();
    for (i, item) in items.iter().enumerate() {
        let doc = push_doc(loaded, file, format!("{base}/{i}"), entity, item.clone());
        out.extend(typed(loaded, &doc));
    }
    out
}

fn single<T: DeserializeOwned>(
    loaded: &mut Loaded,
    file: &str,
    value: Value,
    entity: Entity,
) -> Option<T> {
    let doc = push_doc(loaded, file, String::new(), entity, value);
    typed(loaded, &doc)
}

/// Loads and checks everything under `dir`. Problems are collected, not
/// returned early, so one run reports all of them.
pub fn load(dir: &Path) -> Loaded {
    let mut loaded = Loaded::default();
    let mut paths = Vec::new();
    if let Err(err) = walk(dir, &mut paths) {
        loaded.problem(dir.display().to_string(), format!("cannot read: {err}"));
        return loaded;
    }

    for path in paths {
        let file = relative(dir, &path);
        if file.starts_with(DRAFTS) {
            continue;
        }
        let Some(stem) = file.strip_suffix(".yaml") else {
            loaded.problem(&file, "unexpected file; catalog data files end in .yaml");
            continue;
        };
        let text = match std::fs::read_to_string(&path) {
            Ok(text) => text,
            Err(err) => {
                loaded.problem(&file, format!("cannot read: {err}"));
                continue;
            }
        };
        loaded.files.push(file.clone());
        let value: Value = match serde_yaml_ng::from_str(&text) {
            Ok(value) => value,
            Err(err) => {
                loaded.problem(&file, format!("invalid YAML: {err}"));
                continue;
            }
        };
        let parts: Vec<&str> = stem.split('/').collect();
        match parts.as_slice() {
            ["sources"] => {
                let items = list(&mut loaded, &file, "", &value, Entity::Source);
                loaded.content.sources.extend(items);
            }
            ["families"] => {
                let items = list(&mut loaded, &file, "", &value, Entity::Family);
                loaded.content.families.extend(items);
            }
            ["toolboxes"] => {
                let items = list(&mut loaded, &file, "", &value, Entity::Toolbox);
                loaded.content.toolboxes.extend(items);
            }
            ["known_issues"] => {
                let items = list(&mut loaded, &file, "", &value, Entity::KnownIssue);
                loaded.content.known_issues.extend(items);
            }
            ["map_releases"] => {
                let items = list(&mut loaded, &file, "", &value, Entity::MapRelease);
                loaded.content.map_releases.extend(items);
            }
            ["glossary"] => {
                let items = list(&mut loaded, &file, "", &value, Entity::Term);
                loaded.content.glossary.extend(items);
            }
            ["skins"] => {
                let items = list(&mut loaded, &file, "", &value, Entity::Skin);
                loaded.content.skins.extend(items);
            }
            ["trains", family] => load_trains(&mut loaded, &file, family, &value),
            ["packages", kind, id] => {
                if let Some(package) = single::<Package>(&mut loaded, &file, value, Entity::Package)
                {
                    let expected_kind = serde_json::to_value(package.kind).ok();
                    if expected_kind.as_ref().and_then(Value::as_str) != Some(*kind) {
                        loaded.problem(
                            &file,
                            format!("package kind does not match folder `{kind}`"),
                        );
                    }
                    if package.id != *id {
                        loaded.problem(
                            &file,
                            format!("package id `{}` does not match the file name", package.id),
                        );
                    }
                    loaded.content.packages.push(package);
                }
            }
            ["procedures", ..] => {
                let id = &stem["procedures/".len()..];
                if let Some(procedure) =
                    single::<Procedure>(&mut loaded, &file, value, Entity::Procedure)
                {
                    if procedure.id != id {
                        loaded.problem(
                            &file,
                            format!(
                                "procedure id `{}` does not match the file path",
                                procedure.id
                            ),
                        );
                    }
                    loaded.content.procedures.push(procedure);
                }
            }
            ["notes", id] => {
                if let Some(note) = single::<Note>(&mut loaded, &file, value, Entity::Note) {
                    if note.id != *id {
                        loaded.problem(
                            &file,
                            format!("note id `{}` does not match the file name", note.id),
                        );
                    }
                    loaded.content.notes.push(note);
                }
            }
            _ => loaded.problem(
                &file,
                "unexpected file; see the layout in crates/catalog/src/compile.rs",
            ),
        }
    }

    loaded.content.sort();
    let problems = check::check(&loaded.content);
    loaded.problems.extend(problems);
    loaded
}

fn load_trains(loaded: &mut Loaded, file: &str, family: &str, value: &Value) {
    let Some(map) = value.as_object() else {
        loaded.problem(file, "expected `trains` and `builds` lists");
        return;
    };
    for key in map.keys() {
        if key != "trains" && key != "builds" {
            loaded.problem(
                file,
                format!("unknown key `{key}`; expected `trains` and `builds`"),
            );
        }
    }
    if let Some(trains) = map.get("trains") {
        let trains: Vec<TrainInfo> = list(loaded, file, "/trains", trains, Entity::Train);
        for train in &trains {
            if train.family != family {
                loaded.problem(
                    file,
                    format!(
                        "train {} belongs to family {}, not {family}",
                        train.pattern, train.family
                    ),
                );
            }
        }
        loaded.content.trains.extend(trains);
    }
    if let Some(builds) = map.get("builds") {
        let builds: Vec<Build> = list(loaded, file, "/builds", builds, Entity::Build);
        loaded.content.builds.extend(builds);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn note_drafts_are_not_loaded() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("notes/drafts")).unwrap();
        std::fs::write(dir.path().join("notes/drafts/x.yaml"), "not: [a note").unwrap();
        let loaded = load(dir.path());
        assert!(loaded.problems.is_empty(), "{:?}", loaded.problems);
        assert!(loaded.files.is_empty());
    }
}
