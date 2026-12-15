use crate::{CommandError, CommandResult};
use serde::Serialize;
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    sync::atomic::AtomicBool,
};
use tauri::{AppHandle, Manager, Runtime};
use tauri_plugin_dialog::DialogExt;
use vagflash_content::{
    logopack,
    poi::Date,
    station::{self, DatabaseOptions, LogoImage, LogoSize, LogoTarget, StationTable},
};
use vagflash_verify::archive;

#[derive(Serialize, specta::Type)]
pub struct RadioResult {
    pub logos: u32,
    pub stations: u32,
    pub skipped: u32,
    pub conflicts: u32,
    pub missing_pi: u32,
    pub revision: String,
}

fn input_error(_: std::io::Error) -> CommandError {
    CommandError::new("station_io")
}

fn station_error(e: station::StationError) -> CommandError {
    match e {
        station::StationError::Input { line, .. } => {
            CommandError::new("station_csv").with("line", line)
        }
        station::StationError::AmbiguousStation => CommandError::new("station_ambiguous"),
        _ => CommandError::new("station_invalid_base"),
    }
}

pub(super) fn choose<R: Runtime>(
    app: &AppHandle<R>,
    title: String,
    extension: &str,
) -> CommandResult<PathBuf> {
    let mut dialog = app.dialog().file().set_title(title);
    if extension != "folder" {
        dialog = dialog.add_filter(extension, &[extension]);
    }
    if let Some(window) = app.get_webview_window("main") {
        dialog = dialog.set_parent(&window);
    }
    let path = if extension == "folder" {
        dialog.blocking_pick_folder()
    } else {
        dialog.blocking_pick_file()
    };
    path.ok_or_else(|| CommandError::new("cancelled"))?
        .into_path()
        .map_err(|_| CommandError::new("station_io"))
}

#[tauri::command]
#[specta::specta]
pub async fn build_radio_database<R: Runtime>(
    app: AppHandle<R>,
    mh2p: bool,
    base_title: String,
    csv_title: String,
    folder_title: String,
) -> CommandResult<RadioResult> {
    let picker = app.clone();
    let (base, csv, output) = tauri::async_runtime::spawn_blocking(move || -> CommandResult<_> {
        let base = choose(&picker, base_title, "sqlite")?;
        let csv = choose(&picker, csv_title, "csv")?;
        let output = choose(&picker, folder_title, "folder")?.join("VW_STL_DB.sqlite");
        if output.exists() {
            return Err(CommandError::new("station_output_exists"));
        }
        Ok((base, csv, output))
    })
    .await
    .map_err(|_| CommandError::new("station_io"))??;
    let (pack, root) = super::commands::station_pack(app).await?;
    let size = if mh2p { LogoSize::Mh2p } else { LogoSize::Mib2 };
    tauri::async_runtime::spawn_blocking(move || build(&base, &csv, &pack, &output, &root, size))
        .await
        .map_err(|_| CommandError::new("station_io"))?
}

pub fn build(
    base: &Path,
    csv: &Path,
    pack: &Path,
    output: &Path,
    root: &Path,
    size: LogoSize,
) -> CommandResult<RadioResult> {
    if output.exists() {
        return Err(CommandError::new("station_output_exists"));
    }
    let country = station::inspect_ukrainian_base(base, size).map_err(station_error)?;
    let text = fs::read_to_string(csv).map_err(input_error)?;
    let table = StationTable::build(
        &station::parse_transmitters_csv(&text).map_err(station_error)?,
        &[],
    );
    let scratch = tempfile::tempdir_in(root).map_err(input_error)?;
    let unpack = scratch.path().join("logos");
    let src = archive::ArchiveSource::detect(pack).map_err(|e| CommandError::new(e.code()))?;
    archive::extract(&src, &unpack, &mut |_| {}, &AtomicBool::new(false))
        .map_err(|e| CommandError::new(e.code()))?;
    let dir = super::stage::unpack_root(&unpack, Some("*"))?;
    let provenance = logopack::validate_source(&dir).map_err(|e| {
        CommandError::new(e.code())
            .with("first", e)
            .with("count", 1)
    })?;
    // A duplicate name is not enough evidence to choose one of two images.
    let mut by_name = BTreeMap::new();
    for image in provenance.images {
        by_name
            .entry(station::name_key(&image.station))
            .and_modify(|v| *v = None)
            .or_insert(Some(image.file));
    }
    let mut logos = Vec::new();
    for fm in &table.fm {
        let Some(Some(file)) = by_name.get(&station::name_key(&fm.name)) else {
            continue;
        };
        logos.push(LogoImage {
            target: LogoTarget::Fm {
                pi: fm.pi,
                name: fm.name.clone(),
            },
            png: fs::read(dir.join(logopack::LOGOS_DIR).join(file)).map_err(input_error)?,
        });
    }
    if logos.is_empty() {
        return Err(CommandError::new("station_no_matches"));
    }
    let now = time::OffsetDateTime::now_utc();
    let options = DatabaseOptions {
        country,
        logo_size: size,
        replace_existing: false,
        today: Date {
            year: now.year() as u16,
            month: now.month() as u8,
            day: now.day(),
        },
    };
    let built = scratch.path().join("generated.sqlite");
    let report =
        station::build_database(base, &built, &table, &logos, &options).map_err(station_error)?;
    let version = report
        .version
        .ok_or_else(|| CommandError::new("station_no_matches"))?;
    station::inspect_ukrainian_base(&built, size).map_err(station_error)?;
    let parent = output
        .parent()
        .ok_or_else(|| CommandError::new("station_io"))?;
    let mut tmp = tempfile::NamedTempFile::new_in(parent).map_err(input_error)?;
    std::io::copy(&mut fs::File::open(&built).map_err(input_error)?, &mut tmp)
        .map_err(input_error)?;
    tmp.as_file().sync_all().map_err(input_error)?;
    tmp.persist_noclobber(output).map_err(|e| {
        if e.error.kind() == std::io::ErrorKind::AlreadyExists {
            CommandError::new("station_output_exists")
        } else {
            input_error(e.error)
        }
    })?;
    Ok(RadioResult {
        logos: report.logos_added as u32,
        stations: report.stations_added as u32,
        skipped: (table.fm.len() - logos.len() + report.skipped_has_logo) as u32,
        conflicts: table.report.conflicts.len() as u32,
        missing_pi: table.report.no_pi as u32,
        revision: version.revision_to.to_string(),
    })
}

pub const AUDI_PACKAGE: &str = "audi_rsdb";
pub const DATABASE: &str = "VW_STL_DB.sqlite";

fn digest(path: &Path) -> CommandResult<String> {
    vagflash_verify::package::sha256_file(path, &AtomicBool::new(false), &mut |_| {})
        .map_err(|_| CommandError::new("station_io"))
}

pub fn cache_audi_database(
    cache: &mut vagflash_fetch::Cache,
    job: &super::record::JobRecord,
    path: &Path,
) -> CommandResult<super::record::FileRecord> {
    use crate::cache::cache_error;
    let name = job.cache_name(AUDI_PACKAGE, DATABASE);
    let dir = tempfile::tempdir_in(cache.root()).map_err(input_error)?;
    let copy = dir.path().join(DATABASE);
    cache
        .ensure_space(fs::metadata(path).map_err(input_error)?.len())
        .map_err(|e| cache_error(&e))?;
    fs::copy(path, &copy).map_err(input_error)?;
    station::inspect_ukrainian_base(&copy, LogoSize::Mib2).map_err(station_error)?;
    let sha = digest(&copy)?;
    let entry = cache
        .insert(AUDI_PACKAGE, &name, &copy, &sha)
        .map_err(|e| cache_error(&e))?;
    Ok(super::record::FileRecord {
        package: AUDI_PACKAGE.into(),
        name: DATABASE.into(),
        sha256: sha,
        size: entry.size,
        verified: false,
    })
}

pub(super) fn apply_audi_database(
    cache: &vagflash_fetch::Cache,
    job: &super::record::JobRecord,
    card: &Path,
) -> CommandResult<()> {
    let Some(file) = job
        .files
        .iter()
        .find(|f| f.package == AUDI_PACKAGE && f.name == DATABASE)
    else {
        return Ok(());
    };
    let source = cache
        .get(AUDI_PACKAGE, &job.cache_name(AUDI_PACKAGE, DATABASE))
        .filter(|entry| {
            entry.sha256 == file.sha256
                && entry.verification != vagflash_fetch::Verification::Failed
        })
        .ok_or_else(|| CommandError::new("station_selected_missing"))?;
    // Only replace the database inside the scratch tree, never the Toolbox ZIP.
    let dest = card.join("mod/RSDB").join(DATABASE);
    if !dest.is_file() {
        return Err(CommandError::new("station_selected_missing"));
    }
    fs::copy(cache.path_of(source), &dest).map_err(input_error)?;
    if digest(&dest)? != file.sha256 {
        return Err(CommandError::new("station_selected_missing"));
    }
    station::inspect_ukrainian_base(&dest, LogoSize::Mib2).map_err(station_error)?;
    Ok(())
}
