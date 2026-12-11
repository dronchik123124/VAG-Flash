//! `cargo xtask notes draft`: one page from a catalog source to a note draft
//! in `catalog/data/notes/drafts/`, which the app never loads. A maintainer
//! checks every point against the page and moves the file to `notes/`.

mod page;
mod robots;

use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, Result, anyhow, bail};
use regex::Regex;
use reqwest::Url;
use reqwest::blocking::Client as HttpClient;
use reqwest::redirect::Policy;
use vagflash_ai::{AiError, ApiKey, Client, ClientConfig, notes};
use vagflash_catalog::Content;
use vagflash_catalog::compile::{self, DRAFTS};
use vagflash_catalog::types::{
    AppliesTo, Date, Note, NotePoint, Source, SourceAccess, SourceKind, Text,
};

use page::Site;
use robots::Robots;

const USER_AGENT: &str = concat!(
    "VAG-FIX-notes/",
    env!("CARGO_PKG_VERSION"),
    " (+",
    env!("CARGO_PKG_REPOSITORY"),
    ")"
);
/// The product token robots.txt groups are matched against.
const ROBOTS_TOKEN: &str = "VAG-FIX-notes";
const MAX_PAGE_BYTES: usize = 5 * 1024 * 1024;
const KEY_VAR: &str = "ANTHROPIC_API_KEY";

#[derive(clap::Subcommand)]
pub enum Command {
    /// Fetch one page of a catalog source and draft notes from it for review.
    Draft(DraftArgs),
}

#[derive(clap::Args, Clone)]
pub struct DraftArgs {
    /// Page to summarise. Its site must be a catalog source with `robots_allowed: true`
    /// and `access: auto`.
    #[arg(long)]
    url: String,
    /// A family id (`mib2_high`) or a train pattern (`MHI2_ER_*`).
    #[arg(long)]
    applies_to: String,
    /// Draft id; made from the URL when not given.
    #[arg(long)]
    id: Option<String>,
    #[arg(long, default_value = vagflash_ai::DEFAULT_MODEL)]
    model: String,
    /// Seconds to wait between robots.txt and the page.
    #[arg(long, default_value_t = 3)]
    delay: u64,
    /// Replace a draft with the same id.
    #[arg(long)]
    force: bool,
    #[arg(long, hide = true, default_value = vagflash_ai::DEFAULT_BASE_URL)]
    api_base: String,
}

pub fn run(command: Command, root: &Path) -> Result<()> {
    match command {
        Command::Draft(args) => {
            let key = std::env::var(KEY_VAR)
                .ok()
                .with_context(|| format!("set {KEY_VAR} to the maintainers' Anthropic API key"))?;
            let key = ApiKey::new(&key).map_err(|e| anyhow!("{KEY_VAR}: {e}"))?;
            let data = root.join("catalog/data");
            let drafted = draft(&args, &key, &data, &crate::poi::today_text()?)?;
            match drafted.path {
                Some(path) => println!(
                    "wrote {} with {} points ({} input, {} output tokens)\n\
                     check every point against the page before moving it to catalog/data/notes/",
                    path.display(),
                    drafted.points,
                    drafted.input_tokens,
                    drafted.output_tokens
                ),
                None => println!("the page gave nothing to note; no draft written"),
            }
            for warning in drafted.warnings {
                println!("warning: {warning}");
            }
            Ok(())
        }
    }
}

#[derive(Debug)]
pub struct Drafted {
    pub path: Option<PathBuf>,
    pub points: usize,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub warnings: Vec<String>,
}

fn draft(args: &DraftArgs, key: &ApiKey, data: &Path, today: &str) -> Result<Drafted> {
    let loaded = compile::load(data);
    if !loaded.problems.is_empty() {
        bail!("the catalog has problems; run `cargo xtask catalog check` first");
    }
    let content = loaded.content;

    let mut url = Url::parse(&args.url).context("--url is not a URL")?;
    url.set_fragment(None);
    if !matches!(url.scheme(), "http" | "https") || !url.username().is_empty() {
        bail!("only plain http(s) page URLs are fetched");
    }
    let source = find_source(&content.sources, &url)?;
    if !source.robots_allowed {
        bail!(
            "source `{}` has robots_allowed: false in catalog/data/sources.yaml",
            source.id
        );
    }
    if source.access != SourceAccess::Auto {
        bail!(
            "source `{}` is not access: auto (it needs a browser or is link only); \
             it is never fetched by a tool",
            source.id
        );
    }
    let applies_to = applies_to(&content, &args.applies_to)?;
    let id = match &args.id {
        Some(id) => id.clone(),
        None => id_from_url(&url),
    };
    if !Regex::new(r"^[a-z0-9]+(?:[-_][a-z0-9]+)*$")?.is_match(&id) {
        bail!("`{id}` is not a valid id; pass --id");
    }
    if data.join(format!("notes/{id}.yaml")).exists() {
        bail!("a reviewed note `{id}` already exists; pass another --id");
    }
    let out = data.join(DRAFTS).join(format!("{id}.yaml"));
    if out.exists() && !args.force {
        bail!("{} exists; pass --force to replace it", out.display());
    }

    let http = http_client(&url)?;
    check_robots(&http, &url)?;
    std::thread::sleep(Duration::from_secs(args.delay));
    let html = fetch_page(&http, &url)?;
    let site = if source.id == "driver_top" {
        Site::DriverTop
    } else {
        Site::Generic
    };
    let text = page::readable(&html, site);
    if text.trim().is_empty() {
        bail!("no readable text on the page");
    }

    let request = notes::request(&args.model, url.as_str(), &args.applies_to, &text).map_err(
        |e| match e {
            AiError::TooLarge => anyhow!(
                "the page text is longer than {} characters; drafts are never made from a cut page",
                notes::MAX_PAGE_CHARS
            ),
            e => anyhow!(e),
        },
    )?;
    let client = Client::new(ClientConfig {
        base_url: args.api_base.clone(),
        user_agent: USER_AGENT.to_owned(),
        ..ClientConfig::default()
    })?;
    let reply = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(client.create(key, &request))
        .context("the Messages API call failed")?;
    let points = notes::parse(&reply, url.as_str()).context("the model's answer was not usable")?;

    let mut drafted = Drafted {
        path: None,
        points: points.len(),
        input_tokens: reply.usage.input_tokens,
        output_tokens: reply.usage.output_tokens,
        warnings: Vec::new(),
    };
    if points.is_empty() {
        return Ok(drafted);
    }
    let checked = Date::parse(today).with_context(|| format!("bad date {today}"))?;
    let note = Note {
        id: id.clone(),
        applies_to,
        points: points
            .into_iter()
            .map(|p| NotePoint {
                text: Text { en: p.en, uk: p.uk },
                source: p.source,
            })
            .collect(),
        reviewed_by: None,
        reviewed_on: None,
        checked,
    };
    drafted.warnings = check_note(&content, &note);

    let header = format!(
        "# Draft from {url}\n\
         # Written by {model} on {today}; not loaded by the app.\n\
         # Check every point against the page, add reviewed_by and reviewed_on,\n\
         # then move this file to catalog/data/notes/.\n",
        model = reply.model
    );
    let yaml = serde_yaml_ng::to_string(&note)?;
    std::fs::create_dir_all(out.parent().unwrap_or(data))?;
    std::fs::write(&out, format!("{header}{yaml}"))
        .with_context(|| format!("cannot write {}", out.display()))?;
    drafted.path = Some(out);
    Ok(drafted)
}

/// The source whose URL is the longest prefix of the page; on a community site
/// any page of the same host counts, since threads have their own addresses.
fn find_source<'a>(sources: &'a [Source], url: &Url) -> Result<&'a Source> {
    let host = site_host(url);
    let mut prefix: Option<(&Source, usize)> = None;
    let mut same_site = None;
    for source in sources {
        let Ok(base) = Url::parse(&source.url) else {
            continue;
        };
        if site_host(&base) != host || base.port_or_known_default() != url.port_or_known_default() {
            continue;
        }
        let path = base.path();
        if url.path().starts_with(path) {
            if prefix.is_none_or(|(_, len)| path.len() > len) {
                prefix = Some((source, path.len()));
            }
        } else if source.kind == SourceKind::Community && same_site.is_none() {
            same_site = Some(source);
        }
    }
    prefix
        .map(|(s, _)| s)
        .or(same_site)
        .with_context(|| format!("{url} is not under any source in catalog/data/sources.yaml"))
}

fn site_host(url: &Url) -> String {
    let host = url.host_str().unwrap_or("").to_ascii_lowercase();
    host.strip_prefix("www.").map(str::to_owned).unwrap_or(host)
}

fn applies_to(content: &Content, value: &str) -> Result<AppliesTo> {
    let mut applies = AppliesTo::default();
    if content.families.iter().any(|f| f.id == value) {
        applies.families.push(value.to_owned());
    } else if value
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '+' | '*' | '?'))
        && value
            .chars()
            .any(|c| c.is_ascii_uppercase() || matches!(c, '*' | '?'))
    {
        applies.trains.push(value.to_owned());
    } else {
        let families: Vec<&str> = content.families.iter().map(|f| f.id.as_str()).collect();
        bail!(
            "--applies-to `{value}` is neither a family ({}) nor a train pattern",
            families.join(", ")
        );
    }
    Ok(applies)
}

fn id_from_url(url: &Url) -> String {
    let raw = format!("{}{}", site_host(url), url.path());
    let mut id = String::new();
    for c in raw.chars() {
        if c.is_ascii_alphanumeric() {
            id.push(c.to_ascii_lowercase());
        } else if !id.is_empty() && !id.ends_with('_') {
            id.push('_');
        }
    }
    id.trim_end_matches('_').to_owned()
}

/// Redirects are followed only on the same host, so a page cannot pull the
/// tool onto a site that is not in the catalog.
fn http_client(url: &Url) -> Result<HttpClient> {
    let host = url.host_str().unwrap_or("").to_owned();
    let policy = Policy::custom(move |attempt| {
        if attempt.previous().len() >= 5 {
            attempt.error("too many redirects")
        } else if attempt.url().host_str() == Some(host.as_str()) {
            attempt.follow()
        } else {
            attempt.stop()
        }
    });
    Ok(HttpClient::builder()
        .user_agent(USER_AGENT)
        .timeout(Duration::from_secs(30))
        .redirect(policy)
        .build()?)
}

fn check_robots(http: &HttpClient, url: &Url) -> Result<()> {
    let robots_url = url.join("/robots.txt")?;
    let response = http
        .get(robots_url.clone())
        .send()
        .with_context(|| format!("cannot read {robots_url}; not fetching the page"))?;
    let status = response.status();
    // RFC 9309 2.3.1: an unavailable (4xx) robots.txt allows everything, an
    // unreachable (5xx) one disallows everything.
    if status.is_client_error() {
        return Ok(());
    }
    if !status.is_success() {
        bail!("{robots_url} answered {status}; not fetching the page");
    }
    let robots = Robots::parse(&response.text()?);
    if robots.ai_input_denied() {
        bail!(
            "{robots_url} sets Content-Signal ai-input=no; the site does not want its pages sent to AI models"
        );
    }
    let path = match url.query() {
        Some(query) => format!("{}?{query}", url.path()),
        None => url.path().to_owned(),
    };
    if !robots.allows(ROBOTS_TOKEN, &path) {
        bail!("{robots_url} disallows {path}");
    }
    Ok(())
}

fn fetch_page(http: &HttpClient, url: &Url) -> Result<String> {
    let response = http
        .get(url.clone())
        .send()
        .with_context(|| format!("cannot fetch {url}"))?;
    let status = response.status();
    if !status.is_success() {
        bail!("{url} answered {status}");
    }
    let html = response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.starts_with("text/html"));
    if !html {
        bail!("{url} is not an HTML page");
    }
    if response
        .content_length()
        .is_some_and(|len| len > MAX_PAGE_BYTES as u64)
    {
        bail!("{url} is larger than {MAX_PAGE_BYTES} bytes");
    }
    let text = response.text()?;
    if text.len() > MAX_PAGE_BYTES {
        bail!("{url} is larger than {MAX_PAGE_BYTES} bytes");
    }
    Ok(text)
}

/// Problems the catalog check would report once the draft is moved.
fn check_note(content: &Content, note: &Note) -> Vec<String> {
    let mut content = content.clone();
    content.notes.retain(|n| n.id != note.id);
    content.notes.push(note.clone());
    let at = format!("note {}", note.id);
    vagflash_catalog::check::check(&content)
        .into_iter()
        .filter(|p| p.location == at)
        .map(|p| p.message)
        .collect()
}

#[cfg(test)]
mod tests;
