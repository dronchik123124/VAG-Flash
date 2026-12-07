use std::collections::{BTreeMap, BTreeSet};

pub const FM_MIN_KHZ: u32 = 87_500;
pub const FM_MAX_KHZ: u32 = 108_000;

/// Country nibble of a Ukrainian DAB service id (ECC E4), see `docs/SOURCES.md`.
const DAB_UA_COUNTRY: u32 = 0x6;

/// One FM transmitter as reported by a data source.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Transmitter {
    /// RDS programme identification. `None` or 0 means the transmitter has no usable PI.
    pub pi: Option<u16>,
    pub frequency_khz: u32,
    pub ps: String,
}

/// One DAB service as reported by a data source.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DabEntry {
    pub sid: u32,
    pub ensemble_id: u16,
    pub label: String,
}

/// A station, told apart from the others by PI and name. PI codes are reused
/// across Ukraine, so the PI alone does not identify a station.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FmStation {
    pub pi: u16,
    pub name: String,
    pub frequencies_khz: Vec<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DabService {
    pub sid: u16,
    pub ensemble_id: u16,
    pub name: String,
}

/// Two names reported for the same PI on the same frequency. The unit matches on
/// PI and frequency only, so neither can be trusted and both are left out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Conflict {
    pub pi: u16,
    pub frequency_khz: u32,
    pub names: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TableReport {
    pub no_pi: usize,
    pub no_name: usize,
    /// PI codes starting with hex 7, used by Russian broadcasters in occupied territories.
    pub filtered_7xxx: usize,
    pub out_of_band: usize,
    pub conflicts: Vec<Conflict>,
    /// PI values shared by more than one station.
    pub reused_pi: usize,
    pub duplicates: usize,
    pub dab_foreign: usize,
    pub dab_conflicts: Vec<(u16, u16)>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StationTable {
    pub fm: Vec<FmStation>,
    pub dab: Vec<DabService>,
    pub report: TableReport,
}

/// Trimmed, whitespace collapsed, upper case: the form names are compared in.
pub fn name_key(name: &str) -> String {
    name.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_uppercase()
}

fn display_name(name: &str) -> String {
    name.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub fn is_russian_pi(pi: u16) -> bool {
    pi >> 12 == 0x7
}

impl StationTable {
    pub fn build(transmitters: &[Transmitter], dab: &[DabEntry]) -> Self {
        let mut report = TableReport::default();

        // (pi, frequency) -> name key -> (count, spellings in input order)
        let mut slots: BTreeMap<(u16, u32), BTreeMap<String, Vec<String>>> = BTreeMap::new();
        for t in transmitters {
            let Some(pi) = t.pi.filter(|p| *p != 0 && *p != 0xFFFF) else {
                report.no_pi += 1;
                continue;
            };
            if is_russian_pi(pi) {
                report.filtered_7xxx += 1;
                continue;
            }
            if !(FM_MIN_KHZ..=FM_MAX_KHZ).contains(&t.frequency_khz) {
                report.out_of_band += 1;
                continue;
            }
            let key = name_key(&t.ps);
            if key.is_empty() {
                report.no_name += 1;
                continue;
            }
            slots
                .entry((pi, t.frequency_khz))
                .or_default()
                .entry(key)
                .or_default()
                .push(display_name(&t.ps));
        }

        // (pi, name key) -> display name and frequencies
        let mut stations: BTreeMap<(u16, String), (String, BTreeSet<u32>)> = BTreeMap::new();
        for ((pi, frequency), names) in slots {
            if names.len() > 1 {
                report.conflicts.push(Conflict {
                    pi,
                    frequency_khz: frequency,
                    names: names.values().map(|s| s[0].clone()).collect(),
                });
                continue;
            }
            let Some((key, spellings)) = names.into_iter().next() else {
                continue;
            };
            report.duplicates += spellings.len() - 1;
            let entry = stations
                .entry((pi, key))
                .or_insert_with(|| (most_common(&spellings), BTreeSet::new()));
            entry.1.insert(frequency);
        }

        let mut per_pi: BTreeMap<u16, usize> = BTreeMap::new();
        let mut fm = Vec::with_capacity(stations.len());
        for ((pi, _), (name, frequencies)) in stations {
            *per_pi.entry(pi).or_default() += 1;
            fm.push(FmStation {
                pi,
                name,
                frequencies_khz: frequencies.into_iter().collect(),
            });
        }
        report.reused_pi = per_pi.values().filter(|n| **n > 1).count();

        let dab = build_dab(dab, &mut report);
        Self { fm, dab, report }
    }

    /// The station that owns `pi` on `frequency_khz`. A given `name` must match too,
    /// which tells a reused PI apart from the station the caller means.
    pub fn find_fm(&self, pi: u16, frequency_khz: u32, name: Option<&str>) -> Option<&FmStation> {
        let wanted = name.map(name_key);
        self.fm.iter().find(|s| {
            s.pi == pi
                && s.frequencies_khz.contains(&frequency_khz)
                && wanted.as_ref().is_none_or(|w| *w == name_key(&s.name))
        })
    }

    pub fn find_dab(&self, sid: u16) -> Option<&DabService> {
        self.dab.iter().find(|s| s.sid == sid)
    }
}

fn most_common(spellings: &[String]) -> String {
    let mut counts: Vec<(&String, usize)> = Vec::new();
    for s in spellings {
        match counts.iter_mut().find(|(c, _)| *c == s) {
            Some((_, n)) => *n += 1,
            None => counts.push((s, 1)),
        }
    }
    // max_by_key keeps the last maximum; reverse so the first spelling wins a tie.
    counts
        .into_iter()
        .rev()
        .max_by_key(|(_, n)| *n)
        .map(|(s, _)| s.clone())
        .unwrap_or_default()
}

fn build_dab(entries: &[DabEntry], report: &mut TableReport) -> Vec<DabService> {
    let mut seen: BTreeMap<(u16, u16), BTreeSet<String>> = BTreeMap::new();
    let mut labels: BTreeMap<(u16, u16), String> = BTreeMap::new();
    for e in entries {
        // 32-bit ids carry the ECC in the top byte and belong to data services.
        let Ok(sid) = u16::try_from(e.sid) else {
            report.dab_foreign += 1;
            continue;
        };
        if u32::from(sid >> 12) != DAB_UA_COUNTRY {
            report.dab_foreign += 1;
            continue;
        }
        let key = (sid, e.ensemble_id);
        let name = display_name(&e.label);
        seen.entry(key).or_default().insert(name_key(&name));
        labels.entry(key).or_insert(name);
    }
    let mut out = Vec::new();
    for ((sid, ensemble_id), names) in seen {
        if names.len() > 1 {
            report.dab_conflicts.push((sid, ensemble_id));
            continue;
        }
        if labels[&(sid, ensemble_id)].is_empty() {
            report.no_name += 1;
            continue;
        }
        out.push(DabService {
            sid,
            ensemble_id,
            name: labels[&(sid, ensemble_id)].clone(),
        });
    }
    out
}
