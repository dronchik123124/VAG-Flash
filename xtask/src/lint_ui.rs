//! `cargo xtask lint-ui`: product rules that ESLint and Stylelint cannot express.

use std::{
    collections::BTreeSet,
    fmt,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result};
use regex::Regex;

mod extended_pictographic;

#[derive(clap::Args)]
pub struct Args {
    /// Repository root. Defaults to the parent of the xtask crate.
    #[arg(long)]
    root: Option<PathBuf>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Problem {
    pub file: PathBuf,
    pub line: Option<usize>,
    pub message: String,
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.line {
            Some(line) => write!(f, "{}:{line}: {}", self.file.display(), self.message),
            None => write!(f, "{}: {}", self.file.display(), self.message),
        }
    }
}

pub fn run(args: Args) -> Result<()> {
    let root = args
        .root
        .unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join(".."));
    let ui = root.join("app/ui");

    let mut problems = check_messages(&ui.join("messages"))?;
    for dir in [
        ui.join("src"),
        ui.join("messages"),
        root.join("catalog/data"),
    ] {
        if dir.is_dir() {
            problems.extend(check_emoji_dir(&dir)?);
        }
    }
    problems.extend(check_svelte_dir(&ui.join("src"))?);

    for problem in &problems {
        eprintln!("{problem}");
    }
    if problems.is_empty() {
        println!("lint-ui: ok");
        Ok(())
    } else {
        anyhow::bail!("lint-ui: {} problem(s)", problems.len())
    }
}

// Generated code is checked at its source (messages), not in the output.
const SKIPPED_DIRS: &[&str] = &["node_modules", "paraglide", ".svelte-kit", "build"];

fn walk(dir: &Path, out: &mut Vec<PathBuf>) -> Result<()> {
    for entry in std::fs::read_dir(dir).with_context(|| format!("reading {}", dir.display()))? {
        let path = entry?.path();
        if path.is_dir() {
            let name = path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or_default();
            if !SKIPPED_DIRS.contains(&name) {
                walk(&path, out)?;
            }
        } else {
            out.push(path);
        }
    }
    Ok(())
}

fn files(dir: &Path) -> Result<Vec<PathBuf>> {
    let mut out = Vec::new();
    walk(dir, &mut out)?;
    out.sort();
    Ok(out)
}

const BASE_LOCALE: &str = "en";
const LOCALES: &[&str] = &["en", "uk"];

/// Every message key must exist in every locale.
pub fn check_messages(dir: &Path) -> Result<Vec<Problem>> {
    let mut keys = Vec::new();
    for locale in LOCALES {
        let path = dir.join(format!("{locale}.json"));
        let text = std::fs::read_to_string(&path)
            .with_context(|| format!("reading {}", path.display()))?;
        let json: serde_json::Value =
            serde_json::from_str(&text).with_context(|| format!("parsing {}", path.display()))?;
        let mut set = BTreeSet::new();
        collect_keys(&json, "", &mut set);
        keys.push((*locale, path, set));
    }

    let mut problems = Vec::new();
    let Some((_, base_path, base)) = keys.iter().find(|(l, _, _)| *l == BASE_LOCALE) else {
        anyhow::bail!("no {BASE_LOCALE}.json in {}", dir.display());
    };
    for (locale, path, set) in keys.iter().filter(|(l, _, _)| *l != BASE_LOCALE) {
        for key in set.difference(base) {
            problems.push(Problem {
                file: base_path.clone(),
                line: None,
                message: format!("missing key `{key}` (present in {locale}.json)"),
            });
        }
        for key in base.difference(set) {
            problems.push(Problem {
                file: path.clone(),
                line: None,
                message: format!("missing key `{key}` (present in {BASE_LOCALE}.json)"),
            });
        }
    }
    Ok(problems)
}

// Objects nest messages; arrays are single messages with variants (plurals), so they are leaves.
fn collect_keys(value: &serde_json::Value, prefix: &str, out: &mut BTreeSet<String>) {
    let serde_json::Value::Object(map) = value else {
        out.insert(prefix.to_owned());
        return;
    };
    for (key, value) in map {
        if key == "$schema" {
            continue;
        }
        let path = if prefix.is_empty() {
            key.clone()
        } else {
            format!("{prefix}.{key}")
        };
        collect_keys(value, &path, out);
    }
}

fn is_emoji(c: char) -> bool {
    let regional_indicator = ('\u{1F1E6}'..='\u{1F1FF}').contains(&c);
    regional_indicator
        || extended_pictographic::RANGES
            .binary_search_by(|&(lo, hi)| {
                if hi < c {
                    std::cmp::Ordering::Less
                } else if lo > c {
                    std::cmp::Ordering::Greater
                } else {
                    std::cmp::Ordering::Equal
                }
            })
            .is_ok()
}

/// Line number and code point of every emoji in `text`.
pub fn find_emoji(text: &str) -> Vec<(usize, char)> {
    text.lines()
        .enumerate()
        .flat_map(|(i, line)| {
            line.chars()
                .filter(|&c| is_emoji(c))
                .map(move |c| (i + 1, c))
        })
        .collect()
}

pub fn check_emoji_dir(dir: &Path) -> Result<Vec<Problem>> {
    let mut problems = Vec::new();
    for file in files(dir)? {
        // Binary assets (fonts, images) are not text and cannot hold UI copy.
        let Ok(text) = std::fs::read_to_string(&file) else {
            continue;
        };
        for (line, c) in find_emoji(&text) {
            problems.push(Problem {
                file: file.clone(),
                line: Some(line),
                message: format!("emoji U+{:04X} is not allowed", u32::from(c)),
            });
        }
        for (line, c) in find_long_dashes(&text) {
            problems.push(Problem {
                file: file.clone(),
                line: Some(line),
                message: format!("long dash U+{:04X} is not allowed, use -", u32::from(c)),
            });
        }
    }
    Ok(problems)
}

/// The owner wants a plain hyphen everywhere instead of em and en dashes.
const LONG_DASHES: [char; 2] = ['\u{2014}', '\u{2013}'];

/// Line number and code point of every em or en dash in `text`.
pub fn find_long_dashes(text: &str) -> Vec<(usize, char)> {
    text.lines()
        .enumerate()
        .flat_map(|(i, line)| {
            line.chars()
                .filter(|c| LONG_DASHES.contains(c))
                .map(move |c| (i + 1, c))
        })
        .collect()
}

/// Marks the following line as technical text (file names, identifiers).
const IGNORE_NEXT: &str = "<!-- lint-ui-ignore -->";
/// Skips a whole file; the reason after the colon is required.
const IGNORE_FILE: &str = "<!-- lint-ui-ignore-file:";

struct Patterns {
    // Literal values of these attributes and component props are shown to the user.
    text_attribute: Regex,
    entity: Regex,
    raw_block: Regex,
}

impl Patterns {
    fn new() -> Result<Self> {
        Ok(Self {
            text_attribute: Regex::new(
                r#"(?:^|\s)(aria-label|title|placeholder|alt|label|legend|text|body|description|subtitle|hint|error|valueText)\s*=\s*(?:"([^"]*)"|'([^']*)')"#,
            )?,
            entity: Regex::new(r"&#?\w+;")?,
            raw_block: Regex::new(r"(?s)<script\b.*?</script>|<style\b.*?</style>|<!--.*?-->")?,
        })
    }

    fn has_text(&self, s: &str) -> bool {
        self.entity
            .replace_all(s, "")
            .chars()
            .any(char::is_alphabetic)
    }
}

/// Hardcoded user-visible text in Svelte markup: `(line, text)` pairs.
pub fn find_hardcoded_text(source: &str) -> Result<Vec<(usize, String)>> {
    let patterns = Patterns::new()?;
    if let Some(start) = source.find(IGNORE_FILE) {
        let reason = source[start + IGNORE_FILE.len()..]
            .split("-->")
            .next()
            .unwrap_or_default();
        if !reason.trim().is_empty() {
            return Ok(Vec::new());
        }
    }

    let line_of = |offset: usize| source[..offset].matches('\n').count() + 1;
    let ignored: BTreeSet<usize> = source
        .match_indices(IGNORE_NEXT)
        .flat_map(|(offset, _)| {
            let line = line_of(offset);
            [line, line + 1]
        })
        .collect();

    // Blank out script, style and comments but keep newlines so line numbers stay right.
    let markup = patterns
        .raw_block
        .replace_all(source, |caps: &regex::Captures<'_>| {
            caps[0]
                .chars()
                .map(|c| if c == '\n' { '\n' } else { ' ' })
                .collect::<String>()
        });

    let mut found = Vec::new();
    let mut report = |offset: usize, text: &str| {
        let line = line_of(offset);
        if !ignored.contains(&line) {
            found.push((line, text.trim().to_owned()));
        }
    };

    let bytes = markup.as_bytes();
    let mut i = 0;
    let mut text = String::new();
    let mut text_start = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'<' if bytes
                .get(i + 1)
                .is_some_and(|b| b.is_ascii_alphabetic() || *b == b'/' || *b == b'!') =>
            {
                if patterns.has_text(&text) {
                    report(text_start, &text);
                }
                text.clear();
                let end = skip_tag(bytes, i);
                let tag = &markup[i..end];
                for caps in patterns.text_attribute.captures_iter(tag) {
                    let value = caps
                        .get(2)
                        .or_else(|| caps.get(3))
                        .map_or("", |m| m.as_str());
                    if patterns.has_text(value) {
                        let at = caps.get(0).map_or(0, |m| m.start());
                        report(i + at, &format!("{}=\"{value}\"", &caps[1]));
                    }
                }
                i = end;
            }
            b'{' => i = skip_braces(bytes, i),
            _ => {
                if text.trim().is_empty() {
                    text_start = i;
                }
                let ch = markup[i..].chars().next().unwrap_or(' ');
                text.push(ch);
                i += ch.len_utf8();
            }
        }
    }
    if patterns.has_text(&text) {
        report(text_start, &text);
    }
    Ok(found)
}

/// Index just past the `}` matching the `{` at `start`, skipping string literals.
fn skip_braces(bytes: &[u8], start: usize) -> usize {
    let mut depth = 0usize;
    let mut quote: Option<u8> = None;
    let mut i = start;
    while i < bytes.len() {
        let b = bytes[i];
        match quote {
            Some(_) if b == b'\\' => i += 1,
            Some(q) if b == q => quote = None,
            Some(_) => {}
            None => match b {
                b'"' | b'\'' | b'`' => quote = Some(b),
                b'{' => depth += 1,
                b'}' => {
                    depth -= 1;
                    if depth == 0 {
                        return i + 1;
                    }
                }
                _ => {}
            },
        }
        i += 1;
    }
    bytes.len()
}

/// Index just past the `>` that closes the tag at `start`; `>` inside quotes or `{}` does not count.
fn skip_tag(bytes: &[u8], start: usize) -> usize {
    let mut quote: Option<u8> = None;
    let mut i = start + 1;
    while i < bytes.len() {
        let b = bytes[i];
        match quote {
            Some(q) if b == q => quote = None,
            Some(_) => {}
            None => match b {
                b'"' | b'\'' => quote = Some(b),
                b'{' => {
                    i = skip_braces(bytes, i);
                    continue;
                }
                b'>' => return i + 1,
                _ => {}
            },
        }
        i += 1;
    }
    bytes.len()
}

pub fn check_svelte_dir(dir: &Path) -> Result<Vec<Problem>> {
    let mut problems = Vec::new();
    for file in files(dir)? {
        if file.extension().and_then(|e| e.to_str()) != Some("svelte") {
            continue;
        }
        let source = std::fs::read_to_string(&file)
            .with_context(|| format!("reading {}", file.display()))?;
        for (line, text) in find_hardcoded_text(&source)? {
            problems.push(Problem {
                file: file.clone(),
                line: Some(line),
                message: format!("hardcoded text `{text}`; use a message from app/ui/messages"),
            });
        }
    }
    Ok(problems)
}

#[cfg(test)]
mod tests {
    #[test]
    fn long_dashes_are_found() {
        let text = "a - b\nc \u{2014} d \u{2013} e";
        assert_eq!(
            find_long_dashes(text),
            vec![(2, '\u{2014}'), (2, '\u{2013}')]
        );
        assert_eq!(find_long_dashes("a - b"), vec![]);
    }

    use super::*;

    fn fixture(path: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/lint_ui")
            .join(path)
    }

    fn messages(problems: Vec<Problem>) -> Vec<String> {
        problems.into_iter().map(|p| p.message).collect()
    }

    #[test]
    fn complete_messages_pass() {
        assert_eq!(check_messages(&fixture("i18n/complete")).unwrap(), vec![]);
    }

    #[test]
    fn missing_keys_fail_in_both_directions() {
        assert_eq!(
            messages(check_messages(&fixture("i18n/missing")).unwrap()),
            vec![
                "missing key `extra` (present in uk.json)",
                "missing key `error.drive_removed` (present in en.json)",
            ]
        );
    }

    #[test]
    fn emoji_are_found() {
        // Built from escapes so the repository itself stays free of emoji.
        let car = '\u{1F697}';
        let flag = "\u{1F1FA}\u{1F1E6}";
        let text = format!("ok\nAdd car {car}\nUkraine {flag}\n");
        assert_eq!(
            find_emoji(&text),
            vec![(2, car), (3, '\u{1F1FA}'), (3, '\u{1F1E6}')]
        );
    }

    #[test]
    fn plain_text_has_no_emoji() {
        let text = "Накопичувач, 1.2 GB, MHI2_ER_VWG11_P3301 -> 50% (§8) \u{2014} \u{2192}";
        assert_eq!(find_emoji(text), vec![]);
    }

    #[test]
    fn emoji_fixture_directories() {
        assert_eq!(check_emoji_dir(&fixture("emoji/pass")).unwrap(), vec![]);

        let dir = std::env::temp_dir().join(format!("vagflash-lint-ui-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("en.json"), "{ \"a\": \"Done \u{2705}\" }\n").unwrap();
        let problems = check_emoji_dir(&dir).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(messages(problems), vec!["emoji U+2705 is not allowed"]);
    }

    #[test]
    fn svelte_pass_fixture_is_clean() {
        assert_eq!(check_svelte_dir(&fixture("svelte/pass")).unwrap(), vec![]);
    }

    #[test]
    fn svelte_fail_fixture_reports_text_and_attributes() {
        let problems: Vec<(Option<usize>, String)> = check_svelte_dir(&fixture("svelte/fail"))
            .unwrap()
            .into_iter()
            .map(|p| (p.line, p.message))
            .collect();
        let expected = [
            (6, "Add car"),
            (7, "aria-label=\"Close\""),
            (8, "placeholder=\"Train\""),
            (10, "Drives found:"),
            (12, "Сховати"),
            (14, "label=\"Format drive\""),
        ]
        .map(|(line, text)| {
            (
                Some(line),
                format!("hardcoded text `{text}`; use a message from app/ui/messages"),
            )
        });
        assert_eq!(problems, expected);
    }

    #[test]
    fn ignore_file_needs_a_reason() {
        let source = "<!-- lint-ui-ignore-file: -->\n<p>Text</p>\n";
        assert_eq!(
            find_hardcoded_text(source).unwrap(),
            vec![(2, "Text".to_owned())]
        );
        let source = "<!-- lint-ui-ignore-file: developer reference page -->\n<p>Text</p>\n";
        assert_eq!(find_hardcoded_text(source).unwrap(), vec![]);
    }

    #[test]
    fn repository_is_clean() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        let ui = root.join("app/ui");
        assert_eq!(check_messages(&ui.join("messages")).unwrap(), vec![]);
        assert_eq!(check_emoji_dir(&ui.join("src")).unwrap(), vec![]);
        assert_eq!(check_svelte_dir(&ui.join("src")).unwrap(), vec![]);
    }
}
