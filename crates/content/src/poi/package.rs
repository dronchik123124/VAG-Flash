use std::fs;
use std::path::{Path, PathBuf};

use sha1::{Digest, Sha1};

use super::db;
use super::error::PoiError;
use super::icons;
use super::model::{Family, Language, PoiSet};
use super::text::{self, SCALES};

pub const FILE_NAME: &str = "metainfo2.txt";
const CHECKSUM_BLOCK: usize = 524_288;

#[derive(Debug)]
pub struct BuildReport {
    pub release: String,
    pub points: usize,
    /// Points per category key, in category order.
    pub categories: Vec<(String, usize)>,
    /// Files in the package folder, `metainfo2.txt` included.
    pub files: usize,
    pub bytes: u64,
}

/// Writes a package for `family` into `out`, which must be missing or empty.
pub fn build(set: &PoiSet, family: &Family, out: &Path) -> Result<BuildReport, PoiError> {
    set.validate()?;
    if let Family::Tsd { language } = family {
        set.validate_single_language(language)?;
    }
    if out.exists() && fs::read_dir(out)?.next().is_some() {
        return Err(PoiError::OutputNotEmpty(out.to_owned()));
    }
    let layout = match family {
        Family::High => Layout::HIGH,
        Family::Tsd { .. } => Layout::TSD,
    };
    let dir = out.join(layout.package_dir);
    fs::create_dir_all(&dir)?;
    fs::create_dir_all(out.join(layout.info_dir))?;

    match family {
        Family::High => write_high_payload(set, &dir)?,
        Family::Tsd { language } => write_tsd_payload(set, language, &dir)?,
    }

    let files = list_files(&dir)?;
    let mut hashes = String::new();
    let mut payload_size = 0u64;
    for rel in &files {
        let bytes = fs::read(dir.join(rel))?;
        payload_size += bytes.len() as u64;
        hashes.push_str(&hash_entry(rel, &bytes));
    }
    write(&dir, "hashes.txt", hashes.as_bytes())?;

    let update = text::update_txt(set);
    write(&out.join(layout.info_dir), "Update.txt", update.as_bytes())?;

    let sums = Sums {
        hashes: hashes.as_bytes(),
        payload_size,
        update: update.as_bytes(),
    };
    let meta = match family {
        Family::High => high_metainfo(set, &sums),
        Family::Tsd { .. } => tsd_metainfo(set, &sums),
    };
    fs::write(out.join(FILE_NAME), meta)?;

    let all = list_files(out)?;
    let mut bytes = 0;
    for rel in &all {
        bytes += fs::metadata(out.join(rel))?.len();
    }
    Ok(BuildReport {
        release: release(set),
        points: set.point_count(),
        categories: set
            .categories
            .iter()
            .map(|c| (c.key.clone(), c.points.len()))
            .collect(),
        files: all.len(),
        bytes,
    })
}

struct Layout {
    package_dir: &'static str,
    info_dir: &'static str,
}

impl Layout {
    const HIGH: Layout = Layout {
        package_dir: "PersonalPOI/Package/0/default",
        info_dir: "PersonalPOI/InfoFile/0/default",
    };
    const TSD: Layout = Layout {
        package_dir: "personalpoi/ppoidb/1/default",
        info_dir: "personalpoi/InfoFile/1/default",
    };
}

struct Sums<'a> {
    hashes: &'a [u8],
    payload_size: u64,
    update: &'a [u8],
}

fn write_high_payload(set: &PoiSet, dir: &Path) -> Result<(), PoiError> {
    db::write_high(&dir.join("poidata.db"), set)?;
    write(dir, "bitmaps.xml", text::bitmaps_xml(set).as_bytes())?;
    write(dir, "categories.pc", text::categories_pc(set).as_bytes())?;
    write(dir, "lang_map.xml", text::lang_map_xml(set).as_bytes())?;
    write(dir, "versions.xml", text::VERSIONS_XML.as_bytes())?;
    for lang in text::languages(set) {
        write(
            dir,
            &text::strings_file(lang),
            text::strings_xml(set, lang).as_bytes(),
        )?;
    }
    for c in &set.categories {
        for scale in &SCALES {
            let png = icons::render_png(&c.icon, scale.size, &c.key)?;
            write(dir, &text::icon_file(&c.key, scale), &png)?;
        }
    }
    Ok(())
}

fn write_tsd_payload(set: &PoiSet, language: &Language, dir: &Path) -> Result<(), PoiError> {
    db::write_tsd(&dir.join("poidata.db3"), set, language)?;
    for c in &set.categories {
        let png = icons::render_png(&c.icon, SCALES[0].size, &c.key)?;
        write(dir, &format!("icon/{}.png", c.key), &png)?;
    }
    Ok(())
}

fn release(set: &PoiSet) -> String {
    format!("POI {}", set.date.display())
}

fn write(dir: &Path, rel: &str, bytes: &[u8]) -> Result<(), PoiError> {
    let path = dir.join(rel);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(path, bytes)?;
    Ok(())
}

/// Relative paths with `/`, files in the folder itself first, then sub-folders, each sorted.
/// `hashes.txt` is not listed because it is what lists the others.
fn list_files(root: &Path) -> Result<Vec<String>, PoiError> {
    fn walk(root: &Path, dir: &Path, out: &mut Vec<String>) -> Result<(), PoiError> {
        for entry in fs::read_dir(dir)? {
            let path: PathBuf = entry?.path();
            if path.is_dir() {
                walk(root, &path, out)?;
            } else if let Ok(rel) = path.strip_prefix(root) {
                out.push(rel.to_string_lossy().replace('\\', "/"));
            }
        }
        Ok(())
    }
    let mut files = Vec::new();
    walk(root, root, &mut files)?;
    files.retain(|f| f != "hashes.txt");
    files.sort_by(|a, b| (a.contains('/'), a).cmp(&(b.contains('/'), b)));
    Ok(files)
}

fn block_hashes(bytes: &[u8]) -> Vec<String> {
    bytes
        .chunks(CHECKSUM_BLOCK)
        .map(|chunk| hex(&Sha1::digest(chunk)))
        .collect()
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// `CheckSum`, `CheckSum1`, `CheckSum2`, and so on, one per block.
fn checksum_lines(bytes: &[u8]) -> String {
    block_hashes(bytes)
        .iter()
        .enumerate()
        .map(|(i, h)| {
            let n = if i == 0 { String::new() } else { i.to_string() };
            format!("CheckSum{n} = \"{h}\"\r\n")
        })
        .collect()
}

fn hash_entry(name: &str, bytes: &[u8]) -> String {
    format!(
        "FileName = \"{name}\"\r\nFileSize = \"{}\"\r\nCheckSumSize = \"{CHECKSUM_BLOCK}\"\r\n{}\r\n",
        bytes.len(),
        checksum_lines(bytes)
    )
}

fn high_metainfo(set: &PoiSet, sums: &Sums<'_>) -> String {
    let Sums {
        hashes,
        payload_size,
        update,
    } = *sums;
    let version = set.date.compact();
    let body = format!(
        "{HEADER}\r\n\
         [common]\r\n\
         skipSaveTrainName = \"true\"\r\n\
         vendor = \"ESO\"\r\n\
         skipCheckSignatureAndVariant = \"true\"\r\n\
         region = \"Europe\"\r\n\
         region2 = \"RoW\"\r\n\
         region3 = \"USA\"\r\n\
         variant = \"FM?-H-*-*-*\"\r\n\
         release = \"{release}\"\r\n\
         UserSWDL = \"true\"\r\n\
         skipMetaCRC = \"true\"\r\n\
         @@CHECKSUM@@\
         skipFileCopyCrc = \"true\"\r\n\
         \r\n\
         [PersonalPOI]\r\n\
         VendorInfo = \"ESO\"\r\n\
         DeviceDescription = \"Personal POI Packages\"\r\n\
         \r\n\
         ConfigComponent = \"PersonalPOI\"\r\n\
         PacketName = \"Package\"\r\n\
         ConfigCheckPath = \"PersonalPOI/Package/0/default\"\r\n\
         ConfigFinalizePath = \"/net/mmx/mnt/navdb/PersonalPOI/Package\"\r\n\
         IncludeModules = \",Package,\"\r\n\
         \r\n\
         [PersonalPOI\\Package\\0\\default\\Dir]\r\n\
         CheckSumSize = \"{CHECKSUM_BLOCK}\"\r\n\
         {dir_sums}\
         FileSize = \"{payload_size}\"\r\n\
         CheckType = \"CheckReadData\"\r\n\
         DeleteDestinationDirBeforeCopy = \"true\"\r\n\
         Version = \"{version}\"\r\n\
         UpdateOnlyExisting = \"false\"\r\n\
         IsDestinationInFFS = \"false\"\r\n\
         Source = \"\"\r\n\
         Destination = \"/net/mmx/mnt/navdb/PersonalPOI/Package\"\r\n\
         DisplayName = \"Personal POIs\"\r\n\
         \r\n\
         [PersonalPOI\\InfoFile\\0\\default\\File]\r\n\
         CheckSumSize = \"{CHECKSUM_BLOCK}\"\r\n\
         {info_sums}\
         FileSize = \"{info_size}\"\r\n\
         Version = \"{version}\"\r\n\
         Source = \"Update.txt\"\r\n\
         Destination = \"/net/mmx/mnt/navdb/PersonalPOI/Update.txt\"\r\n\
         DisplayName = \"Database Information\"\r\n\
         DeleteDestinationDirBeforeCopy = \"true\"\r\n\
         UpdateOnlyExisting = \"false\"\r\n",
        release = release(set),
        dir_sums = checksum_lines(hashes),
        info_sums = checksum_lines(update),
        info_size = update.len(),
    );
    seal_metafile(&body)
}

/// Replaces `@@CHECKSUM@@` with the `MetafileChecksum` line. The unit checks that
/// value against the file with the line removed.
fn seal_metafile(body: &str) -> String {
    let digest = hex(&Sha1::digest(body.replace("@@CHECKSUM@@", "").as_bytes()));
    body.replace(
        "@@CHECKSUM@@",
        &format!("MetafileChecksum = \"{digest}\"\r\n"),
    )
}

// Hardware variants the reference package lists for MST2 (TechniSat) units.
const TSD_VARIANTS: [&str; 25] = [
    "17206", "17207", "37206", "37207", "47203", "47204", "17216", "17217", "37212", "37213",
    "47208", "47209", "17212", "37208", "47205", "17222", "47210", "17224", "37214", "17210",
    "17220", "47213", "47214", "47215", "47216",
];

const TSD_REGIONS: [&str; 7] = ["Europe", "RoW", "USA", "Japan", "China", "Taiwan", "CN"];

fn tsd_metainfo(set: &PoiSet, sums: &Sums<'_>) -> String {
    let Sums {
        hashes,
        payload_size,
        update,
    } = *sums;
    let version = set.date.compact();
    let mut body = String::from(HEADER);
    body.push_str("\r\n[common]\r\n");
    body.push_str(&format!(
        "Release = \"{}\"\r\nMUVersion = \"----\"\r\nVendor = \"TechniSat\"\r\n",
        release(set)
    ));
    for (i, v) in TSD_VARIANTS.iter().enumerate() {
        let n = if i == 0 {
            String::new()
        } else {
            (i + 1).to_string()
        };
        body.push_str(&format!("Variant{n} = \"{v}\"\r\n"));
    }
    body.push_str(
        "SkipSaveTrainName = \"true\"\r\nUserSWDL = \"true\"\r\nEngineering = \"false\"\r\n",
    );
    for (i, r) in TSD_REGIONS.iter().enumerate() {
        let n = if i == 0 {
            String::new()
        } else {
            (i + 1).to_string()
        };
        body.push_str(&format!("Region{n} = \"{r}\"\r\n"));
    }
    body.push_str("DelMmeBackups = \"true\"\r\n@@CHECKSUM@@\r\n");
    body.push_str(&format!(
        "[personalpoi]\r\n\
         VendorInfo = \"TechniSat\"\r\n\
         DeviceDescription = \"personalpoi\"\r\n\
         DeviceRelease = \"3\"\r\n\
         RequiredVersionOfDM = \"0\"\r\n\
         MainUnitDevice = \"true\"\r\n\
         \r\n\
         [personalpoi\\ppoidb\\1\\default\\Dir]\r\n\
         CheckSumSize = \"{CHECKSUM_BLOCK}\"\r\n\
         {dir_sums}\
         FileSize = \"{payload_size}\"\r\n\
         Source = \"\"\r\n\
         Destination = \"/tsd/var/nav/personalpoi/\"\r\n\
         Version = \"{version}\"\r\n\
         \r\n\
         [personalpoi\\InfoFile\\1\\default\\File]\r\n\
         CheckSumSize = \"{CHECKSUM_BLOCK}\"\r\n\
         {info_sums}\
         FileSize = \"{info_size}\"\r\n\
         Source = \"Update.txt\"\r\n\
         Destination = \"/tsd/etc/PoiUpdate.txt\"\r\n\
         Version = \"{version}\"\r\n",
        dir_sums = checksum_lines(hashes),
        info_sums = checksum_lines(update),
        info_size = update.len(),
    ));
    seal_metafile(&body)
}

const HEADER: &str = "#################################################################################\r\n# \r\n# This is the description file for the Software Update of Volkswagen components\r\n# \r\n#################################################################################\r\n";
