//! Which drives a recipe needs: files grouped by medium role, with size,
//! filesystem, cluster size, format or clean, and volume label.

use serde::{Deserialize, Serialize};

use crate::compat::{
    Filesystem, MediumMode, MediumRole, PackageKind, Procedure, Recipe, RecipePackage,
};

/// Used when the catalog gives no cluster size for a formatted FAT32 drive.
pub const DEFAULT_CLUSTER_SIZE: u32 = 32 * 1024;

/// FAT volume labels hold at most 11 characters.
const LABEL_MAX: usize = 11;

pub fn role_label(role: MediumRole) -> &'static str {
    match role {
        MediumRole::Toolbox => "VAGFIX_TB",
        MediumRole::Firmware => "VAGFIX_FW",
        MediumRole::Maps => "VAGFIX_MAP",
        MediumRole::Extras => "VAGFIX_EXT",
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DriveFile {
    pub package: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlannedDrive {
    /// The first role is the one the label is named after.
    pub roles: Vec<MediumRole>,
    /// Set for formatted drives; a cleaned drive keeps its own label.
    pub label: Option<String>,
    pub filesystem: Filesystem,
    pub mode: MediumMode,
    /// For a formatted FAT32 drive, the cluster size to format with; for a
    /// cleaned drive, the cluster size the existing card must have, if any.
    pub cluster_size: Option<u32>,
    /// Package ids in install order.
    pub packages: Vec<String>,
    pub files: Vec<DriveFile>,
    /// Bytes: the sum of the file sizes the catalog states.
    pub content_size: u64,
    /// Bytes: content plus 10 %, or the largest minimum size the packages
    /// ask for, whichever is larger.
    pub required_size: u64,
    /// False when the catalog has no size for at least one file, so the
    /// required size is a lower bound.
    pub sizes_complete: bool,
    /// Bytes: the smallest `max_size` of the packages, if any states one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_size: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct MediaPlan {
    pub drives: Vec<PlannedDrive>,
}

struct Group<'a> {
    packages: Vec<&'a RecipePackage>,
    roles: Vec<MediumRole>,
    filesystem: Filesystem,
    mode: MediumMode,
    cluster_size: Option<u32>,
}

impl<'a> Group<'a> {
    fn new(package: &'a RecipePackage) -> Self {
        Self {
            packages: vec![package],
            roles: vec![package.medium.role],
            filesystem: package.medium.filesystem,
            mode: package.medium.mode,
            cluster_size: package.medium.cluster_size,
        }
    }

    fn has_firmware(&self) -> bool {
        self.packages
            .iter()
            .any(|p| p.kind == PackageKind::Firmware)
    }

    fn media_match(&self, filesystem: Filesystem, mode: MediumMode, cluster: Option<u32>) -> bool {
        self.filesystem == filesystem
            && self.mode == mode
            && (self.cluster_size.is_none() || cluster.is_none() || self.cluster_size == cluster)
    }

    fn absorb(&mut self, other: Group<'a>) {
        for role in other.roles {
            if !self.roles.contains(&role) {
                self.roles.push(role);
            }
        }
        self.cluster_size = self.cluster_size.or(other.cluster_size);
        self.packages.extend(other.packages);
    }

    /// Every package here has a procedure that lets all of `other`'s roles
    /// share its drive.
    fn lets_in(&self, other: &Group<'_>, procedures: &[Procedure]) -> bool {
        self.packages.iter().all(|package| {
            let Some(id) = &package.procedure else {
                return false;
            };
            procedures
                .iter()
                .find(|p| &p.id == id)
                .is_some_and(|p| other.roles.iter().all(|r| p.shares_drive_with.contains(r)))
        })
    }
}

fn can_merge(a: &Group<'_>, b: &Group<'_>, procedures: &[Procedure]) -> bool {
    // A unit installs firmware from the root of the medium, where only one
    // package's metainfo2.txt can live.
    !(a.has_firmware() && b.has_firmware())
        && a.media_match(b.filesystem, b.mode, b.cluster_size)
        && a.lets_in(b, procedures)
        && b.lets_in(a, procedures)
}

pub fn media_plan(recipe: &Recipe, procedures: &[Procedure]) -> MediaPlan {
    media_plan_with_roots(recipe, procedures, &[])
}

pub fn media_plan_with_roots(
    recipe: &Recipe,
    procedures: &[Procedure],
    exclusive: &[&str],
) -> MediaPlan {
    let isolated =
        |p: &RecipePackage| p.kind == PackageKind::Firmware || exclusive.contains(&p.id.as_str());
    let mut groups: Vec<Group<'_>> = Vec::new();
    for package in &recipe.packages {
        let medium = &package.medium;
        let same_role = (!isolated(package))
            .then(|| {
                groups.iter_mut().find(|g| {
                    g.roles == [medium.role]
                        && !g.packages.iter().any(|p| isolated(p))
                        && g.media_match(medium.filesystem, medium.mode, medium.cluster_size)
                })
            })
            .flatten();
        match same_role {
            Some(group) => group.absorb(Group::new(package)),
            None => groups.push(Group::new(package)),
        }
    }

    // Roles share a drive only when the procedures on both sides allow it.
    'merge: loop {
        for i in 0..groups.len() {
            for j in i + 1..groups.len() {
                if !groups[i]
                    .packages
                    .iter()
                    .chain(&groups[j].packages)
                    .any(|p| exclusive.contains(&p.id.as_str()))
                    && can_merge(&groups[i], &groups[j], procedures)
                {
                    let other = groups.remove(j);
                    groups[i].absorb(other);
                    continue 'merge;
                }
            }
        }
        break;
    }

    let mut used: Vec<&'static str> = Vec::new();
    let drives = groups
        .into_iter()
        .map(|group| {
            let label = (group.mode == MediumMode::Format).then(|| {
                let base = role_label(group.roles[0]);
                used.push(base);
                numbered(base, used.iter().filter(|&&b| b == base).count())
            });
            drive(group, label)
        })
        .collect();
    MediaPlan { drives }
}

/// `VAGFIX_FW`, then `VAGFIX_FW2`, `VAGFIX_FW3`, cut to fit 11 characters.
fn numbered(base: &str, n: usize) -> String {
    if n <= 1 {
        return base.to_owned();
    }
    let suffix = n.to_string();
    let keep = base.len().min(LABEL_MAX.saturating_sub(suffix.len()));
    format!("{}{suffix}", &base[..keep])
}

fn drive(group: Group<'_>, label: Option<String>) -> PlannedDrive {
    let files: Vec<DriveFile> = group
        .packages
        .iter()
        .flat_map(|p| {
            p.files.iter().map(|f| DriveFile {
                package: p.id.clone(),
                name: f.name.clone(),
                size: f.size,
            })
        })
        .collect();
    let content_size = files
        .iter()
        .filter_map(|f| f.size)
        .fold(0u64, u64::saturating_add);
    let min_size = group
        .packages
        .iter()
        .filter_map(|p| p.medium.min_size)
        .max()
        .unwrap_or(0);
    let max_size = group
        .packages
        .iter()
        .filter_map(|p| p.medium.max_size)
        .min();
    let cluster_size = match (group.mode, group.filesystem) {
        (MediumMode::Format, Filesystem::Fat32) => {
            Some(group.cluster_size.unwrap_or(DEFAULT_CLUSTER_SIZE))
        }
        _ => group.cluster_size,
    };
    PlannedDrive {
        roles: group.roles,
        label,
        filesystem: group.filesystem,
        mode: group.mode,
        cluster_size,
        packages: group.packages.iter().map(|p| p.id.clone()).collect(),
        sizes_complete: files.iter().all(|f| f.size.is_some()),
        files,
        content_size,
        required_size: content_size
            .saturating_add(content_size.div_ceil(10))
            .max(min_size),
        max_size,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::compat::{Medium, PackageFile, Reason};

    fn package(
        id: &str,
        kind: PackageKind,
        role: MediumRole,
        sizes: &[Option<u64>],
    ) -> RecipePackage {
        RecipePackage {
            id: id.to_owned(),
            kind,
            version: "1".to_owned(),
            reason: Reason::Goal,
            files: sizes
                .iter()
                .enumerate()
                .map(|(i, &size)| PackageFile {
                    name: format!("{id}_{i}.zip"),
                    sha256: None,
                    size,
                })
                .collect(),
            medium: Medium {
                role,
                filesystem: Filesystem::Fat32,
                min_size: None,
                max_size: None,
                cluster_size: None,
                mode: MediumMode::Format,
            },
            procedure: Some(format!("proc/{id}")),
            expert_only: false,
        }
    }

    fn recipe(packages: Vec<RecipePackage>) -> Recipe {
        Recipe {
            packages,
            ..Recipe::default()
        }
    }

    fn sharing(id: &str, roles: &[MediumRole]) -> Procedure {
        Procedure {
            id: format!("proc/{id}"),
            shares_drive_with: roles.to_vec(),
        }
    }

    fn summary(plan: &MediaPlan) -> Vec<(Option<&str>, Vec<&str>)> {
        plan.drives
            .iter()
            .map(|d| {
                (
                    d.label.as_deref(),
                    d.packages.iter().map(String::as_str).collect(),
                )
            })
            .collect()
    }

    #[test]
    fn one_drive_per_role_and_one_per_firmware() {
        let plan = media_plan(
            &recipe(vec![
                package(
                    "fw1",
                    PackageKind::Firmware,
                    MediumRole::Firmware,
                    &[Some(1)],
                ),
                package(
                    "fw2",
                    PackageKind::Firmware,
                    MediumRole::Firmware,
                    &[Some(1)],
                ),
                package("tb", PackageKind::Toolbox, MediumRole::Toolbox, &[Some(1)]),
                package("maps", PackageKind::Maps, MediumRole::Maps, &[Some(1)]),
                package("poi", PackageKind::Poi, MediumRole::Extras, &[Some(1)]),
                package("logos", PackageKind::Logos, MediumRole::Extras, &[Some(1)]),
            ]),
            &[],
        );
        assert_eq!(
            summary(&plan),
            [
                (Some("VAGFIX_FW"), vec!["fw1"]),
                (Some("VAGFIX_FW2"), vec!["fw2"]),
                (Some("VAGFIX_TB"), vec!["tb"]),
                (Some("VAGFIX_MAP"), vec!["maps"]),
                (Some("VAGFIX_EXT"), vec!["poi", "logos"]),
            ]
        );
        assert_eq!(plan.drives[4].roles, [MediumRole::Extras]);
        assert_eq!(plan.drives[4].files.len(), 2);
    }

    #[test]
    fn sizes_add_ten_percent_and_respect_minimum() {
        let mut maps = package(
            "maps",
            PackageKind::Maps,
            MediumRole::Maps,
            &[Some(1000), Some(995)],
        );
        let plan = media_plan(&recipe(vec![maps.clone()]), &[]);
        let drive = &plan.drives[0];
        assert_eq!(drive.content_size, 1995);
        // 10 % of 1995 rounds up to 200.
        assert_eq!(drive.required_size, 2195);
        assert!(drive.sizes_complete);

        maps.medium.min_size = Some(64_000_000_000);
        let plan = media_plan(&recipe(vec![maps]), &[]);
        assert_eq!(plan.drives[0].required_size, 64_000_000_000);
    }

    #[test]
    fn unknown_sizes_are_reported() {
        let plan = media_plan(
            &recipe(vec![package(
                "tb",
                PackageKind::Toolbox,
                MediumRole::Toolbox,
                &[Some(100), None],
            )]),
            &[],
        );
        let drive = &plan.drives[0];
        assert_eq!(drive.content_size, 100);
        assert_eq!(drive.required_size, 110);
        assert!(!drive.sizes_complete);
        assert_eq!(drive.files[1].size, None);
    }

    #[test]
    fn cluster_size_and_label_follow_the_mode() {
        let mut maps = package("maps", PackageKind::Maps, MediumRole::Maps, &[Some(1)]);
        let plan = media_plan(&recipe(vec![maps.clone()]), &[]);
        assert_eq!(plan.drives[0].cluster_size, Some(DEFAULT_CLUSTER_SIZE));
        assert_eq!(plan.drives[0].mode, MediumMode::Format);

        maps.medium.mode = MediumMode::Clean;
        maps.medium.cluster_size = Some(4096);
        let plan = media_plan(&recipe(vec![maps.clone()]), &[]);
        assert_eq!(plan.drives[0].label, None);
        assert_eq!(plan.drives[0].cluster_size, Some(4096));
        assert_eq!(plan.drives[0].mode, MediumMode::Clean);

        maps.medium.cluster_size = None;
        let plan = media_plan(&recipe(vec![maps.clone()]), &[]);
        assert_eq!(plan.drives[0].cluster_size, None);

        maps.medium.mode = MediumMode::Format;
        maps.medium.filesystem = Filesystem::Exfat;
        let plan = media_plan(&recipe(vec![maps]), &[]);
        assert_eq!(plan.drives[0].cluster_size, None);
        assert_eq!(plan.drives[0].label.as_deref(), Some("VAGFIX_MAP"));
    }

    #[test]
    fn labels_stay_within_eleven_characters() {
        assert_eq!(numbered("VAGFIX_MAP", 1), "VAGFIX_MAP");
        assert_eq!(numbered("VAGFIX_MAP", 2), "VAGFIX_MAP2");
        assert_eq!(numbered("VAGFIX_MAP", 12), "VAGFIX_MA12");
        assert_eq!(numbered("VAGFIX_FW", 10), "VAGFIX_FW10");
        for role in [
            MediumRole::Toolbox,
            MediumRole::Firmware,
            MediumRole::Maps,
            MediumRole::Extras,
        ] {
            assert!(role_label(role).len() <= LABEL_MAX);
        }
    }

    #[test]
    fn roles_merge_only_when_both_procedures_allow_it() {
        let packages = vec![
            package(
                "fw",
                PackageKind::Firmware,
                MediumRole::Firmware,
                &[Some(10)],
            ),
            package("tb", PackageKind::Toolbox, MediumRole::Toolbox, &[Some(5)]),
        ];
        let both = [
            sharing("fw", &[MediumRole::Toolbox]),
            sharing("tb", &[MediumRole::Firmware]),
        ];
        let plan = media_plan(&recipe(packages.clone()), &both);
        assert_eq!(summary(&plan), [(Some("VAGFIX_FW"), vec!["fw", "tb"])]);
        assert_eq!(
            plan.drives[0].roles,
            [MediumRole::Firmware, MediumRole::Toolbox]
        );
        assert_eq!(plan.drives[0].content_size, 15);

        let one_way = [sharing("fw", &[MediumRole::Toolbox]), sharing("tb", &[])];
        let plan = media_plan(&recipe(packages.clone()), &one_way);
        assert_eq!(plan.drives.len(), 2);

        let mut no_procedure = packages;
        no_procedure[1].procedure = None;
        let plan = media_plan(&recipe(no_procedure), &both);
        assert_eq!(plan.drives.len(), 2);
    }

    #[test]
    fn incompatible_media_never_merge() {
        let fw = package(
            "fw",
            PackageKind::Firmware,
            MediumRole::Firmware,
            &[Some(1)],
        );
        let mut maps = package("maps", PackageKind::Maps, MediumRole::Maps, &[Some(1)]);
        let allow = [
            sharing("fw", &[MediumRole::Maps]),
            sharing("maps", &[MediumRole::Firmware]),
        ];
        maps.medium.mode = MediumMode::Clean;
        let plan = media_plan(&recipe(vec![fw.clone(), maps.clone()]), &allow);
        assert_eq!(plan.drives.len(), 2);

        maps.medium.mode = MediumMode::Format;
        maps.medium.cluster_size = Some(4096);
        let mut fw_large = fw.clone();
        fw_large.medium.cluster_size = Some(32768);
        let plan = media_plan(&recipe(vec![fw_large, maps.clone()]), &allow);
        assert_eq!(plan.drives.len(), 2);

        // One side without a cluster size takes the other's.
        let plan = media_plan(&recipe(vec![fw, maps]), &allow);
        assert_eq!(plan.drives.len(), 1);
        assert_eq!(plan.drives[0].cluster_size, Some(4096));
    }

    #[test]
    fn two_firmware_packages_never_share_a_drive() {
        let fw1 = package(
            "fw1",
            PackageKind::Firmware,
            MediumRole::Firmware,
            &[Some(1)],
        );
        let fw2 = package(
            "fw2",
            PackageKind::Firmware,
            MediumRole::Firmware,
            &[Some(1)],
        );
        let allow = [
            sharing("fw1", &[MediumRole::Firmware]),
            sharing("fw2", &[MediumRole::Firmware]),
        ];
        let plan = media_plan(&recipe(vec![fw1, fw2]), &allow);
        assert_eq!(plan.drives.len(), 2);
    }

    #[test]
    fn empty_recipe_needs_no_drives() {
        assert!(media_plan(&Recipe::default(), &[]).drives.is_empty());
    }
}
