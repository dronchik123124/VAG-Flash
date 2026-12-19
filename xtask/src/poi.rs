//! `cargo xtask poi build`: downloads the open datasets, builds the monthly Ukrainian
//! POI packages and writes everything a `poi-YYYY-MM` release needs into one folder.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, bail};
use sha2::{Digest, Sha256};
use vagflash_content::poi::{
    self, BuildReport, Date, Family, Language, MAPATLAS_UA_URL, OCM_URL, PoiSet, QUERY_CAMERAS,
    QUERY_CHARGERS, QUERY_FUEL, Sources,
};

#[derive(clap::Subcommand)]
pub enum Command {
    /// Download the datasets, build the packages and write a release folder.
    Build(BuildArgs),
}

#[derive(clap::Args)]
pub struct BuildArgs {
    /// Folder for the release files; a `poi-YYYY-MM` folder is created inside.
    #[arg(long, default_value = "target/poi")]
    out: PathBuf,
    /// Where downloaded answers are kept between runs.
    #[arg(long, default_value = "target/poi-cache")]
    cache: PathBuf,
    /// Build from the cache only, without any network access.
    #[arg(long)]
    offline: bool,
    /// Build date, YYYY-MM-DD; today (UTC) by default.
    #[arg(long)]
    date: Option<String>,
    /// Overpass endpoints, comma-separated, tried in order. The main instance
    /// (overpass-api.de) is for OSM community use only, so a monthly build that
    /// serves navigation data uses instances that allow any project. The first one
    /// answered with a database error on 2026-12-06, hence the fallback.
    #[arg(
        long,
        env = "OVERPASS_URL",
        default_value = "https://overpass.private.coffee/api/interpreter,https://overpass.kumi.systems/api/interpreter"
    )]
    overpass_url: String,
    /// Environment variable holding an Open Charge Map API key. Without a value,
    /// Open Charge Map is skipped.
    #[arg(long, default_value = "OCM_API_KEY")]
    ocm_key_env: String,
    /// Where releases are published, for the catalog entries.
    #[arg(long, default_value = env!("CARGO_PKG_REPOSITORY"))]
    repository: String,
    /// Fewer points than this in a dataset means the download is broken; do not publish.
    #[arg(long, default_value_t = 500)]
    min_fuel: usize,
    #[arg(long, default_value_t = 20)]
    min_cameras: usize,
    #[arg(long, default_value_t = 50)]
    min_chargers: usize,
}

pub fn run(command: Command, root: &Path) -> Result<()> {
    match command {
        Command::Build(args) => build(args, root),
    }
}

const PAUSE_BETWEEN_QUERIES: Duration = Duration::from_secs(10);
const USER_AGENT: &str = concat!("vagflash-poi-build/", env!("CARGO_PKG_VERSION"));

fn build(args: BuildArgs, root: &Path) -> Result<()> {
    let date = match &args.date {
        Some(text) => parse_date(text)?,
        None => today()?,
    };
    let tag = format!("poi-{:04}-{:02}", date.year, date.month);
    let resolve = |p: &Path| {
        if p.is_absolute() {
            p.to_owned()
        } else {
            root.join(p)
        }
    };
    let cache = resolve(&args.cache);
    let out = resolve(&args.out).join(&tag);
    fs::create_dir_all(&cache)?;

    let sources = load_sources(&args, &cache)?;
    check_sizes(&sources, &args)?;
    let set = poi::ukraine_set(&sources, date);
    println!(
        "{} points in {} categories",
        set.point_count(),
        set.categories.len()
    );

    if out.exists() {
        fs::remove_dir_all(&out).with_context(|| format!("clearing {}", out.display()))?;
    }
    fs::create_dir_all(out.join("catalog"))?;
    let attribution = poi::attribution(&set, &sources);
    fs::write(out.join("ATTRIBUTION.txt"), &attribution)?;

    let mut sums = String::new();
    let mut entries = Vec::new();
    let ukrainian = Language::new("uk_UA")?;
    for (name, family, id, label, trains) in [
        (
            "poi-high.zip",
            Family::High,
            "poi_ua_high",
            "MIB2 High",
            "MHI2_*",
        ),
        (
            "poi-tsd.zip",
            Family::Tsd {
                language: ukrainian,
            },
            "poi_ua_tsd",
            "MIB2 Standard Technisat",
            "MST2_*T",
        ),
    ] {
        let staging = tempfile_dir(&out, name)?;
        let report = poi::build(&set, &family, &staging)?;
        fs::write(staging.join("ATTRIBUTION.txt"), &attribution)?;
        let zip = out.join(name);
        write_zip(&staging, &zip)?;
        fs::remove_dir_all(&staging)?;
        let bytes = fs::read(&zip)?;
        let sha256 = hex(&Sha256::digest(&bytes));
        println!(
            "{name}: {} files, {} bytes, sha256 {sha256}",
            report.files,
            bytes.len()
        );
        sums.push_str(&format!("{sha256}  {name}\n"));
        let entry = CatalogEntry {
            id,
            label,
            trains,
            file: name,
            size: bytes.len() as u64,
            sha256: &sha256,
            tag: &tag,
            repository: &args.repository,
            date,
            with_ocm: !sources.ocm.is_empty(),
            report: &report,
        };
        fs::write(
            out.join("catalog").join(format!("{id}.yaml")),
            entry.render(),
        )?;
        entries.push((label, report));
    }
    fs::write(out.join("SHA256SUMS"), sums)?;
    fs::write(
        out.join("release-notes.md"),
        release_notes(&set, &sources, &entries),
    )?;
    println!("{}", out.display());
    Ok(())
}

fn load_sources(args: &BuildArgs, cache: &Path) -> Result<Sources> {
    let client = reqwest::blocking::Client::builder()
        .user_agent(USER_AGENT)
        .timeout(Duration::from_secs(400))
        .build()?;
    // A download is checked before it is cached, so a server error page cannot poison later runs.
    let cached = |name: &str,
                  fetch: &dyn Fn() -> Result<String>,
                  check: &dyn Fn(&str) -> bool|
     -> Result<String> {
        let path = cache.join(name);
        if args.offline {
            return fs::read_to_string(&path)
                .with_context(|| format!("{} is not in the cache (--offline)", path.display()));
        }
        let text = fetch().with_context(|| format!("downloading {name}"))?;
        if !check(&text) {
            let start: String = text.chars().take(300).collect();
            bail!("{name}: the answer is not valid data: {start}");
        }
        fs::write(&path, &text)?;
        Ok(text)
    };
    let overpass = |name: &str, query: &'static str, first: bool| -> Result<String> {
        cached(
            name,
            &|| {
                if !first {
                    std::thread::sleep(PAUSE_BETWEEN_QUERIES);
                }
                let mut last = None;
                for url in args
                    .overpass_url
                    .split(',')
                    .map(str::trim)
                    .filter(|u| !u.is_empty())
                {
                    match overpass_query(&client, url, query) {
                        Ok(text) if poi::parse_overpass(&text).is_ok() => return Ok(text),
                        Ok(_) => {
                            println!("{url}: answer is not Overpass JSON, trying the next server");
                            last = Some(anyhow::anyhow!("{url}: answer is not Overpass JSON"));
                        }
                        Err(error) => {
                            println!("{url}: {error}, trying the next server");
                            last = Some(error);
                        }
                    }
                }
                Err(last.unwrap_or_else(|| anyhow::anyhow!("no Overpass server given")))
            },
            &|text| poi::parse_overpass(text).is_ok(),
        )
    };
    let cameras = overpass("overpass-cameras.json", QUERY_CAMERAS, true)?;
    let fuel = overpass("overpass-fuel.json", QUERY_FUEL, false)?;
    let chargers = overpass("overpass-chargers.json", QUERY_CHARGERS, false)?;
    let mapatlas = cached(
        "mapatlas-ua.geojson",
        &|| get(&client, MAPATLAS_UA_URL),
        &|text| poi::parse_mapatlas(text).is_ok(),
    )?;

    let key = std::env::var(&args.ocm_key_env)
        .ok()
        .filter(|k| !k.trim().is_empty());
    let ocm_cache = cache.join("ocm-ua.json");
    let ocm = match (key, args.offline) {
        (Some(key), false) => {
            let url = format!("{OCM_URL}?output=json&countrycode=UA&maxresults=20000&key={key}");
            // The key is in the URL, so errors must not print it.
            let text = get(&client, &url).map_err(|e| {
                anyhow::anyhow!(
                    "downloading Open Charge Map: {}",
                    scrub(&e.to_string(), &key)
                )
            })?;
            if poi::parse_ocm(&text).is_err() {
                bail!("Open Charge Map answered with something that is not a site list");
            }
            fs::write(&ocm_cache, &text)?;
            Some(text)
        }
        (None, false) => {
            println!(
                "no Open Charge Map key in {}, skipping it",
                args.ocm_key_env
            );
            None
        }
        (_, true) => fs::read_to_string(&ocm_cache).ok(),
    };

    Ok(Sources {
        osm_cameras: poi::parse_overpass(&cameras)?,
        osm_fuel: poi::parse_overpass(&fuel)?,
        osm_chargers: poi::parse_overpass(&chargers)?,
        mapatlas: poi::parse_mapatlas(&mapatlas)?,
        ocm: match ocm {
            Some(text) => poi::parse_ocm(&text)?,
            None => Vec::new(),
        },
    })
}

fn scrub(message: &str, secret: &str) -> String {
    message.replace(secret, "<key>")
}

fn check_sizes(s: &Sources, args: &BuildArgs) -> Result<()> {
    for (what, have, need) in [
        ("OSM speed cameras", s.osm_cameras.len(), args.min_cameras),
        ("OSM fuel stations", s.osm_fuel.len(), args.min_fuel),
        (
            "OSM charging stations",
            s.osm_chargers.len(),
            args.min_chargers,
        ),
    ] {
        println!("{what}: {have}");
        if have < need {
            bail!("only {have} {what} (at least {need} expected); the download looks broken");
        }
    }
    println!(
        "MapAtlas cameras: {}, Open Charge Map sites: {}",
        s.mapatlas.len(),
        s.ocm.len()
    );
    Ok(())
}

fn get(client: &reqwest::blocking::Client, url: &str) -> Result<String> {
    let response = client.get(url).send()?;
    let status = response.status();
    if !status.is_success() {
        bail!("HTTP {status}");
    }
    Ok(response.text()?)
}

/// One POST per dataset. On 429 and 5xx it waits (`Retry-After` when given) and tries again,
/// up to three times, instead of hammering a shared server.
fn overpass_query(client: &reqwest::blocking::Client, url: &str, query: &str) -> Result<String> {
    let mut last = String::new();
    for attempt in 1..=3u64 {
        let response = client.post(url).form(&[("data", query)]).send()?;
        let status = response.status();
        if status.is_success() {
            return Ok(response.text()?);
        }
        let wait = response
            .headers()
            .get("retry-after")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.parse::<u64>().ok())
            .unwrap_or(60 * attempt)
            .min(600);
        last = format!("HTTP {status}");
        if !(status.as_u16() == 429 || status.is_server_error()) {
            break;
        }
        println!("{last}, waiting {wait} s");
        std::thread::sleep(Duration::from_secs(wait));
    }
    bail!("Overpass failed: {last}")
}

fn tempfile_dir(out: &Path, name: &str) -> Result<PathBuf> {
    let dir = out.join(format!(".staging-{name}"));
    if dir.exists() {
        fs::remove_dir_all(&dir)?;
    }
    Ok(dir)
}

/// Files sorted by path with a fixed timestamp, so the same input gives the same bytes.
pub(crate) fn write_zip(dir: &Path, zip_path: &Path) -> Result<()> {
    let mut files = Vec::new();
    collect(dir, dir, &mut files)?;
    files.sort();
    let file = fs::File::create(zip_path)?;
    let mut zip = zip::ZipWriter::new(file);
    let options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated)
        .last_modified_time(zip::DateTime::default())
        .unix_permissions(0o644);
    for rel in files {
        zip.start_file(&rel, options)?;
        zip.write_all(&fs::read(dir.join(&rel))?)?;
    }
    zip.finish()?;
    Ok(())
}

fn collect(root: &Path, dir: &Path, out: &mut Vec<String>) -> Result<()> {
    for entry in fs::read_dir(dir)? {
        let path = entry?.path();
        if path.is_dir() {
            collect(root, &path, out)?;
        } else {
            out.push(
                path.strip_prefix(root)?
                    .to_string_lossy()
                    .replace('\\', "/"),
            );
        }
    }
    Ok(())
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn parse_date(text: &str) -> Result<Date> {
    let parts: Vec<&str> = text.split('-').collect();
    let [y, m, d] = parts.as_slice() else {
        bail!("date must be YYYY-MM-DD");
    };
    Date::new(y.parse()?, m.parse()?, d.parse()?).context("date out of range")
}

fn today() -> Result<Date> {
    let secs = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs();
    let (y, m, d) = civil_from_days((secs / 86_400) as i64);
    Date::new(y as u16, m as u8, d as u8).context("clock gives a date outside 2000-2999")
}

/// Today (UTC) as YYYY-MM-DD.
pub(crate) fn today_text() -> Result<String> {
    let secs = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs();
    let (y, m, d) = civil_from_days((secs / 86_400) as i64);
    Ok(format!("{y:04}-{m:02}-{d:02}"))
}

/// Days since 1970-01-01 to a calendar date (Howard Hinnant's algorithm).
fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

struct CatalogEntry<'a> {
    id: &'a str,
    label: &'a str,
    trains: &'a str,
    file: &'a str,
    size: u64,
    sha256: &'a str,
    tag: &'a str,
    repository: &'a str,
    date: Date,
    with_ocm: bool,
    report: &'a BuildReport,
}

impl CatalogEntry<'_> {
    /// An entry for `catalog/data/packages/poi/`; the workflow opens a pull request with it.
    fn render(&self) -> String {
        let version = format!("{:04}-{:02}", self.date.year, self.date.month);
        let checked = format!(
            "{:04}-{:02}-{:02}",
            self.date.year, self.date.month, self.date.day
        );
        let mut citations = String::from(
            "  - source: openstreetmap\n    url: https://www.openstreetmap.org/copyright\n  - source: mapatlas_camera_index\n    url: https://mapatlas.eu/camera-index\n",
        );
        if self.with_ocm {
            citations.push_str("  - source: open_charge_map\n    url: https://openchargemap.org/site/about/terms\n");
        }
        format!(
            "id: {id}\nkind: poi\nname:\n  en: Ukraine POI and speed cameras ({label})\n  uk: POI та камери швидкості України ({label})\nversion: \"{version}\"\nfiles:\n  - name: {file}\n    size: {size}\n    sha256: {sha256}\nsources:\n  - source: vagflash_poi\n    url: {repository}/releases/download/{tag}/{file}\ncompatible:\n  trains: [\"{trains}\"]\nmedium:\n  role: extras\n  filesystem: fat32\n  mode: format\ncitations:\n{citations}checked: {checked}\ntodo: \"Built by cargo xtask poi build, {points} points. Not tried on a real unit yet, and the catalog has no install procedure for it.\"\n",
            id = self.id,
            label = self.label,
            file = self.file,
            size = self.size,
            sha256 = self.sha256,
            repository = self.repository,
            tag = self.tag,
            trains = self.trains,
            points = self.report.points,
        )
    }
}

fn release_notes(set: &PoiSet, sources: &Sources, entries: &[(&str, BuildReport)]) -> String {
    let mut out = format!(
        "Ukrainian personal POI and speed cameras, {}.\n\n{} points in {} categories. Unpack the archive into the root of an SD card (the files inside, not the folder) and install it from the unit's update menu.\n\n",
        set.date.display(),
        set.point_count(),
        set.categories.len()
    );
    for (label, report) in entries {
        out.push_str(&format!("- {label}: {} files\n", report.files));
    }
    out.push_str(&format!(
        "\nData: OpenStreetMap (ODbL), MapAtlas Camera Index (CC BY 4.0){}. See ATTRIBUTION.txt.\n",
        if sources.ocm.is_empty() {
            ""
        } else {
            ", Open Charge Map (CC BY 4.0)"
        }
    ));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn civil_dates() {
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        assert_eq!(civil_from_days(20_819), (2027, 1, 1));
        assert_eq!(civil_from_days(20_454), (2026, 1, 1));
        assert_eq!(civil_from_days(11_016), (2000, 2, 29));
    }

    #[test]
    fn dates_are_parsed_strictly() {
        assert!(parse_date("2026-12-06").is_ok());
        assert!(parse_date("2026-13-06").is_err());
        assert!(parse_date("2026-12").is_err());
        assert!(parse_date("x-12-06").is_err());
    }

    #[test]
    fn the_key_is_removed_from_error_text() {
        assert_eq!(
            scrub("GET https://x/poi?key=SECRET failed", "SECRET"),
            "GET https://x/poi?key=<key> failed"
        );
    }
}
