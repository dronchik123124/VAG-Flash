//! `cargo xtask logos fetch-slukhay`: station logos from slukhay.com into the
//! logo pack repository.
//!
//! Слухай UA allowed the project to use the station logos from its website
//! (reply to the owner, 2026-12-11). The original upload is fetched without
//! the resize query, because robots.txt disallows URLs with a query string.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::thread::sleep;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use dom_query::Document;
use reqwest::blocking::Client;
use vagflash_content::logopack::{
    Background, Basis, ImageEntry, LOGOS_DIR, PROVENANCE_FILE, Provenance, cutout,
};

const SITEMAP: &str = "https://slukhay.com/sitemaps/sitemap-radiostations.xml";
const STATION_PREFIX: &str = "https://slukhay.com/uk/stations/";
const UPLOADS: &str = "https://slukhay.com/uploads/";
const USER_AGENT: &str = "VAG-Flash-logo-fetcher/0.1 (+https://github.com/dronchik123124/VAG-FIX-)";
const TERMS: &str = "Слухай UA (slukhay.com) allowed the VAG Flash project to use the station logos from its website; reply to the project owner on 2026-12-11.";
const ATTRIBUTION: &str = "Логотип: Слухай UA (slukhay.com)";

#[derive(clap::Args)]
pub struct FetchArgs {
    /// The logo pack repository (PROVENANCE.yaml and logos/).
    repo: PathBuf,
    /// Downloaded pages and images, reused on the next run.
    #[arg(long, default_value = "target/slukhay-cache")]
    cache: PathBuf,
    /// Stop after this many stations (for a trial run).
    #[arg(long)]
    limit: Option<usize>,
    /// Pause between requests that go to the network, in milliseconds.
    #[arg(long, default_value_t = 1000)]
    delay_ms: u64,
}

struct Fetcher {
    client: Client,
    cache: PathBuf,
    delay: Duration,
}

impl Fetcher {
    fn get(&self, url: &str, name: &str) -> Result<Vec<u8>> {
        let path = self.cache.join(name);
        if let Ok(bytes) = fs::read(&path) {
            return Ok(bytes);
        }
        sleep(self.delay);
        let response = self.client.get(url).send()?;
        if !response.status().is_success() {
            bail!("{url}: HTTP {}", response.status());
        }
        let bytes = response.bytes()?.to_vec();
        fs::write(&path, &bytes)?;
        Ok(bytes)
    }
}

pub fn run(args: FetchArgs, resolve: impl Fn(&Path) -> PathBuf) -> Result<()> {
    let repo = resolve(&args.repo);
    let cache = resolve(&args.cache);
    fs::create_dir_all(&cache)?;
    fs::create_dir_all(repo.join(LOGOS_DIR))?;
    let fetcher = Fetcher {
        client: Client::builder()
            .user_agent(USER_AGENT)
            .timeout(Duration::from_secs(60))
            .build()?,
        cache,
        delay: Duration::from_millis(args.delay_ms),
    };

    let sitemap = String::from_utf8(fetcher.get(SITEMAP, "sitemap-radiostations.xml")?)?;
    let mut pages: Vec<String> = station_pages(&sitemap);
    if let Some(limit) = args.limit {
        pages.truncate(limit);
    }
    println!("{} station pages", pages.len());

    let provenance_path = repo.join(PROVENANCE_FILE);
    let mut provenance = Provenance::parse(
        &fs::read_to_string(&provenance_path)
            .with_context(|| format!("reading {}", provenance_path.display()))?,
    )
    .map_err(|e| anyhow::anyhow!("{e}"))?;
    let mut entries: BTreeMap<String, ImageEntry> = provenance
        .images
        .drain(..)
        .map(|e| (e.file.clone(), e))
        .collect();

    let today = crate::poi::today_text()?;
    let (mut removed, mut kept, mut dark, mut failed) = (0, 0, 0, Vec::new());
    for page in &pages {
        let slug = page
            .trim_start_matches(STATION_PREFIX)
            .trim_end_matches('/');
        let file = file_name(slug);
        let result = (|| -> Result<Background> {
            let html = String::from_utf8(fetcher.get(page, &format!("{file}.html"))?)?;
            let (station, image) =
                logo_of(&html).with_context(|| format!("{page}: no station logo found"))?;
            let ext = image.rsplit('.').next().unwrap_or("img");
            let bytes = fetcher.get(&image, &format!("{file}.{ext}"))?;
            let cut = cutout(&bytes, &file).map_err(|e| anyhow::anyhow!("{e}"))?;
            fs::write(repo.join(LOGOS_DIR).join(&file), &cut.png)?;
            entries.insert(
                file.clone(),
                ImageEntry {
                    file: file.clone(),
                    station,
                    source_url: page.clone(),
                    basis: Basis::Permission,
                    terms: TERMS.to_owned(),
                    date: today.clone(),
                    attribution: Some(ATTRIBUTION.to_owned()),
                },
            );
            Ok(cut.background)
        })();
        match result {
            Ok(Background::Removed) => removed += 1,
            Ok(Background::Kept) => kept += 1,
            Ok(Background::KeptDarkLogo) => {
                dark += 1;
                println!("{file}: dark logo, white background kept");
            }
            Err(error) => {
                println!("{file}: {error:#}");
                failed.push(file);
            }
        }
    }

    provenance.images = entries.into_values().collect();
    fs::write(&provenance_path, serde_yaml_ng::to_string(&provenance)?)?;
    println!(
        "background removed: {removed}, kept (not white): {kept}, kept (dark logo): {dark}, failed: {}",
        failed.len()
    );
    Ok(())
}

fn station_pages(sitemap: &str) -> Vec<String> {
    let mut out: Vec<String> = sitemap
        .split("<loc>")
        .skip(1)
        .filter_map(|part| part.split("</loc>").next())
        .map(str::trim)
        .filter(|url| url.starts_with(STATION_PREFIX))
        .map(str::to_owned)
        .collect();
    out.sort();
    out.dedup();
    out
}

/// The pack's file names allow ASCII letters, digits, `.`, `_` and `-`.
fn file_name(slug: &str) -> String {
    let stem: String = slug
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .take(60)
        .collect();
    format!("{stem}.png")
}

/// The station's own logo is the page's first eagerly loaded upload; its
/// `alt` is the station name. Returns the name and the upload URL without
/// the resize query.
fn logo_of(html: &str) -> Option<(String, String)> {
    let doc = Document::from(html);
    let img = doc
        .select("img[fetchpriority=high]")
        .iter()
        .find(|img| img.attr("src").is_some_and(|src| src.starts_with(UPLOADS)))?;
    let src = img.attr("src")?.to_string();
    let url = src.split('?').next()?.to_owned();
    let name = img.attr("alt")?.trim().to_owned();
    (!name.is_empty()).then_some((name, url))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn station_pages_are_read_from_the_sitemap() {
        let xml = "<urlset><url><loc>https://slukhay.com/uk/stations/khit-fm</loc></url>\
                   <url><loc>https://slukhay.com/uk/genres/rock</loc></url>\
                   <url><loc> https://slukhay.com/uk/stations/radio-relax </loc></url></urlset>";
        assert_eq!(
            station_pages(xml),
            [
                "https://slukhay.com/uk/stations/khit-fm",
                "https://slukhay.com/uk/stations/radio-relax"
            ]
        );
    }

    #[test]
    fn the_logo_is_the_first_eager_upload() {
        let html = r#"<html><body>
            <img src="/icons/x.svg" alt="x" fetchpriority="high">
            <img src="https://slukhay.com/uploads/2025/6/26/abc.jpg?w=256&amp;output=webp" alt=" POWER FM " fetchpriority="high">
            <img src="https://slukhay.com/uploads/2025/1/1/other.png?w=256" alt="Other" loading="lazy">
            </body></html>"#;
        assert_eq!(
            logo_of(html),
            Some((
                "POWER FM".to_owned(),
                "https://slukhay.com/uploads/2025/6/26/abc.jpg".to_owned()
            ))
        );
        assert_eq!(logo_of("<img src='/a.png' alt='a'>"), None);
    }

    #[test]
    fn file_names_fit_the_pack_rules() {
        assert_eq!(file_name("power-fm-ukrayina"), "power-fm-ukrayina.png");
        assert_eq!(file_name("Radio Relax!"), "radio-relax-.png");
    }
}
