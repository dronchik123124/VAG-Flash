use super::error::StationError;
use super::table::{DabEntry, FM_MAX_KHZ, FM_MIN_KHZ, Transmitter};

fn bad(line: usize, reason: impl Into<String>) -> StationError {
    StationError::Input {
        line,
        reason: reason.into(),
    }
}

fn reader(text: &str) -> csv::Reader<&[u8]> {
    csv::ReaderBuilder::new()
        .flexible(true)
        .from_reader(text.as_bytes())
}

fn columns(headers: &csv::StringRecord, names: &[&str]) -> Result<Vec<usize>, StationError> {
    names
        .iter()
        .map(|n| {
            headers
                .iter()
                .position(|h| h.trim().eq_ignore_ascii_case(n))
                .ok_or_else(|| bad(1, format!("header needs a {n} column")))
        })
        .collect()
}

fn hex16(text: &str, line: usize, what: &str) -> Result<u16, StationError> {
    let t = text.trim().trim_start_matches("0x");
    u16::from_str_radix(t, 16)
        .map_err(|_| bad(line, format!("{what} {text:?} is not 1 to 4 hex digits")))
}

/// MHz as written by people and APIs (`99.8`) to kHz, on the 50 kHz raster.
pub fn parse_mhz(text: &str) -> Option<u32> {
    let value: f64 = text.trim().replace(',', ".").parse().ok()?;
    let khz = (value * 1000.0).round();
    if !(f64::from(FM_MIN_KHZ)..=f64::from(FM_MAX_KHZ)).contains(&khz) {
        return None;
    }
    let khz = khz as u32;
    khz.is_multiple_of(50).then_some(khz)
}

/// CSV with a header row and the columns `pi` (hex, may be empty), `frequency`
/// (MHz) and `ps`. A frequency outside 87.5 to 108.0 MHz or off the 50 kHz raster
/// is an input error, because the file was prepared by hand or by our own tool.
pub fn parse_transmitters_csv(text: &str) -> Result<Vec<Transmitter>, StationError> {
    let mut reader = reader(text);
    let headers = reader.headers().map_err(|e| bad(1, e.to_string()))?.clone();
    let cols = columns(&headers, &["pi", "frequency", "ps"])?;
    let mut out = Vec::new();
    for (i, record) in reader.records().enumerate() {
        let line = i + 2;
        let record = record.map_err(|e| bad(line, e.to_string()))?;
        let field = |c: usize| record.get(cols[c]).unwrap_or("").trim();
        let pi = match field(0) {
            "" => None,
            t => Some(hex16(t, line, "pi")?),
        };
        let frequency_khz = parse_mhz(field(1)).ok_or_else(|| {
            bad(
                line,
                format!("frequency {:?} is not an FM frequency in MHz", field(1)),
            )
        })?;
        out.push(Transmitter {
            pi,
            frequency_khz,
            ps: field(2).to_owned(),
        });
    }
    Ok(out)
}

/// CSV with a header row and the columns `sid` (hex), `ensemble_id` (hex) and `label`.
pub fn parse_dab_csv(text: &str) -> Result<Vec<DabEntry>, StationError> {
    let mut reader = reader(text);
    let headers = reader.headers().map_err(|e| bad(1, e.to_string()))?.clone();
    let cols = columns(&headers, &["sid", "ensemble_id", "label"])?;
    let mut out = Vec::new();
    for (i, record) in reader.records().enumerate() {
        let line = i + 2;
        let record = record.map_err(|e| bad(line, e.to_string()))?;
        let field = |c: usize| record.get(cols[c]).unwrap_or("").trim();
        let sid = u32::from_str_radix(field(0).trim_start_matches("0x"), 16)
            .map_err(|_| bad(line, format!("sid {:?} is not hex", field(0))))?;
        out.push(DabEntry {
            sid,
            ensemble_id: hex16(field(1), line, "ensemble_id")?,
            label: field(2).to_owned(),
        });
    }
    Ok(out)
}
