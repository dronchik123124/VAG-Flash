use std::fs;
use std::io::Cursor;
use std::path::Path;

use image::{ColorType, ImageFormat, ImageReader};

use super::error::LogoPackError;
use super::provenance::{Provenance, is_png_name};
use crate::station::{LogoSize, prepare_logo};

pub const PROVENANCE_FILE: &str = "PROVENANCE.yaml";
pub const ATTRIBUTION_FILE: &str = "ATTRIBUTION.txt";
pub const LOGOS_DIR: &str = "logos";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CardReport {
    pub images: usize,
    pub bytes: u64,
}

fn read_provenance(path: &Path) -> Result<Provenance, LogoPackError> {
    match fs::read_to_string(path) {
        Ok(text) => Provenance::parse(&text),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            Err(LogoPackError::MissingFile(PROVENANCE_FILE))
        }
        Err(e) => Err(e.into()),
    }
}

/// Names of the regular files in `dir`, sorted. Anything else (folders, links) is
/// reported as a problem by the caller through its odd name.
fn list(dir: &Path, problems: &mut Vec<String>) -> Result<Vec<String>, LogoPackError> {
    let mut names = Vec::new();
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if entry.file_type()?.is_file() {
            names.push(name);
        } else {
            problems.push(format!("{name}: not a regular file"));
        }
    }
    names.sort();
    Ok(names)
}

fn pngs(names: &[String], allowed_other: &[&str], problems: &mut Vec<String>) -> Vec<String> {
    let mut out = Vec::new();
    for name in names {
        if is_png_name(name) {
            out.push(name.clone());
        } else if !allowed_other.contains(&name.as_str()) {
            problems.push(format!("{name}: not an image the pack may hold"));
        }
    }
    out
}

/// Checks a pack repository: `PROVENANCE.yaml` at the root and `logos/*.png`. Every image
/// needs an entry with a source, a legal basis and a date, and every entry an image.
pub fn validate_source(repo: &Path) -> Result<Provenance, LogoPackError> {
    let provenance = read_provenance(&repo.join(PROVENANCE_FILE))?;
    let logos = repo.join(LOGOS_DIR);
    if !logos.is_dir() {
        return Err(LogoPackError::MissingFile(LOGOS_DIR));
    }
    let mut problems = Vec::new();
    let names = list(&logos, &mut problems)?;
    let files = pngs(&names, &[], &mut problems);
    problems.extend(provenance.problems(&files));
    if problems.is_empty() {
        Ok(provenance)
    } else {
        Err(LogoPackError::Invalid(problems))
    }
}

/// Writes the card tree for the manual import menu into `out`: every image converted to
/// the unit's size, the provenance file and a credit list. `out` must be missing or empty.
pub fn build_card(repo: &Path, out: &Path, size: LogoSize) -> Result<CardReport, LogoPackError> {
    build_selection(repo, out, size, None)
}

pub fn build_selection(
    repo: &Path,
    out: &Path,
    size: LogoSize,
    selected: Option<&[String]>,
) -> Result<CardReport, LogoPackError> {
    let mut provenance = validate_source(repo)?;
    if let Some(files) = selected {
        provenance.images.retain(|e| files.contains(&e.file));
        if files.is_empty() || files.len() != provenance.images.len() {
            return Err(LogoPackError::Invalid(vec![
                "Select at least one station and use each known file only once".to_owned(),
            ]));
        }
    }
    if out.exists() && fs::read_dir(out)?.next().is_some() {
        return Err(LogoPackError::OutputNotEmpty(out.to_owned()));
    }
    let target = out.join(LOGOS_DIR);
    fs::create_dir_all(&target)?;
    let mut bytes = 0;
    for entry in &provenance.images {
        let source = fs::read(repo.join(LOGOS_DIR).join(&entry.file))?;
        let png = prepare_logo(&source, size, &entry.file)?;
        bytes += png.len() as u64;
        fs::write(target.join(&entry.file), png)?;
    }
    let yaml =
        serde_yaml_ng::to_string(&provenance).map_err(|e| LogoPackError::Parse(e.to_string()))?;
    fs::write(target.join(PROVENANCE_FILE), yaml)?;
    fs::write(target.join(ATTRIBUTION_FILE), attribution(&provenance))?;
    Ok(CardReport {
        images: provenance.images.len(),
        bytes,
    })
}

/// Checks a card tree (a downloaded pack after unpacking, or what [`build_card`] wrote):
/// `logos/` holds the provenance file, optionally the credit list, and only PNG images,
/// each of exactly the unit's size in 8-bit RGBA, each with an entry.
pub fn validate_card(root: &Path, size: LogoSize) -> Result<Provenance, LogoPackError> {
    let logos = root.join(LOGOS_DIR);
    if !logos.is_dir() {
        return Err(LogoPackError::MissingFile(LOGOS_DIR));
    }
    let provenance = read_provenance(&logos.join(PROVENANCE_FILE))?;
    let mut problems = Vec::new();
    let names = list(&logos, &mut problems)?;
    let files = pngs(&names, &[PROVENANCE_FILE, ATTRIBUTION_FILE], &mut problems);
    problems.extend(provenance.problems(&files));
    let (w, h) = size.dimensions();
    for file in &files {
        match check_image(&logos.join(file), (w, h)) {
            Ok(()) => {}
            Err(reason) => problems.push(format!("{file}: {reason}")),
        }
    }
    if problems.is_empty() {
        Ok(provenance)
    } else {
        Err(LogoPackError::Invalid(problems))
    }
}

fn check_image(path: &Path, (w, h): (u32, u32)) -> Result<(), String> {
    let bytes = fs::read(path).map_err(|e| e.to_string())?;
    let decoded = ImageReader::with_format(Cursor::new(bytes), ImageFormat::Png)
        .decode()
        .map_err(|e| format!("not a usable PNG: {e}"))?;
    if (decoded.width(), decoded.height()) != (w, h) {
        return Err(format!(
            "is {}x{}, expected {w}x{h}",
            decoded.width(),
            decoded.height()
        ));
    }
    if decoded.color() != ColorType::Rgba8 {
        return Err("is not 8-bit RGBA".into());
    }
    Ok(())
}

fn attribution(provenance: &Provenance) -> String {
    let mut out = String::from(
        "Station logos are trademarks of their stations. Each image is used on the basis\n\
         recorded below.\n",
    );
    let mut images: Vec<_> = provenance.images.iter().collect();
    images.sort_by(|a, b| a.file.cmp(&b.file));
    for e in images {
        out.push_str(&format!(
            "\n{} ({})\n  {}\n  Source: {}\n",
            e.station, e.file, e.terms, e.source_url
        ));
        if let Some(credit) = e.attribution.as_deref().filter(|c| !c.trim().is_empty()) {
            out.push_str(&format!("  Credit: {credit}\n"));
        }
    }
    out
}
