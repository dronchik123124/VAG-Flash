use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use rusqlite::{Connection, OptionalExtension, Transaction, params};

use super::error::StationError;
use super::logo::{LogoSize, prepare_logo};
use super::table::{DabService, FmStation, StationTable, name_key};
use crate::poi::Date;

const STATIONS: &str = "Stations";
const LOGOS: &str = "StationLogos";
const COUNTRIES: &str = "CountryRegionData";
const VERSION: &str = "DatabaseVersion";

const STATION_COLUMNS: [&str; 12] = [
    "stationId",
    "country",
    "ecc",
    "piSid",
    "linkedPi",
    "ensembleId",
    "scidi",
    "subChannelId",
    "frequency",
    "shortName",
    "type",
    "logoId",
];
const LOGO_COLUMNS: [&str; 4] = ["logoId", "country", "fileName", "stationLogo"];

/// The country the stations are added under.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Country {
    /// `countryId` of the country in the base database's `CountryRegionData`. It
    /// differs between database releases, so it is read from the database at hand.
    pub id: i64,
    /// Extended country code of the broadcasts, written to `Stations.ecc` (Ukraine: 0xE4).
    pub ecc: u8,
}

#[derive(Debug, Clone)]
pub struct DatabaseOptions {
    pub country: Country,
    pub logo_size: LogoSize,
    /// Replace the logo of a station that already has one. Off by default, so the
    /// official logos stay unless the caller asks for ours.
    pub replace_existing: bool,
    pub today: Date,
}

/// A station a logo belongs to, named the way the station table names it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LogoTarget {
    Fm { pi: u16, name: String },
    Dab { sid: u16 },
}

impl std::fmt::Display for LogoTarget {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Fm { pi, name } => write!(f, "FM {pi:04X} {name}"),
            Self::Dab { sid } => write!(f, "DAB {sid:04X}"),
        }
    }
}

#[derive(Debug, Clone)]
pub struct LogoImage {
    pub target: LogoTarget,
    /// PNG bytes in any size; they are scaled to the size of the database.
    pub png: Vec<u8>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VersionChange {
    pub revision_from: i64,
    pub revision_to: i64,
    pub date_updated: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DatabaseReport {
    pub stations_added: usize,
    pub logos_added: usize,
    pub logos_replaced: usize,
    /// Stations that kept their logo because `replace_existing` is off.
    pub skipped_has_logo: usize,
    /// Logos whose station is not in the station table.
    pub unmatched: Vec<LogoTarget>,
    /// `None` when the database has no `DatabaseVersion` table to bump.
    pub version: Option<VersionChange>,
}

/// Identify Ukraine by the international country name. The numerical id varies
/// between versions and the ECC field can contain a placeholder.
pub fn inspect_ukrainian_base(path: &Path, size: LogoSize) -> Result<Country, StationError> {
    let conn = Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    conn.pragma_update(None, "trusted_schema", false)?;
    check_schema(&conn)?;
    check_table(&conn, VERSION, &["regionCode", "versionRevision"])?;
    check_table(&conn, COUNTRIES, &["countryNameInternational"])?;
    let invalid = || StationError::InvalidRadioBase;
    let good: String = conn.query_row("PRAGMA quick_check(1)", [], |r| r.get(0))?;
    let european: bool = conn.query_row(
        "SELECT count(*) = 1 AND min(lower(trim(regionCode))) = 'europe' FROM DatabaseVersion",
        [],
        |r| r.get(0),
    )?;
    if !european || good != "ok" {
        return Err(invalid());
    }
    let id:Option<i64>=conn.query_row(
        "SELECT min(countryId) FROM CountryRegionData WHERE upper(trim(countryNameInternational)) = 'UKRAINE' HAVING count(DISTINCT countryId) = 1",
        [],|r|r.get(0)).optional()?;
    let id = id.filter(|i| *i > 0).ok_or_else(invalid)?;
    let (w, h) = size.dimensions();
    let header = [
        b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".as_slice(),
        &w.to_be_bytes(),
        &h.to_be_bytes(),
    ]
    .concat();
    let valid:bool=conn.query_row(
        "SELECT count(*) > 0 AND count(*) = sum(CASE WHEN substr(stationLogo,1,24) = ?1 THEN 1 ELSE 0 END) FROM StationLogos", [header],|r|r.get(0))?;
    if !valid {
        return Err(invalid());
    }
    Ok(Country { id, ecc: 0xE4 })
}

/// Checks that the tables and columns the builder writes exist.
pub fn check_schema(conn: &Connection) -> Result<(), StationError> {
    check_table(conn, STATIONS, &STATION_COLUMNS)?;
    check_table(conn, LOGOS, &LOGO_COLUMNS)?;
    check_table(conn, COUNTRIES, &["countryId"])
}

fn columns_of(conn: &Connection, table: &str) -> Result<Option<BTreeSet<String>>, StationError> {
    let mut stmt = conn.prepare(&format!("PRAGMA table_info(\"{table}\")"))?;
    let names = stmt
        .query_map([], |r| r.get::<_, String>(1))?
        .map(|r| r.map(|n| n.to_lowercase()))
        .collect::<Result<BTreeSet<_>, _>>()?;
    Ok((!names.is_empty()).then_some(names))
}

fn check_table(
    conn: &Connection,
    table: &'static str,
    wanted: &[&'static str],
) -> Result<(), StationError> {
    let have = columns_of(conn, table)?.ok_or(StationError::MissingTable(table))?;
    let missing: Vec<&'static str> = wanted
        .iter()
        .copied()
        .filter(|c| !have.contains(&c.to_lowercase()))
        .collect();
    if missing.is_empty() {
        Ok(())
    } else {
        Err(StationError::MissingColumns {
            table,
            columns: missing,
        })
    }
}

/// Copies `base` to `out` and adds the stations and logos to the copy. `base` is
/// never modified. Nothing is left at `out` when the build fails.
pub fn build_database(
    base: &Path,
    out: &Path,
    table: &StationTable,
    logos: &[LogoImage],
    options: &DatabaseOptions,
) -> Result<DatabaseReport, StationError> {
    if out.exists() {
        return Err(StationError::OutputExists(out.to_owned()));
    }
    // Decode and scale everything first: a bad image should not cost a database copy.
    let prepared = logos
        .iter()
        .map(|l| {
            Ok((
                &l.target,
                prepare_logo(&l.png, options.logo_size, &l.target.to_string())?,
            ))
        })
        .collect::<Result<Vec<_>, StationError>>()?;

    let partial = partial_path(out);
    let _ = fs::remove_file(&partial);
    fs::copy(base, &partial)?;
    let result = apply(&partial, table, &prepared, options);
    match result {
        Ok(report) => {
            fs::rename(&partial, out)?;
            Ok(report)
        }
        Err(e) => {
            let _ = fs::remove_file(&partial);
            Err(e)
        }
    }
}

fn partial_path(out: &Path) -> PathBuf {
    let mut name = out.file_name().unwrap_or_default().to_owned();
    name.push(".partial");
    out.with_file_name(name)
}

fn apply(
    path: &Path,
    table: &StationTable,
    logos: &[(&LogoTarget, Vec<u8>)],
    options: &DatabaseOptions,
) -> Result<DatabaseReport, StationError> {
    let mut conn = Connection::open(path)?;
    conn.pragma_update(None, "trusted_schema", false)?;
    check_schema(&conn)?;
    let known: Option<i64> = conn
        .query_row(
            &format!("SELECT countryId FROM {COUNTRIES} WHERE countryId = ?1"),
            [options.country.id],
            |r| r.get(0),
        )
        .optional()?;
    if known.is_none() {
        return Err(StationError::UnknownCountry(options.country.id));
    }

    let tx = conn.transaction()?;
    let mut ids = Ids::new(&tx, options.country.id)?;
    let mut report = DatabaseReport::default();
    for (target, png) in logos {
        let resolved = match target {
            LogoTarget::Fm { pi, name } => find_fm(table, *pi, name).map(Resolved::Fm),
            LogoTarget::Dab { sid } => table.find_dab(*sid).map(Resolved::Dab),
        };
        match resolved {
            Some(station) => add_logo(&tx, &mut ids, &station, png, options, &mut report)?,
            None => report.unmatched.push((*target).clone()),
        }
    }
    if report.stations_added + report.logos_added + report.logos_replaced > 0 {
        report.version = bump_version(&tx, options.today)?;
    }
    tx.commit()?;
    Ok(report)
}

fn find_fm<'a>(table: &'a StationTable, pi: u16, name: &str) -> Option<&'a FmStation> {
    let key = name_key(name);
    table
        .fm
        .iter()
        .find(|s| s.pi == pi && name_key(&s.name) == key)
}

enum Resolved<'a> {
    Fm(&'a FmStation),
    Dab(&'a DabService),
}

struct Existing {
    station_id: i64,
    logo_id: Option<i64>,
}

fn existing_rows(
    tx: &Transaction,
    country: i64,
    station: &Resolved,
) -> Result<Vec<(Option<u32>, Existing)>, StationError> {
    let read = |r: &rusqlite::Row| -> rusqlite::Result<Existing> {
        let logo: Option<i64> = r.get(1)?;
        Ok(Existing {
            station_id: r.get(0)?,
            logo_id: logo.filter(|l| *l >= 0),
        })
    };
    let mut out = Vec::new();
    match station {
        Resolved::Fm(s) => {
            let mut stmt = tx.prepare(&format!(
                "SELECT stationId, logoId, shortName FROM {STATIONS} \
                 WHERE country = ?1 AND type = 'FM' AND piSid = ?2 AND frequency = ?3"
            ))?;
            for &f in &s.frequencies_khz {
                let mut rows = stmt.query(params![country, i64::from(s.pi), i64::from(f)])?;
                while let Some(row) = rows.next()? {
                    if s.pi == 0x6000
                        && row
                            .get::<_, Option<String>>(2)?
                            .is_none_or(|name| name_key(&name) != name_key(&s.name))
                    {
                        return Err(StationError::AmbiguousStation);
                    }
                    out.push((Some(f), read(row)?));
                }
            }
        }
        Resolved::Dab(s) => {
            let mut stmt = tx.prepare(&format!(
                "SELECT stationId, logoId FROM {STATIONS} \
                 WHERE country = ?1 AND type = 'DAB' AND piSid = ?2"
            ))?;
            for row in stmt.query_map(params![country, i64::from(s.sid)], read)? {
                out.push((None, row?));
            }
        }
    }
    Ok(out)
}

fn add_logo(
    tx: &Transaction,
    ids: &mut Ids,
    station: &Resolved,
    png: &[u8],
    options: &DatabaseOptions,
    report: &mut DatabaseReport,
) -> Result<(), StationError> {
    let existing = existing_rows(tx, options.country.id, station)?;
    let current: BTreeSet<i64> = existing.iter().filter_map(|(_, e)| e.logo_id).collect();
    if !current.is_empty() && !options.replace_existing {
        report.skipped_has_logo += 1;
        return Ok(());
    }

    // A logo row that other stations also point at is theirs too; write a new one
    // for this station instead of changing theirs.
    let reusable = match current.iter().next() {
        Some(&logo) if current.len() == 1 => {
            let ours = i64::try_from(existing.len()).unwrap_or(i64::MAX);
            let refs: i64 = tx.query_row(
                &format!("SELECT COUNT(*) FROM {STATIONS} WHERE logoId = ?1"),
                [logo],
                |r| r.get(0),
            )?;
            let row: i64 = tx.query_row(
                &format!("SELECT COUNT(*) FROM {LOGOS} WHERE logoId = ?1"),
                [logo],
                |r| r.get(0),
            )?;
            (refs <= ours && row == 1).then_some(logo)
        }
        _ => None,
    };
    let logo_id = match reusable {
        Some(logo) => {
            tx.execute(
                &format!("UPDATE {LOGOS} SET stationLogo = ?1 WHERE logoId = ?2"),
                params![png, logo],
            )?;
            report.logos_replaced += 1;
            logo
        }
        None => {
            let logo = ids.next_logo(tx)?;
            tx.execute(
                &format!(
                    "INSERT INTO {LOGOS} (logoId, country, fileName, stationLogo) \
                     VALUES (?1, -1, '-1', ?2)"
                ),
                params![logo, png],
            )?;
            report.logos_added += 1;
            logo
        }
    };
    for (_, e) in &existing {
        if e.logo_id != Some(logo_id) {
            tx.execute(
                &format!("UPDATE {STATIONS} SET logoId = ?1 WHERE stationId = ?2"),
                params![logo_id, e.station_id],
            )?;
        }
    }

    match station {
        Resolved::Fm(s) => {
            let have: BTreeSet<u32> = existing.iter().filter_map(|(f, _)| *f).collect();
            for &f in s.frequencies_khz.iter().filter(|f| !have.contains(f)) {
                insert_station(
                    tx,
                    ids,
                    options,
                    Row {
                        pi_sid: i64::from(s.pi),
                        ensemble: -1,
                        frequency: i64::from(f),
                        name: &s.name,
                        kind: "FM",
                        logo: logo_id,
                    },
                )?;
                report.stations_added += 1;
            }
        }
        Resolved::Dab(s) => {
            if existing.is_empty() {
                insert_station(
                    tx,
                    ids,
                    options,
                    Row {
                        pi_sid: i64::from(s.sid),
                        ensemble: i64::from(s.ensemble_id),
                        frequency: -1,
                        name: &s.name,
                        kind: "DAB",
                        logo: logo_id,
                    },
                )?;
                report.stations_added += 1;
            }
        }
    }
    Ok(())
}

struct Row<'a> {
    pi_sid: i64,
    ensemble: i64,
    frequency: i64,
    name: &'a str,
    kind: &'static str,
    logo: i64,
}

// The unused id columns hold -1 in every row of the reference database, FM and DAB alike.
fn insert_station(
    tx: &Transaction,
    ids: &mut Ids,
    options: &DatabaseOptions,
    row: Row,
) -> Result<(), StationError> {
    let id = ids.next_station(tx)?;
    let defaults = if row.kind == "FM" {
        ids.fm_defaults
    } else {
        (-1, row.ensemble, -1, -1)
    };
    tx.execute(
        &format!(
            "INSERT INTO {STATIONS} (stationId, country, ecc, piSid, linkedPi, ensembleId, \
             scidi, subChannelId, frequency, shortName, type, logoId) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)"
        ),
        params![
            id,
            options.country.id,
            i64::from(options.country.ecc),
            row.pi_sid,
            defaults.0,
            defaults.1,
            defaults.2,
            defaults.3,
            row.frequency,
            row.name,
            row.kind,
            row.logo
        ],
    )?;
    Ok(())
}

/// Hands out `stationId` and `logoId` values that continue the numbering of the
/// country and never collide with a row that exists.
struct Ids {
    fm_defaults: (i64, i64, i64, i64),
    station: i64,
    logo: i64,
}

impl Ids {
    fn new(tx: &Transaction, country: i64) -> Result<Self, StationError> {
        let max = |sql: String, with_country: bool| -> Result<Option<i64>, StationError> {
            let v = if with_country {
                tx.query_row(&sql, [country], |r| r.get(0))?
            } else {
                tx.query_row(&sql, [], |r| r.get(0))?
            };
            Ok(v)
        };
        let station = max(
            format!("SELECT MAX(stationId) FROM {STATIONS} WHERE country = ?1"),
            true,
        )?
        .or(max(
            format!("SELECT MAX(stationId) FROM {STATIONS}"),
            false,
        )?)
        .unwrap_or(0);
        let logo = max(
            format!("SELECT MAX(logoId) FROM {STATIONS} WHERE country = ?1"),
            true,
        )?
        .or(max(format!("SELECT MAX(logoId) FROM {LOGOS}"), false)?)
        .unwrap_or(0);
        // A country can also have linked and simulcast services. Only take
        // defaults shared by its ordinary FM rows.
        let fm_defaults = tx
            .query_row(
                "SELECT linkedPi, ensembleId, scidi, subChannelId FROM Stations
             WHERE country=?1 AND type='FM' AND linkedPi<0
             GROUP BY linkedPi, ensembleId, scidi, subChannelId
             ORDER BY COUNT(*) DESC, ensembleId, scidi, subChannelId LIMIT 1",
                [country],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .optional()?
            .unwrap_or((-1, -1, -1, -1));
        Ok(Self {
            fm_defaults,
            station: station + 1,
            logo: logo.max(0) + 1,
        })
    }

    fn next_station(&mut self, tx: &Transaction) -> Result<i64, StationError> {
        loop {
            let id = self.station;
            self.station += 1;
            let taken: i64 = tx.query_row(
                &format!("SELECT COUNT(*) FROM {STATIONS} WHERE stationId = ?1"),
                [id],
                |r| r.get(0),
            )?;
            if taken == 0 {
                return Ok(id);
            }
        }
    }

    fn next_logo(&mut self, tx: &Transaction) -> Result<i64, StationError> {
        loop {
            let id = self.logo;
            self.logo += 1;
            let taken: i64 = tx.query_row(
                &format!("SELECT COUNT(*) FROM {LOGOS} WHERE logoId = ?1"),
                [id],
                |r| r.get(0),
            )?;
            if taken == 0 {
                return Ok(id);
            }
        }
    }
}

/// Raises `versionRevision` by one and moves `creationDate` to today, in the shape
/// the existing value has. A date in a shape that is not recognised is left alone.
fn bump_version(tx: &Transaction, today: Date) -> Result<Option<VersionChange>, StationError> {
    let Some(columns) = columns_of(tx, VERSION)? else {
        return Ok(None);
    };
    if !columns.contains("versionrevision") || !columns.contains("creationdate") {
        return Ok(None);
    }
    let row: Option<(rusqlite::types::Value, rusqlite::types::Value)> = tx
        .query_row(
            &format!("SELECT versionRevision, creationDate FROM {VERSION} LIMIT 1"),
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    let Some((rusqlite::types::Value::Integer(revision), date)) = row else {
        return Ok(None);
    };
    let new_date = renewed_date(&date, today);
    tx.execute(
        &format!("UPDATE {VERSION} SET versionRevision = versionRevision + 1"),
        [],
    )?;
    if let Some(value) = &new_date {
        tx.execute(&format!("UPDATE {VERSION} SET creationDate = ?1"), [value])?;
    }
    Ok(Some(VersionChange {
        revision_from: revision,
        revision_to: revision + 1,
        date_updated: new_date.is_some(),
    }))
}

fn renewed_date(old: &rusqlite::types::Value, today: Date) -> Option<rusqlite::types::Value> {
    use rusqlite::types::Value;
    match old {
        Value::Text(s) => {
            let b = s.as_bytes();
            let iso = b.len() >= 10
                && b[4] == b'-'
                && b[7] == b'-'
                && s.is_char_boundary(10)
                && s[..4].bytes().all(|c| c.is_ascii_digit())
                && s[5..7].bytes().all(|c| c.is_ascii_digit())
                && s[8..10].bytes().all(|c| c.is_ascii_digit());
            iso.then(|| {
                Value::Text(format!(
                    "{:04}-{:02}-{:02}{}",
                    today.year,
                    today.month,
                    today.day,
                    &s[10..]
                ))
            })
        }
        // Unix seconds, if the old value is plausibly one.
        Value::Integer(n) if (1_000_000_000..4_000_000_000).contains(n) => {
            Some(Value::Integer(unix_midnight(today)))
        }
        _ => None,
    }
}

fn unix_midnight(d: Date) -> i64 {
    // Days from civil, Howard Hinnant's algorithm.
    let (y, m, day) = (i64::from(d.year), i64::from(d.month), i64::from(d.day));
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    (era * 146_097 + doe - 719_468) * 86_400
}
