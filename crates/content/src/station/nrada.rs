use std::collections::BTreeSet;
use std::path::Path;

use calamine::{Data, Reader, Xlsx, open_workbook};

use super::error::StationError;
use super::input::parse_mhz;

/// One FM licence line of the NRADA register of media subjects (CC BY 4.0, see
/// `docs/SOURCES.md`). The register has no PI, PS or DAB service id.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NradaFm {
    pub licence: String,
    /// Programme name from the licence ("Позивні"), not the PS the transmitter sends.
    pub programme: String,
    pub settlement: String,
    pub oblast: String,
    pub frequency_khz: u32,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NradaReport {
    pub rows: usize,
    pub fm: usize,
    pub dab: usize,
    pub bad_frequency: usize,
    pub no_programme: usize,
    pub duplicates: usize,
    pub occupied: usize,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NradaRegister {
    pub entries: Vec<NradaFm>,
    pub report: NradaReport,
}

/// Oblasts the register still lists licences for although they are not under Ukrainian
/// control. Matched as a part of the name: the register writes "АР Крим" and
/// "Автономна Республіка Крим" both.
const EXCLUDED_OBLASTS: [&str; 3] = ["крим", "севастополь", "луганськ"];

/// Rows as text, first the header row found by its column titles, then the data.
pub fn parse_rows(
    rows: &[Vec<String>],
    skip_occupied: bool,
) -> Result<NradaRegister, StationError> {
    let bad = |reason: &str| StationError::Input {
        line: 0,
        reason: reason.to_owned(),
    };
    let header_at = rows
        .iter()
        .position(|r| r.iter().any(|c| c.trim() == "Позивні"))
        .ok_or_else(|| bad("no header row with a Позивні column"))?;
    let header = &rows[header_at];
    let col = |name: &str| header.iter().position(|c| c.trim() == name);
    let (Some(licence), Some(programme), Some(settlement), Some(oblast), Some(tech), Some(freq)) = (
        col("Ідентифікатор медіа"),
        col("Позивні"),
        col("Населений пункт"),
        col("Область"),
        col("Вид медіа/Технологія"),
        col("Частота"),
    ) else {
        return Err(bad("the header lacks one of the expected columns"));
    };

    let mut out = NradaRegister::default();
    let mut seen = BTreeSet::new();
    for row in rows.iter().skip(header_at + 1) {
        let cell = |c: usize| row.get(c).map(|s| s.trim()).unwrap_or("");
        let tech = cell(tech);
        if !tech.contains("МГц") && !tech.contains("T-DAB") {
            continue;
        }
        out.report.rows += 1;
        if tech.contains("T-DAB") {
            out.report.dab += 1;
            continue;
        }
        let name = clean_programme(cell(programme));
        if name.is_empty() {
            out.report.no_programme += 1;
            continue;
        }
        let Some(frequency_khz) = parse_mhz(cell(freq)) else {
            out.report.bad_frequency += 1;
            continue;
        };
        let oblast_name = cell(oblast).to_lowercase();
        if skip_occupied && EXCLUDED_OBLASTS.iter().any(|o| oblast_name.contains(o)) {
            out.report.occupied += 1;
            continue;
        }
        let entry = NradaFm {
            licence: cell(licence).to_owned(),
            programme: name,
            settlement: cell(settlement).to_owned(),
            oblast: cell(oblast).to_owned(),
            frequency_khz,
        };
        let key = (
            entry.licence.clone(),
            entry.settlement.to_lowercase(),
            entry.frequency_khz,
            entry.programme.to_lowercase(),
        );
        if !seen.insert(key) {
            out.report.duplicates += 1;
            continue;
        }
        out.report.fm += 1;
        out.entries.push(entry);
    }
    Ok(out)
}

/// Licence call signs carry quotes and a "(комбіноване)" style note that no unit shows.
fn clean_programme(raw: &str) -> String {
    let mut s = raw.replace(['"', '«', '»'], " ");
    if let Some(open) = s.rfind('(')
        && s.trim_end().ends_with(')')
    {
        s.truncate(open);
    }
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Reads the first sheet of the register's XLSX file.
pub fn read_xlsx(path: &Path, skip_occupied: bool) -> Result<NradaRegister, StationError> {
    let bad = |e: String| StationError::Input { line: 0, reason: e };
    let mut book: Xlsx<std::io::BufReader<std::fs::File>> =
        open_workbook(path).map_err(|e: calamine::XlsxError| bad(e.to_string()))?;
    let range = book
        .worksheet_range_at(0)
        .ok_or_else(|| bad("the workbook has no sheet".into()))?
        .map_err(|e| bad(e.to_string()))?;
    let rows: Vec<Vec<String>> = range
        .rows()
        .map(|r| {
            r.iter()
                .map(|c| match c {
                    Data::Empty => String::new(),
                    other => other.to_string(),
                })
                .collect()
        })
        .collect();
    parse_rows(&rows, skip_occupied)
}
