//! The order in which a package's download locations are tried.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use vagflash_catalog::types::{Package, Source, SourceAccess, SourceStatus};

/// Failures older than this no longer push a source down.
pub const FAILURE_WINDOW_SECS: u64 = 7 * 24 * 60 * 60;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    pub source: String,
    pub url: String,
    /// `None` when the package names a source the catalog does not have.
    pub status: Option<SourceStatus>,
    pub access: SourceAccess,
    pub recent_failures: usize,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SourceOrder {
    /// `access: auto` sources, fetched by the downloader.
    pub fetch: Vec<Candidate>,
    /// `access: browser` sources, opened for browser-assisted import.
    pub browser: Vec<Candidate>,
    /// `access: link_only` sources: shown as links, never fetched.
    pub links: Vec<Candidate>,
}

impl SourceOrder {
    /// Every candidate that can produce the file, best first.
    pub fn attempts(&self) -> impl Iterator<Item = &Candidate> {
        let mut all: Vec<&Candidate> = self.fetch.iter().chain(&self.browser).collect();
        all.sort_by_key(|c| (status_rank(c.status), c.recent_failures));
        all.into_iter()
    }
}

/// Local record of failed downloads per source, in Unix seconds.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FailureLog {
    failures: BTreeMap<String, Vec<u64>>,
}

impl FailureLog {
    pub fn record(&mut self, source: &str, at: u64) {
        self.failures.entry(source.to_owned()).or_default().push(at);
    }

    pub fn recent(&self, source: &str, now: u64) -> usize {
        self.failures.get(source).map_or(0, |times| {
            times
                .iter()
                .filter(|t| now.saturating_sub(**t) <= FAILURE_WINDOW_SECS)
                .count()
        })
    }

    /// Drops failures outside the window so the log does not grow forever.
    pub fn prune(&mut self, now: u64) {
        for times in self.failures.values_mut() {
            times.retain(|t| now.saturating_sub(*t) <= FAILURE_WINDOW_SECS);
        }
        self.failures.retain(|_, times| !times.is_empty());
    }
}

// `stale` and `unchecked` sources may still work, so they go before `down`.
fn status_rank(status: Option<SourceStatus>) -> u8 {
    match status {
        Some(SourceStatus::Up) => 0,
        Some(SourceStatus::Limited) => 1,
        Some(SourceStatus::Unchecked) => 2,
        Some(SourceStatus::Stale) => 3,
        Some(SourceStatus::Down) => 4,
        None => 5,
    }
}

/// Orders by catalog status, then by recent local failures. Ties keep the
/// package's own order, which the catalog defines as the order to try.
pub fn order_sources(
    package: &Package,
    sources: &[Source],
    failures: &FailureLog,
    now: u64,
) -> SourceOrder {
    let mut candidates: Vec<Candidate> = package
        .sources
        .iter()
        .map(|ps| {
            let source = sources.iter().find(|s| s.id == ps.source);
            Candidate {
                source: ps.source.clone(),
                url: ps.url.clone(),
                status: source.map(|s| s.status),
                // Unknown sources are never fetched automatically.
                access: source.map_or(SourceAccess::LinkOnly, |s| s.access),
                recent_failures: failures.recent(&ps.source, now),
            }
        })
        .collect();
    candidates.sort_by_key(|c| (status_rank(c.status), c.recent_failures));
    let mut order = SourceOrder::default();
    for c in candidates {
        match c.access {
            SourceAccess::Auto => order.fetch.push(c),
            SourceAccess::Browser => order.browser.push(c),
            SourceAccess::LinkOnly => order.links.push(c),
        }
    }
    order
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: u64 = 1_800_000_000;
    const DAY: u64 = 24 * 60 * 60;

    fn source(id: &str, access: &str, status: &str) -> Source {
        serde_json::from_value(serde_json::json!({
            "id": id,
            "name": id,
            "url": format!("https://{id}.example"),
            "kind": "archive",
            "access": access,
            "status": status,
            "checked": "2026-12-05",
            "robots_allowed": true,
        }))
        .unwrap()
    }

    fn package(sources: &[&str]) -> Package {
        let sources: Vec<_> = sources
            .iter()
            .map(|s| serde_json::json!({ "source": s, "url": format!("https://{s}.example/file") }))
            .collect();
        serde_json::from_value(serde_json::json!({
            "id": "pkg",
            "kind": "maps",
            "name": { "en": "Maps", "uk": "Карти" },
            "version": "1",
            "files": [{ "name": "maps.7z" }],
            "sources": sources,
            "compatible": { "trains": ["MHI2_ER_*"] },
            "medium": { "role": "maps", "filesystem": "fat32", "mode": "format" },
            "citations": [{ "url": "https://example.org" }],
            "checked": "2026-12-05",
        }))
        .unwrap()
    }

    fn ids(list: &[Candidate]) -> Vec<&str> {
        list.iter().map(|c| c.source.as_str()).collect()
    }

    #[test]
    fn status_order_up_limited_down() {
        let catalog = [
            source("down", "auto", "down"),
            source("limited", "auto", "limited"),
            source("up", "auto", "up"),
            source("stale", "auto", "stale"),
            source("unchecked", "auto", "unchecked"),
        ];
        let pkg = package(&["down", "limited", "stale", "up", "unchecked"]);
        let order = order_sources(&pkg, &catalog, &FailureLog::default(), NOW);
        assert_eq!(
            ids(&order.fetch),
            ["up", "limited", "unchecked", "stale", "down"]
        );
    }

    #[test]
    fn recent_failures_break_ties_within_a_status() {
        let catalog = [
            source("a", "auto", "up"),
            source("b", "auto", "up"),
            source("c", "auto", "limited"),
        ];
        let mut log = FailureLog::default();
        log.record("a", NOW - DAY);
        log.record("a", NOW - 2 * DAY);
        log.record("c", NOW - 3 * DAY);
        let order = order_sources(&package(&["a", "b", "c"]), &catalog, &log, NOW);
        assert_eq!(ids(&order.fetch), ["b", "a", "c"]);
        assert_eq!(order.fetch[1].recent_failures, 2);
    }

    #[test]
    fn failures_never_beat_status() {
        let catalog = [source("up", "auto", "up"), source("down", "auto", "down")];
        let mut log = FailureLog::default();
        for i in 0..10 {
            log.record("up", NOW - i);
        }
        let order = order_sources(&package(&["down", "up"]), &catalog, &log, NOW);
        assert_eq!(ids(&order.fetch), ["up", "down"]);
    }

    #[test]
    fn old_failures_are_ignored_and_pruned() {
        let catalog = [source("a", "auto", "up"), source("b", "auto", "up")];
        let mut log = FailureLog::default();
        log.record("a", NOW - 8 * DAY);
        let order = order_sources(&package(&["a", "b"]), &catalog, &log, NOW);
        assert_eq!(ids(&order.fetch), ["a", "b"]);
        log.prune(NOW);
        assert_eq!(log, FailureLog::default());
    }

    #[test]
    fn ties_keep_package_order() {
        let catalog = [
            source("x", "auto", "up"),
            source("y", "auto", "up"),
            source("z", "auto", "up"),
        ];
        let order = order_sources(
            &package(&["z", "x", "y"]),
            &catalog,
            &FailureLog::default(),
            NOW,
        );
        assert_eq!(ids(&order.fetch), ["z", "x", "y"]);
    }

    #[test]
    fn split_by_access() {
        let catalog = [
            source("vault", "browser", "limited"),
            source("github", "auto", "up"),
            source("helper", "link_only", "up"),
            source("mirror", "auto", "down"),
        ];
        let pkg = package(&["helper", "vault", "mirror", "github", "missing"]);
        let order = order_sources(&pkg, &catalog, &FailureLog::default(), NOW);
        assert_eq!(ids(&order.fetch), ["github", "mirror"]);
        assert_eq!(ids(&order.browser), ["vault"]);
        assert_eq!(ids(&order.links), ["helper", "missing"]);
        assert_eq!(order.links[1].status, None);
        let attempts: Vec<_> = order.attempts().map(|c| c.source.as_str()).collect();
        assert_eq!(attempts, ["github", "vault", "mirror"]);
    }

    #[test]
    fn failure_log_round_trips() {
        let mut log = FailureLog::default();
        log.record("a", 5);
        let json = serde_json::to_string(&log).unwrap();
        assert_eq!(serde_json::from_str::<FailureLog>(&json).unwrap(), log);
    }
}
