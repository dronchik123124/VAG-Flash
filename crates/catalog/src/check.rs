//! Checks the schema cannot express: references between entities, duplicate
//! ids, URL shape, train patterns and family ids shared with vagflash-core.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use vagflash_core::{Build as CoreBuild, Family as CoreFamily, Prefix, pattern, template};

use crate::bundle::Content;
use crate::engine;
use crate::types::*;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    /// Entity the problem is in, such as `package example_maps`.
    pub location: String,
    pub message: String,
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.location, self.message)
    }
}

pub fn is_valid_url(url: &str) -> bool {
    let Some(rest) = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))
    else {
        return false;
    };
    let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let host = host.rsplit_once(':').map_or(host, |(h, _)| h);
    !url.chars().any(|c| c.is_whitespace() || c.is_control())
        && !host.is_empty()
        && !host.contains('@')
        && (host.contains('.') || host == "localhost")
        && host
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-')
}

struct Checker<'a> {
    content: &'a Content,
    problems: Vec<Problem>,
    sources: BTreeSet<&'a str>,
    families: BTreeSet<&'a str>,
    packages: BTreeSet<&'a str>,
    procedures: BTreeSet<&'a str>,
    issues: BTreeSet<&'a str>,
}

impl<'a> Checker<'a> {
    fn report(&mut self, location: &str, message: impl Into<String>) {
        self.problems.push(Problem {
            location: location.to_owned(),
            message: message.into(),
        });
    }

    fn unique<I: IntoIterator<Item = String>>(&mut self, what: &str, ids: I) {
        let mut seen = BTreeMap::<String, usize>::new();
        for id in ids {
            *seen.entry(id).or_default() += 1;
        }
        for (id, count) in seen {
            if count > 1 {
                self.report(&format!("{what} {id}"), format!("defined {count} times"));
            }
        }
    }

    fn url(&mut self, at: &str, url: &str) {
        if !is_valid_url(url) {
            self.report(at, format!("`{url}` is not a valid http(s) URL"));
        }
    }

    fn citations(&mut self, at: &str, citations: &[Citation]) {
        if citations.is_empty() {
            self.report(at, "has no sources");
        }
        for citation in citations {
            self.url(at, &citation.url);
            if let Some(source) = &citation.source {
                self.reference(at, "source", source, self.sources.contains(source.as_str()));
            }
        }
    }

    fn reference(&mut self, at: &str, kind: &str, id: &str, exists: bool) {
        if !exists {
            self.report(at, format!("refers to unknown {kind} `{id}`"));
        }
    }

    fn family_ref(&mut self, at: &str, id: &str) {
        self.reference(at, "family", id, self.families.contains(id));
    }

    fn train_pattern(&mut self, at: &str, value: &str) {
        if !pattern::is_valid(value) {
            self.report(at, format!("`{value}` is not a valid train pattern"));
        }
    }

    fn text(&mut self, at: &str, field: &str, text: &Text) {
        for (lang, value) in [("en", &text.en), ("uk", &text.uk)] {
            if value.trim().is_empty() {
                self.report(at, format!("{field}.{lang} is empty"));
            }
        }
    }

    fn applies_to(&mut self, at: &str, applies: &AppliesTo) {
        for family in &applies.families {
            self.family_ref(at, family);
        }
        for train in &applies.trains {
            self.train_pattern(at, train);
        }
    }

    /// Both languages must parse and use the same variables.
    fn template(&mut self, at: &str, field: &str, text: &Text) {
        match (template::variables(&text.en), template::variables(&text.uk)) {
            (Ok(en), Ok(uk)) => {
                if en != uk {
                    self.report(
                        at,
                        format!("{field}.en and {field}.uk use different variables"),
                    );
                }
            }
            (en, uk) => {
                for (lang, result) in [("en", en), ("uk", uk)] {
                    if let Err(error) = result {
                        self.report(at, format!("{field}.{lang}: {error}"));
                    }
                }
            }
        }
    }

    fn steps(&mut self, procedure: &str, steps: &'a [Step], ids: &mut BTreeSet<&'a str>) {
        for step in steps {
            let at = format!("procedure {procedure} step {}", step.id);
            if !ids.insert(step.id.as_str()) {
                self.report(&at, "step id is used twice");
            }
            self.text(&at, "text", &step.text);
            self.template(&at, "text", &step.text);
            if let Some(detail) = &step.detail {
                self.text(&at, "detail", detail);
                self.template(&at, "detail", detail);
            }
            if step.sources.is_empty() {
                self.report(&at, "has no sources");
            }
            for url in &step.sources {
                self.url(&at, url);
            }
            if let Some(when) = &step.when {
                for family in &when.families {
                    self.family_ref(&at, family);
                }
                for package in &when.packages {
                    self.reference(
                        &at,
                        "package",
                        package,
                        self.packages.contains(package.as_str()),
                    );
                }
                for train in &when.trains {
                    self.train_pattern(&at, train);
                }
            }
        }
    }

    fn run(mut self) -> Vec<Problem> {
        let c = self.content;
        self.unique("source", c.sources.iter().map(|s| s.id.clone()));
        self.unique("family", c.families.iter().map(|f| f.id.clone()));
        self.unique(
            "train",
            c.trains.iter().map(|t| t.pattern.to_ascii_uppercase()),
        );
        self.unique(
            "build",
            c.builds
                .iter()
                .map(|b| format!("{}_{}", b.train.to_ascii_uppercase(), b.code())),
        );
        self.unique("package", c.packages.iter().map(|p| p.id.clone()));
        self.unique("toolbox", c.toolboxes.iter().map(|t| t.id.clone()));
        self.unique("procedure", c.procedures.iter().map(|p| p.id.clone()));
        self.unique("note", c.notes.iter().map(|n| n.id.clone()));
        self.unique("known issue", c.known_issues.iter().map(|i| i.id.clone()));
        self.unique("glossary term", c.glossary.iter().map(|t| t.id.clone()));

        for source in &c.sources {
            self.url(&format!("source {}", source.id), &source.url);
        }

        let core_ids: BTreeSet<&str> = CoreFamily::ALL.iter().map(|f| f.id()).collect();
        for family in &c.families {
            let at = format!("family {}", family.id);
            if !core_ids.contains(family.id.as_str()) {
                self.report(&at, "is not a family id known to vagflash-core");
            }
            self.text(&at, "name", &family.name);
            for prefix in &family.prefixes {
                match Prefix::known(prefix) {
                    None => self.report(&at, format!("`{prefix}` is not a known train prefix")),
                    Some(p) if p.family().id() != family.id => self.report(
                        &at,
                        format!("prefix `{prefix}` belongs to family {}", p.family().id()),
                    ),
                    Some(_) => {}
                }
            }
            if family.sources.is_empty() && family.todo.is_some() {
                // Allowed: the todo names the missing source for the owner.
            } else {
                self.citations(&at, &family.sources);
            }
        }

        let builds: BTreeSet<String> = c
            .builds
            .iter()
            .map(|b| format!("{}_{}", b.train.to_ascii_uppercase(), b.code()))
            .collect();
        for train in &c.trains {
            let at = format!("train {}", train.pattern);
            self.train_pattern(&at, &train.pattern);
            self.family_ref(&at, &train.family);
            for build in &train.builds {
                let key = format!("{}_{build}", train.pattern.to_ascii_uppercase());
                if !builds.contains(&key) {
                    self.report(
                        &at,
                        format!("lists build {build}, which has no build entry"),
                    );
                }
            }
            self.citations(&at, &train.sources);
        }
        let graph = engine::firmware(c);
        let mut latest = BTreeSet::new();
        for build in &c.builds {
            let id = format!("{}_{}", build.train, build.code());
            let at = format!("build {id}");
            if let Some(info) = &build.firmware {
                let Ok(from) = vagflash_core::Train::parse(&id) else {
                    self.report(&at, "invalid firmware release");
                    continue;
                };
                let series = from
                    .build()
                    .and_then(vagflash_core::status::series)
                    .map(|s| format!("{s}xx"));
                if info.series != series || vagflash_core::status::check_unit(&from, None).is_err()
                {
                    self.report(&at, "inconsistent supplier, platform or series");
                }
                let branch = c
                    .trains
                    .iter()
                    .find(|t| t.pattern.eq_ignore_ascii_case(&build.train));
                if !branch.is_some_and(|t| {
                    t.builds.contains(&build.code())
                        && t.family == from.family().id()
                        && t.region.as_ref().is_some_and(|r| {
                            from.region()
                                .is_some_and(|v| v.as_str().eq_ignore_ascii_case(r))
                        })
                        && t.brand.as_ref().is_some_and(|b| {
                            from.brand()
                                .is_some_and(|v| v.as_str().eq_ignore_ascii_case(b))
                        })
                        && matches!(
                            (t.supplier, from.supplier()),
                            (
                                Some(Supplier::TechnisatPreh),
                                vagflash_core::Supplier::TechnisatPreh
                            ) | (
                                Some(Supplier::HarmanAisin),
                                vagflash_core::Supplier::HarmanAisin
                            ) | (Some(Supplier::Delphi), vagflash_core::Supplier::Delphi)
                                | (Some(Supplier::Alpine), vagflash_core::Supplier::Alpine)
                        )
                }) {
                    self.report(&at, "missing or inconsistent firmware branch");
                }
                if let Some(text) = &info.notice {
                    self.text(&at, "notice", text);
                }
                if (!info.variants.is_empty() && info.metainfo_sha256.is_none())
                    || (info.metainfo_sha256.is_some()
                        && (build.mu_version.is_none()
                            || info.conflict
                            || info.sha256 == info.metainfo_sha256))
                {
                    self.report(&at, "incomplete or ambiguous manifest evidence");
                }
                if !info.variant_manifests.is_empty()
                    && (info.variant_manifests.len() != info.variants.len()
                        || info
                            .variants
                            .iter()
                            .any(|id| !info.variant_manifests.contains_key(id))
                        || info
                            .variant_manifests
                            .values()
                            .any(|h| Some(h) == info.metainfo_sha256.as_ref()))
                {
                    self.report(
                        &at,
                        "variant manifests must cover exactly the root variants",
                    );
                }
                if info.conflict && build.verified {
                    self.report(&at, "conflicting release cannot be verified");
                }
                if info.latest
                    && (from.supplier() == vagflash_core::Supplier::Alpine
                        || info.conflict
                        || build.mu_version.is_none()
                        || !latest.insert((from.base().to_ascii_uppercase(), series)))
                {
                    self.report(&at, "ambiguous latest release");
                }
                let mut targets = BTreeSet::new();
                for edge in &info.transitions {
                    self.citations(&at, &edge.sources);
                    let key = format!("{}_{}", build.train.to_ascii_uppercase(), edge.to);
                    if !targets.insert(&edge.to)
                        || !builds.contains(&key)
                        || edge.to == build.code()
                    {
                        self.report(
                            &at,
                            format!("duplicate, self or missing transition target {key}"),
                        );
                    }
                    if edge.status == TransitionStatus::Service
                        && (info.notice.is_none()
                            || info.conflict
                            || build.mu_version.is_none()
                            || !engine::listed_build(c, &key).is_some_and(|b| {
                                b.mu_version.is_some()
                                    && b.firmware.as_ref().is_some_and(|f| !f.conflict)
                            }))
                    {
                        self.report(
                            &at,
                            "service transition needs both MU values and conditions",
                        );
                    }
                    if edge.status == TransitionStatus::Documented
                        && !vagflash_core::Train::parse(&key)
                            .is_ok_and(|to| graph.step(&from, None, &to).is_ok())
                    {
                        self.report(&at, format!("unsafe documented transition to {key}"));
                    }
                }
            }
            self.train_pattern(&at, &build.train);
            self.citations(&at, &build.sources);
        }

        for package in &c.packages {
            let at = format!("package {}", package.id);
            self.text(&at, "name", &package.name);
            // The user has to see how old maps are before a 15 GB download.
            if package.kind == PackageKind::Maps && package.release.is_none() {
                self.report(&at, "maps need a release date");
            }
            for source in &package.sources {
                self.reference(
                    &at,
                    "source",
                    &source.source,
                    self.sources.contains(source.source.as_str()),
                );
                self.url(&at, &source.url);
            }
            self.citations(&at, &package.citations);
            for train in package
                .compatible
                .trains
                .iter()
                .chain(&package.compatible.exclude_trains)
            {
                self.train_pattern(&at, train);
            }
            for requirement in &package.requires {
                if let Requirement::Package(id) = requirement {
                    self.reference(&at, "package", id, self.packages.contains(id.as_str()));
                }
            }
            if package.kind == PackageKind::Toolbox
                && package.version != "builder"
                && package.files.iter().any(|f| f.sha256.is_none())
                && package.identity.is_empty()
            {
                self.report(
                    &at,
                    "a toolbox without a checksum needs identity text that names its version",
                );
            }
            // A browser page proves only that a page exists. The congo_activator entry once
            // pointed at an unpacked folder that no download could satisfy.
            let browser_only = !package.sources.is_empty()
                && package.sources.iter().all(|s| {
                    c.sources
                        .iter()
                        .any(|cs| cs.id == s.source && cs.access == SourceAccess::Browser)
                });
            if browser_only
                && package.kind != PackageKind::Toolbox
                && ![vagflash_core::compat::IMPORT_VERSION, "builder", "local"]
                    .contains(&package.version.as_str())
                && package.files.iter().any(|f| f.sha256.is_none())
                && package.identity.is_empty()
            {
                self.report(
                    &at,
                    "a package downloaded only in the browser needs a checksum or identity text",
                );
            }
            match (package.medium.mode, package.medium.replace.is_empty()) {
                (MediumMode::Clean, true) => {
                    self.report(&at, "clean mode needs the root entries it replaces")
                }
                (MediumMode::Format, false) => {
                    self.report(&at, "replace only applies to clean mode")
                }
                _ => {}
            }
            if package.kind == PackageKind::Firmware
                && package.version != vagflash_core::compat::IMPORT_VERSION
                && CoreBuild::parse(&package.version).is_none()
            {
                self.report(
                    &at,
                    format!(
                        "firmware version `{}` is not a build such as P0480T",
                        package.version
                    ),
                );
            }
            if let Some(id) = &package.procedure {
                match c.procedures.iter().find(|p| &p.id == id) {
                    None => self.reference(&at, "procedure", id, false),
                    Some(procedure) => {
                        for (name, missing) in [
                            ("if_it_fails", procedure.if_it_fails.is_none()),
                            ("after_update", procedure.after_update.is_none()),
                        ] {
                            if missing {
                                self.report(
                                    &at,
                                    format!("procedure {id} installs it but has no {name} section"),
                                );
                            }
                        }
                    }
                }
            }
            for warning in &package.warnings {
                self.reference(
                    &at,
                    "known issue",
                    warning,
                    self.issues.contains(warning.as_str()),
                );
            }
        }

        for toolbox in &c.toolboxes {
            let at = format!("toolbox {}", toolbox.id);
            self.url(&at, &toolbox.repo);
            for family in &toolbox.families {
                self.family_ref(&at, family);
            }
            for pinned in &toolbox.pinned {
                for train in &pinned.trains {
                    self.train_pattern(&at, train);
                }
            }
            if let Some(note) = toolbox
                .install_medium
                .as_ref()
                .and_then(|m| m.note.as_ref())
            {
                self.text(&at, "install_medium.note", note);
            }
            for doc in &toolbox.docs {
                self.url(&at, doc);
            }
            self.citations(&at, &toolbox.sources);
        }

        for procedure in &c.procedures {
            let at = format!("procedure {}", procedure.id);
            self.text(&at, "title", &procedure.title);
            self.applies_to(&at, &procedure.applies_to);
            self.citations(&at, &procedure.sources);
            let mut step_ids = BTreeSet::new();
            self.steps(&procedure.id, &procedure.steps, &mut step_ids);
            for id in &procedure.before {
                if *id == procedure.id {
                    self.report(&at, "before refers to the procedure itself");
                } else {
                    self.reference(&at, "procedure", id, self.procedures.contains(id.as_str()));
                }
            }
            if procedure.goal.is_some() && !procedure.expert_only {
                self.report(&at, "a procedure with a goal must be expert_only");
            }
            if before_cycle(c, &procedure.id) {
                self.report(&at, "before forms a cycle");
            }
            for (name, section) in [
                ("if_it_fails", &procedure.if_it_fails),
                ("after_update", &procedure.after_update),
            ] {
                match section {
                    Some(Section::Procedure(id)) if *id == procedure.id => {
                        self.report(&at, format!("{name} refers to the procedure itself"));
                    }
                    Some(Section::Procedure(id)) => {
                        self.reference(&at, "procedure", id, self.procedures.contains(id.as_str()));
                    }
                    Some(Section::Steps(steps)) => {
                        self.steps(&procedure.id, steps, &mut step_ids);
                    }
                    None => {}
                }
            }
        }

        for note in &c.notes {
            let at = format!("note {}", note.id);
            self.applies_to(&at, &note.applies_to);
            for point in &note.points {
                self.text(&at, "point", &point.text);
                self.url(&at, &point.source);
            }
        }

        for issue in &c.known_issues {
            let at = format!("known issue {}", issue.id);
            self.applies_to(&at, &issue.applies_to);
            self.text(&at, "symptom", &issue.symptom);
            self.text(&at, "cause", &issue.cause);
            self.text(&at, "fix", &issue.fix);
            self.citations(&at, &issue.sources);
        }

        let mut dated = BTreeSet::new();
        for release in &c.map_releases {
            let at = format!("map release {}", release.version);
            for train in &release.trains {
                self.train_pattern(&at, train);
                if !dated.insert((train.to_ascii_uppercase(), &release.version)) {
                    self.report(&at, format!("is dated twice for {train}"));
                }
            }
            self.citations(&at, &release.sources);
        }
        for term in &c.glossary {
            let at = format!("glossary term {}", term.id);
            self.text(&at, "term", &term.term);
            self.text(&at, "text", &term.text);
            if let Some(id) = &term.guide {
                self.reference(
                    &at,
                    "procedure",
                    id,
                    c.procedures.iter().any(|p| &p.id == id),
                );
            }
        }

        let mut skins = BTreeSet::new();
        for skin in &c.skins {
            let at = format!("skin {}", skin.id);
            if !skins.insert(&skin.id) {
                self.report(&at, "is listed twice".to_owned());
            }
            self.text(&at, "name", &skin.name);
            self.text(&at, "summary", &skin.summary);
            if let Some(note) = &skin.note {
                self.text(&at, "note", note);
            }
            for train in &skin.trains {
                self.train_pattern(&at, train);
            }
            if skin.state == SkinState::Ready && skin.builds.is_empty() {
                self.report(&at, "is ready but names no firmware release".to_owned());
            }
            self.url(&at, &skin.page);
            self.citations(&at, &skin.sources);
        }

        if let Err(error) = engine::engine_catalog(c) {
            self.report("catalog", error.to_string());
        }

        self.problems
    }
}

/// True when following `before` from `start` leads back to it.
fn before_cycle(content: &Content, start: &str) -> bool {
    let mut stack: Vec<&str> = vec![start];
    let mut seen = BTreeSet::new();
    while let Some(id) = stack.pop() {
        let Some(procedure) = content.procedures.iter().find(|p| p.id == id) else {
            continue;
        };
        for next in &procedure.before {
            if next == start && next != id {
                return true;
            }
            if seen.insert(next.as_str()) {
                stack.push(next);
            }
        }
    }
    false
}

pub fn check(content: &Content) -> Vec<Problem> {
    Checker {
        content,
        problems: Vec::new(),
        sources: content.sources.iter().map(|s| s.id.as_str()).collect(),
        families: content.families.iter().map(|f| f.id.as_str()).collect(),
        packages: content.packages.iter().map(|p| p.id.as_str()).collect(),
        procedures: content.procedures.iter().map(|p| p.id.as_str()).collect(),
        issues: content.known_issues.iter().map(|i| i.id.as_str()).collect(),
    }
    .run()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn date() -> Date {
        Date::parse("2026-11-30").unwrap()
    }

    fn cite(source: Option<&str>) -> Vec<Citation> {
        vec![Citation {
            source: source.map(str::to_owned),
            url: "https://example.org/page".into(),
        }]
    }

    fn text(en: &str, uk: &str) -> Text {
        Text {
            en: en.into(),
            uk: uk.into(),
        }
    }

    fn base() -> Content {
        Content {
            sources: vec![Source {
                id: "example".into(),
                name: "Example".into(),
                url: "https://example.org".into(),
                kind: SourceKind::Community,
                access: SourceAccess::LinkOnly,
                status: SourceStatus::Up,
                checked: date(),
                robots_allowed: true,
                notes: None,
            }],
            families: vec![Family {
                id: "mib2_high".into(),
                name: text("MIB2 High", "MIB2 High"),
                prefixes: vec!["MHI2".into(), "MHI2Q".into()],
                suppliers: vec![Supplier::HarmanAisin],
                supported: false,
                media: None,
                sources: cite(Some("example")),
                checked: date(),
                todo: None,
            }],
            trains: vec![TrainInfo {
                supplier: None,
                pattern: "MHI2_ER_XXX00".into(),
                family: "mib2_high".into(),
                region: None,
                brand: None,
                builds: vec!["P0001".into()],
                sources: cite(None),
                checked: date(),
                todo: None,
            }],
            builds: vec![Build {
                train: "MHI2_ER_XXX00".into(),
                kind: BuildKind::P,
                number: "0001".into(),
                mu_version: None,
                firmware: None,
                software_part_number: None,
                released: None,
                sources: cite(None),
                checked: date(),
                verified: false,
                todo: None,
            }],
            ..Content::default()
        }
    }

    fn messages(content: &Content) -> Vec<String> {
        check(content).iter().map(ToString::to_string).collect()
    }

    #[test]
    fn transition_evidence_must_be_consistent() {
        let mut c = base();
        c.trains[0].region = Some("ER".into());
        c.trains[0].brand = Some("XXX00".into());
        c.trains[0].supplier = Some(Supplier::HarmanAisin);
        c.trains[0].builds.push("P0002".into());
        c.builds[0].firmware = Some(FirmwareInfo::default());
        c.builds[0].mu_version = Some("MU0111".into());
        let mut next = c.builds[0].clone();
        next.number = "0002".into();
        next.mu_version = Some("MU0222".into());
        c.builds.push(next);
        let edge = Transition {
            to: "P0002".into(),
            status: TransitionStatus::Documented,
            sources: cite(None),
            checked: date(),
            reason: "Example".into(),
        };
        c.builds[0]
            .firmware
            .as_mut()
            .unwrap()
            .transitions
            .push(edge.clone());
        assert!(messages(&c).is_empty());
        let mut service = c.clone();
        service.builds[0].firmware.as_mut().unwrap().transitions[0].status =
            TransitionStatus::Service;
        assert!(messages(&service).iter().any(|m| m.contains("conditions")));
        service.builds[0].firmware.as_mut().unwrap().notice = Some(text("Example", "Example"));
        assert!(messages(&service).is_empty());
        service.builds[1].mu_version = None;
        assert!(messages(&service).iter().any(|m| m.contains("both MU")));
        let mut partial = c.clone();
        partial.builds[0]
            .firmware
            .as_mut()
            .unwrap()
            .variants
            .push("12345".into());
        assert!(
            messages(&partial)
                .iter()
                .any(|m| m.contains("manifest evidence"))
        );
        for mu in [None, Some("MU0111"), Some("MU0001")] {
            let mut bad = c.clone();
            bad.builds[1].mu_version = mu.map(str::to_owned);
            assert!(
                messages(&bad)
                    .iter()
                    .any(|e| e.contains("unsafe documented"))
            );
        }
        let mut bad = c.clone();
        bad.builds[1].firmware.as_mut().unwrap().conflict = true;
        assert!(!messages(&bad).is_empty());
        let mut bad = c.clone();
        bad.builds[0]
            .firmware
            .as_mut()
            .unwrap()
            .transitions
            .push(Transition {
                status: TransitionStatus::Blocked,
                ..edge
            });
        assert!(messages(&bad).iter().any(|e| e.contains("duplicate")));
        let mut bad = c.clone();
        bad.builds[0].firmware.as_mut().unwrap().transitions[0].to = "P9999".into();
        assert!(!messages(&bad).is_empty());
        c.trains[0].supplier = Some(Supplier::TechnisatPreh);
        assert!(!messages(&c).is_empty());
    }

    #[test]
    fn base_is_clean() {
        assert_eq!(messages(&base()), Vec::<String>::new());
    }

    #[test]
    fn duplicate_ids() {
        let mut c = base();
        c.sources.push(c.sources[0].clone());
        assert_eq!(messages(&c), ["source example: defined 2 times"]);
    }

    #[test]
    fn missing_references() {
        let mut c = base();
        c.trains[0].family = "mib9".into();
        c.families[0].sources = cite(Some("nowhere"));
        c.trains[0].builds.push("P0002".into());
        let m = messages(&c);
        assert!(
            m.contains(&"train MHI2_ER_XXX00: refers to unknown family `mib9`".to_owned()),
            "{m:?}"
        );
        assert!(m.contains(&"family mib2_high: refers to unknown source `nowhere`".to_owned()));
        assert!(m.contains(
            &"train MHI2_ER_XXX00: lists build P0002, which has no build entry".to_owned()
        ));
    }

    #[test]
    fn family_ids_and_prefixes_follow_core() {
        let mut c = base();
        c.families[0].prefixes.push("MST2".into());
        c.families[0].prefixes.push("ZZZ9".into());
        let m = messages(&c);
        assert!(
            m.iter()
                .any(|m| m.contains("prefix `MST2` belongs to family mib2_standard"))
        );
        assert!(
            m.iter()
                .any(|m| m.contains("`ZZZ9` is not a known train prefix"))
        );
        c.families[0].id = "mib9_high".into();
        assert!(
            messages(&c)
                .iter()
                .any(|m| m.contains("not a family id known to vagflash-core"))
        );
    }

    #[test]
    fn urls() {
        for good in [
            "https://example.org",
            "http://localhost:8080/x",
            "https://a.b/c?d=e#f",
        ] {
            assert!(is_valid_url(good), "{good}");
        }
        for bad in [
            "ftp://example.org",
            "https://",
            "https://exa mple.org",
            "example.org",
            "https://user@example.org",
            "https://nodot/x",
        ] {
            assert!(!is_valid_url(bad), "{bad}");
        }
        let mut c = base();
        c.sources[0].url = "example.org".into();
        assert_eq!(
            messages(&c),
            ["source example: `example.org` is not a valid http(s) URL"]
        );
    }

    #[test]
    fn empty_translation() {
        let mut c = base();
        c.families[0].name.uk = "  ".into();
        assert_eq!(messages(&c), ["family mib2_high: name.uk is empty"]);
    }

    #[test]
    fn bad_train_pattern() {
        let mut c = base();
        c.builds[0].train = "MHI2 ER".into();
        assert!(
            messages(&c)
                .iter()
                .any(|m| m.contains("is not a valid train pattern"))
        );
    }

    #[test]
    fn duplicate_step_ids_and_unknown_package() {
        let step = Step {
            id: "one".into(),
            kind: StepType::Check,
            text: text("Check.", "Перевірте."),
            detail: None,
            menu: vec![],
            duration: None,
            image: None,
            when: Some(StepCondition {
                packages: vec!["missing".into()],
                ..StepCondition::default()
            }),
            sources: vec!["https://example.org/a".into()],
        };
        let mut c = base();
        c.procedures.push(Procedure {
            id: "find-train/generic".into(),
            title: text("Title", "Назва"),
            applies_to: AppliesTo::default(),
            goal: None,
            expert_only: false,
            before: vec![],
            steps: vec![step.clone(), step],
            if_it_fails: None,
            after_update: None,
            shares_drive_with: vec![],
            sources: cite(None),
            checked: date(),
            verified: false,
            todo: None,
        });
        let m = messages(&c);
        assert!(
            m.iter().any(|m| m.ends_with("step id is used twice")),
            "{m:?}"
        );
        assert!(
            m.iter()
                .any(|m| m.ends_with("refers to unknown package `missing`"))
        );
    }

    #[test]
    fn before_references_cycles_and_goals() {
        let mut c = base();
        let mut a = procedure("a", vec![step("s", "x", "x")]);
        a.before = vec!["b".into(), "missing".into()];
        let mut b = procedure("b", vec![step("s", "x", "x")]);
        b.before = vec!["a".into()];
        let mut own = procedure("own", vec![step("s", "x", "x")]);
        own.before = vec!["own".into()];
        let mut goal = procedure("goal", vec![step("s", "x", "x")]);
        goal.goal = Some(ProcedureGoal::RegionConversion);
        c.procedures.extend([a, b, own, goal]);
        let m = messages(&c);
        for expected in [
            "procedure a: refers to unknown procedure `missing`",
            "procedure a: before forms a cycle",
            "procedure b: before forms a cycle",
            "procedure own: before refers to the procedure itself",
            "procedure goal: a procedure with a goal must be expert_only",
        ] {
            assert!(m.iter().any(|m| m == expected), "{expected}: {m:?}");
        }
    }

    fn step(id: &str, en: &str, uk: &str) -> Step {
        Step {
            id: id.into(),
            kind: StepType::CarAction,
            text: text(en, uk),
            detail: None,
            menu: vec![],
            duration: None,
            image: None,
            when: None,
            sources: vec!["https://example.org/a".into()],
        }
    }

    fn procedure(id: &str, steps: Vec<Step>) -> Procedure {
        Procedure {
            id: id.into(),
            title: text("Title", "Назва"),
            applies_to: AppliesTo::default(),
            goal: None,
            expert_only: false,
            before: vec![],
            steps,
            if_it_fails: None,
            after_update: None,
            shares_drive_with: vec![],
            sources: cite(None),
            checked: date(),
            verified: false,
            todo: None,
        }
    }

    fn package(kind: PackageKind, version: &str, procedure: Option<&str>) -> Package {
        Package {
            id: "pkg".into(),
            kind,
            name: text("Package", "Пакет"),
            version: version.into(),
            files: vec![PackageFile {
                name: "pkg.zip".into(),
                size: None,
                sha256: None,
                unpack_root: None,
                download_name: None,
            }],
            sources: vec![PackageSource {
                source: "example".into(),
                url: "https://example.org/pkg".into(),
            }],
            compatible: Compatibility {
                trains: vec!["MHI2_*".into()],
                mu: vec![],
                hardware: vec![],
                exclude_trains: vec![],
                exclude_hardware: vec![],
                hardware_versions: vec![],
            },
            requires: vec![],
            medium: Medium {
                role: MediumRole::Firmware,
                filesystem: Filesystem::Fat32,
                min_size: None,
                max_size: None,
                cluster_size: None,
                mode: MediumMode::Format,
                replace: vec![],
            },
            procedure: procedure.map(str::to_owned),
            expert_only: false,
            warnings: vec![],
            expect: vec![],
            identity: vec![],
            logo_pack: None,
            release: Some(ReleaseInfo {
                published: Month::parse("2026-06").unwrap(),
                label: None,
                data: None,
                newest: true,
            }),
            verified: false,
            citations: cite(None),
            checked: date(),
            todo: None,
        }
    }

    #[test]
    fn template_variables() {
        let mut c = base();
        c.procedures.push(procedure(
            "install",
            vec![
                step(
                    "ok",
                    "Insert {firmware_label}.",
                    "Вставте {firmware_label}.",
                ),
                step("unknown", "Train {trian}.", "Потяг {trian}."),
                step("differ", "Build {target_build}.", "Збірка."),
                step("brace", "Open {train", "Відкрийте {train}"),
            ],
        ));
        let m = messages(&c);
        assert_eq!(
            m,
            [
                "procedure install step unknown: text.en: unknown variable `trian`",
                "procedure install step unknown: text.uk: unknown variable `trian`",
                "procedure install step differ: text.en and text.uk use different variables",
                "procedure install step brace: text.en: `{` at byte 5 is not closed",
            ]
        );
    }

    #[test]
    fn sections() {
        let mut c = base();
        let mut install = procedure("install", vec![step("one", "One.", "Один.")]);
        install.if_it_fails = Some(Section::Procedure("recovery".into()));
        install.after_update = Some(Section::Steps(vec![step("one", "Again.", "Знову.")]));
        c.procedures.push(install.clone());
        let m = messages(&c);
        assert!(
            m.contains(&"procedure install: refers to unknown procedure `recovery`".to_owned()),
            "{m:?}"
        );
        assert!(m.contains(&"procedure install step one: step id is used twice".to_owned()));

        install.if_it_fails = Some(Section::Procedure("install".into()));
        install.after_update = Some(Section::Steps(vec![step("two", "Two.", "Два.")]));
        c.procedures = vec![install];
        assert_eq!(
            messages(&c),
            ["procedure install: if_it_fails refers to the procedure itself"]
        );
    }

    #[test]
    fn install_procedures_need_both_sections() {
        let mut c = base();
        c.procedures
            .push(procedure("install", vec![step("one", "One.", "Один.")]));
        c.packages
            .push(package(PackageKind::Firmware, "P0001", Some("install")));
        assert_eq!(
            messages(&c),
            [
                "package pkg: procedure install installs it but has no if_it_fails section",
                "package pkg: procedure install installs it but has no after_update section",
            ]
        );
        c.procedures[0].if_it_fails = Some(Section::Steps(vec![step("f", "F.", "Ф.")]));
        c.procedures[0].after_update = Some(Section::Steps(vec![step("a", "A.", "А.")]));
        assert_eq!(messages(&c), Vec::<String>::new());
    }

    #[test]
    fn browser_only_packages_need_a_checksum_or_identity() {
        let mut c = base();
        c.sources[0].access = SourceAccess::Browser;
        c.packages
            .push(package(PackageKind::Activation, "activator", None));
        assert_eq!(
            messages(&c),
            [
                "package pkg: a package downloaded only in the browser needs a checksum or identity text"
            ]
        );
        c.packages[0].files[0].sha256 = Some("0".repeat(64));
        assert_eq!(messages(&c), Vec::<String>::new());

        c.packages[0].files[0].sha256 = None;
        for version in ["import", "builder", "local"] {
            c.packages[0].version = version.into();
            assert_eq!(messages(&c), Vec::<String>::new(), "{version}");
        }
        c.packages[0].version = "activator".into();
        c.sources[0].access = SourceAccess::LinkOnly;
        assert_eq!(messages(&c), Vec::<String>::new());
    }

    #[test]
    fn maps_state_how_old_they_are() {
        let mut c = base();
        c.packages.push(package(PackageKind::Maps, "2710", None));
        assert!(messages(&c).is_empty(), "{:?}", messages(&c));
        c.packages[0].release = None;
        assert_eq!(messages(&c), ["package pkg: maps need a release date"]);
    }

    #[test]
    fn a_map_version_is_dated_once_per_train() {
        let mut c = base();
        let release = MapRelease {
            trains: vec!["MST2_EU_*".into()],
            version: "2710".into(),
            published: Month::parse("2026-06").unwrap(),
            label: None,
            sources: vec![Citation {
                source: None,
                url: "https://example.org".into(),
            }],
            checked: date(),
        };
        c.map_releases = vec![release.clone(), release];
        assert_eq!(
            messages(&c),
            ["map release 2710: is dated twice for MST2_EU_*"]
        );
    }

    #[test]
    fn firmware_version_is_a_build() {
        let mut c = base();
        c.packages
            .push(package(PackageKind::Firmware, "3301", None));
        assert_eq!(
            messages(&c),
            ["package pkg: firmware version `3301` is not a build such as P0480T"]
        );
        c.packages[0].kind = PackageKind::Maps;
        assert_eq!(messages(&c), Vec::<String>::new());
    }

    #[test]
    fn engine_conversion_errors_are_reported() {
        let mut c = base();
        let mut p = package(PackageKind::Maps, "1", None);
        p.compatible.mu.push(MuRange {
            min: Some("MU13".into()),
            max: None,
        });
        c.packages.push(p);
        assert_eq!(
            messages(&c),
            ["catalog: package pkg: `MU13` is not an MU version"]
        );
    }
}
