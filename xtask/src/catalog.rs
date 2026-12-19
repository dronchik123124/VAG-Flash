//! `cargo xtask catalog {check,build,sign}`.

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, bail};
use clap::Subcommand;
use vagflash_catalog::compile::{self, Loaded};
use vagflash_catalog::schema::SchemaSet;
use vagflash_catalog::types::Date;
use vagflash_catalog::{Catalog, CatalogVersion, Content, signature};

use crate::lint_ui;

const KEY_ENV: &str = "VAGFLASH_CATALOG_KEY";
const PASSWORD_ENV: &str = "VAGFLASH_CATALOG_KEY_PASSWORD";

#[derive(Subcommand)]
pub enum Command {
    /// Validate catalog data against the schema and cross-references.
    Check,
    /// Compile the catalog into target/catalog/catalog.json.
    Build {
        /// Version to write (YYYY-MM-DD.N). By default today's UTC date, with the
        /// counter raised when the previous build from today had other content.
        #[arg(long)]
        version: Option<String>,
        /// Keep a documentation build separate from the signed release catalog.
        #[arg(long)]
        out_dir: Option<PathBuf>,
    },
    /// Sign target/catalog/catalog.json with the secret key in VAGFLASH_CATALOG_KEY.
    Sign,
}

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..")
}

fn output_dir(root: &Path) -> PathBuf {
    root.join("target/catalog")
}

pub fn run(command: Command) -> Result<()> {
    let root = root();
    match command {
        Command::Check => {
            let loaded = check(&root.join("catalog/data"), &root.join("catalog/schema"))?;
            report(&loaded.1)?;
            let c = &loaded.0.content;
            println!(
                "catalog check: ok ({} sources, {} families, {} trains, {} builds, {} transitions, {} packages, {} toolboxes, {} procedures, {} notes, {} known issues)",
                c.sources.len(),
                c.families.len(),
                c.trains.len(),
                c.builds.len(),
                c.builds
                    .iter()
                    .filter_map(|b| b.firmware.as_ref())
                    .map(|f| f.transitions.len())
                    .sum::<usize>(),
                c.packages.len(),
                c.toolboxes.len(),
                c.procedures.len(),
                c.notes.len(),
                c.known_issues.len()
            );
            Ok(())
        }
        Command::Build { version, out_dir } => {
            let version = version
                .map(|v| {
                    CatalogVersion::parse(&v)
                        .with_context(|| format!("`{v}` is not a catalog version (YYYY-MM-DD.N)"))
                })
                .transpose()?;
            let path = build(
                &root.join("catalog/data"),
                &root.join("catalog/schema"),
                &out_dir.unwrap_or_else(|| output_dir(&root)),
                version,
                today()?,
            )?;
            println!("catalog build: wrote {}", path.display());
            Ok(())
        }
        Command::Sign => {
            let key = std::env::var(KEY_ENV)
                .with_context(|| format!("{KEY_ENV} is not set; see catalog/keys/README.md"))?;
            let password = std::env::var(PASSWORD_ENV).ok();
            let public = root.join("catalog/keys/catalog.pub");
            let public = std::fs::read_to_string(&public).with_context(|| {
                format!(
                    "{} is missing; see catalog/keys/README.md",
                    public.display()
                )
            })?;
            let path = sign(&output_dir(&root), &key, password, &public)?;
            println!("catalog sign: wrote {}", path.display());
            Ok(())
        }
    }
}

fn report(problems: &[String]) -> Result<()> {
    for problem in problems {
        eprintln!("{problem}");
    }
    if problems.is_empty() {
        Ok(())
    } else {
        bail!("catalog check: {} problem(s)", problems.len())
    }
}

/// Loads the data and returns every problem: schema, YAML and type errors,
/// cross-references, duplicates, dates, URLs, translations and emoji.
pub fn check(data: &Path, schema: &Path) -> Result<(Loaded, Vec<String>)> {
    let schemas = SchemaSet::load(schema).context("loading the catalog schema")?;
    let loaded = compile::load(data);
    let mut problems = Vec::new();
    for doc in &loaded.documents {
        for error in schemas.validate(doc.entity, &doc.value) {
            let at = if doc.pointer.is_empty() {
                doc.file.clone()
            } else {
                format!("{} {}", doc.file, doc.pointer)
            };
            problems.push(format!("{at}: schema: {error}"));
        }
    }
    problems.extend(loaded.problems.iter().map(ToString::to_string));
    for file in &loaded.files {
        let text =
            std::fs::read_to_string(data.join(file)).with_context(|| format!("reading {file}"))?;
        for (line, c) in lint_ui::find_emoji(&text) {
            problems.push(format!(
                "{file}:{line}: emoji U+{:04X} is not allowed",
                u32::from(c)
            ));
        }
        for (line, c) in lint_ui::find_long_dashes(&text) {
            problems.push(format!(
                "{file}:{line}: long dash U+{:04X} is not allowed, use -",
                u32::from(c)
            ));
        }
    }
    Ok((loaded, problems))
}

/// The previous build's version when nothing changed, so rebuilding gives the
/// same bytes; otherwise today with a fresh or raised counter.
fn choose_version(previous: Option<&Catalog>, content: &Content, today: Date) -> CatalogVersion {
    match previous {
        Some(prev) if prev.content == *content => prev.version.clone(),
        Some(prev) if prev.version.date() >= &today => prev.version.next(),
        _ => CatalogVersion::first(today),
    }
}

pub fn build(
    data: &Path,
    schema: &Path,
    out_dir: &Path,
    version: Option<CatalogVersion>,
    today: Date,
) -> Result<PathBuf> {
    let (loaded, problems) = check(data, schema)?;
    report(&problems)?;
    let out = out_dir.join("catalog.json");
    let previous = std::fs::read(&out)
        .ok()
        .and_then(|bytes| Catalog::from_json(&bytes).ok());
    let version =
        version.unwrap_or_else(|| choose_version(previous.as_ref(), &loaded.content, today));
    let catalog = Catalog::new(version, loaded.content);
    std::fs::create_dir_all(out_dir).with_context(|| format!("creating {}", out_dir.display()))?;
    let bytes = catalog.to_json()?;
    std::fs::write(&out, bytes).with_context(|| format!("writing {}", out.display()))?;
    // A stale signature next to new content would only be rejected later.
    let _ = std::fs::remove_file(out_dir.join("catalog.json.minisig"));
    Ok(out)
}

fn secret_key(key: &str, password: Option<String>) -> Result<minisign::SecretKey> {
    let key = key.trim();
    // Accept either the whole key file or just its base64 line.
    let key = if key.lines().count() == 1 {
        format!("untrusted comment: VAG Flash catalog key\n{key}\n")
    } else {
        format!("{key}\n")
    };
    let key_box = minisign::SecretKeyBox::from_string(&key)
        .context("VAGFLASH_CATALOG_KEY is not a minisign secret key")?;
    let key = match password {
        Some(password) => key_box.into_secret_key(Some(password)),
        None => key_box.into_unencrypted_secret_key(),
    };
    key.context("cannot open the secret key (set VAGFLASH_CATALOG_KEY_PASSWORD if it is encrypted)")
}

pub fn sign(out_dir: &Path, key: &str, password: Option<String>, public: &str) -> Result<PathBuf> {
    let path = out_dir.join("catalog.json");
    let bytes = std::fs::read(&path).with_context(|| {
        format!(
            "reading {}; run `cargo xtask catalog build` first",
            path.display()
        )
    })?;
    let catalog = Catalog::from_json(&bytes)?;
    let sk = secret_key(key, password)?;
    let comment = format!("vagflash catalog {}", catalog.version);
    let signature = minisign::sign(None, &sk, bytes.as_slice(), Some(&comment), Some(&comment))
        .context("signing failed")?
        .to_string();
    signature::verify(public, &bytes, &signature)
        .context("the signature does not match catalog/keys/catalog.pub; is VAGFLASH_CATALOG_KEY the matching secret key?")?;
    let sig_path = out_dir.join("catalog.json.minisig");
    std::fs::write(&sig_path, signature)
        .with_context(|| format!("writing {}", sig_path.display()))?;
    Ok(sig_path)
}

/// Today's date in UTC.
fn today() -> Result<Date> {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .context("the system clock is before 1970")?
        .as_secs();
    date_from_days(i64::try_from(secs / 86_400)?).context("cannot compute today's date")
}

// Howard Hinnant's civil_from_days.
fn date_from_days(days: i64) -> Option<Date> {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    Date::parse(&format!("{year:04}-{month:02}-{day:02}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixtures() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/catalog")
    }

    fn schema() -> PathBuf {
        root().join("catalog/schema")
    }

    fn problems(name: &str) -> Vec<String> {
        check(&fixtures().join(name), &schema()).unwrap().1
    }

    fn date(s: &str) -> Date {
        Date::parse(s).unwrap()
    }

    fn assert_reports(name: &str, expected: &[&str]) {
        let found = problems(name);
        assert!(!found.is_empty(), "{name}: no problems reported");
        for needle in expected {
            assert!(
                found.iter().any(|p| p.contains(needle)),
                "{name}: expected a problem containing {needle:?}, got {found:#?}"
            );
        }
    }

    #[test]
    fn valid_fixture_passes() {
        assert_eq!(problems("valid"), Vec::<String>::new());
    }

    #[test]
    fn schema_errors() {
        assert_reports(
            "schema_error",
            &["sources.yaml /0: schema:", "unknown field `homepage`"],
        );
    }

    #[test]
    fn missing_reference() {
        assert_reports(
            "missing_reference",
            &[
                "train MHI2_ER_XXX00: refers to unknown family `mib2_high`",
                "refers to unknown source `nowhere`",
            ],
        );
    }

    #[test]
    fn duplicate_ids() {
        assert_reports("duplicate_id", &["source example: defined 2 times"]);
    }

    #[test]
    fn bad_date() {
        assert_reports(
            "bad_date",
            &[
                "schema: /checked",
                "`2026-02-30` is not a valid YYYY-MM-DD date",
            ],
        );
    }

    #[test]
    fn bad_url() {
        assert_reports(
            "bad_url",
            &[
                "schema: /url",
                "`www.example.org` is not a valid http(s) URL",
            ],
        );
    }

    #[test]
    fn missing_translation() {
        assert_reports(
            "missing_uk",
            &["missing field `uk`", "\"uk\" is a required property"],
        );
    }

    #[test]
    fn empty_translation() {
        assert_reports("empty_uk", &["name.uk is empty"]);
    }

    #[test]
    fn unexpected_files_and_mismatched_ids() {
        assert_reports(
            "layout",
            &[
                "notes.yml: unexpected file",
                "notes/other.yaml: note id `example_note` does not match the file name",
            ],
        );
    }

    #[test]
    fn emoji() {
        let dir = tempfile::tempdir().unwrap();
        // Built from an escape so the repository itself stays free of emoji.
        std::fs::write(
            dir.path().join("sources.yaml"),
            "- id: example\n  name: \"Example \u{1F697}\"\n  url: https://example.org\n  kind: community\n  access: link_only\n  status: up\n  checked: 2026-11-30\n  robots_allowed: true\n",
        )
        .unwrap();
        let found = check(dir.path(), &schema()).unwrap().1;
        assert_eq!(found, ["sources.yaml:2: emoji U+1F697 is not allowed"]);
    }

    #[test]
    fn build_is_deterministic() {
        let out = tempfile::tempdir().unwrap();
        let data = fixtures().join("valid");
        let first = build(&data, &schema(), out.path(), None, date("2026-11-30")).unwrap();
        let first = std::fs::read(first).unwrap();
        let second = build(&data, &schema(), out.path(), None, date("2026-12-01")).unwrap();
        assert_eq!(std::fs::read(second).unwrap(), first);
        let other = tempfile::tempdir().unwrap();
        let third = build(&data, &schema(), other.path(), None, date("2026-11-30")).unwrap();
        assert_eq!(std::fs::read(third).unwrap(), first);
        let catalog = Catalog::from_json(&first).unwrap();
        assert_eq!(catalog.version.to_string(), "2026-11-30.1");
    }

    #[test]
    fn build_refuses_invalid_data() {
        let out = tempfile::tempdir().unwrap();
        let data = fixtures().join("duplicate_id");
        assert!(build(&data, &schema(), out.path(), None, date("2026-11-30")).is_err());
        assert!(!out.path().join("catalog.json").exists());
    }

    #[test]
    fn version_counter() {
        let mut content = Content::default();
        let prev = Catalog::new(
            CatalogVersion::parse("2026-11-30.1").unwrap(),
            content.clone(),
        );
        let same = choose_version(Some(&prev), &content, date("2026-12-05"));
        assert_eq!(same.to_string(), "2026-11-30.1");
        content.notes.push(vagflash_catalog::types::Note {
            id: "x".into(),
            applies_to: Default::default(),
            points: vec![],
            reviewed_by: None,
            reviewed_on: None,
            checked: date("2026-11-30"),
        });
        let bumped = choose_version(Some(&prev), &content, date("2026-11-30"));
        assert_eq!(bumped.to_string(), "2026-11-30.2");
        let next_day = choose_version(Some(&prev), &content, date("2026-12-01"));
        assert_eq!(next_day.to_string(), "2026-12-01.1");
        assert_eq!(
            choose_version(None, &content, date("2026-12-01")).to_string(),
            "2026-12-01.1"
        );
    }

    #[test]
    fn sign_and_verify() {
        let out = tempfile::tempdir().unwrap();
        build(
            &fixtures().join("valid"),
            &schema(),
            out.path(),
            None,
            date("2026-11-30"),
        )
        .unwrap();
        let pair = minisign::KeyPair::generate_unencrypted_keypair().unwrap();
        let public = pair.pk.to_box().unwrap().to_string();
        let secret = pair.sk.to_box(None).unwrap().to_string();
        let sig = sign(out.path(), &secret, None, &public).unwrap();
        let bytes = std::fs::read(out.path().join("catalog.json")).unwrap();
        let sig_text = std::fs::read_to_string(sig).unwrap();
        signature::verify(&public, &bytes, &sig_text).unwrap();
        assert!(sig_text.contains("vagflash catalog 2026-11-30.1"));

        let base64_only = secret.lines().last().unwrap();
        sign(out.path(), base64_only, None, &public).unwrap();

        let other = minisign::KeyPair::generate_unencrypted_keypair().unwrap();
        let other_public = other.pk.to_box().unwrap().to_string();
        assert!(sign(out.path(), &secret, None, &other_public).is_err());
    }

    #[test]
    fn dates_from_days() {
        assert_eq!(date_from_days(0).unwrap().as_str(), "1970-01-01");
        assert_eq!(date_from_days(20_422).unwrap().as_str(), "2025-11-30");
        assert_eq!(date_from_days(11_016).unwrap().as_str(), "2000-02-29");
    }

    #[test]
    fn repository_catalog_is_valid() {
        let found = check(&root().join("catalog/data"), &schema()).unwrap().1;
        assert_eq!(found, Vec::<String>::new());
    }
}
