//! Projects: directories with source code, and what developer tools have added to them.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::ffi::OsString;
use std::path::PathBuf;

use serde::Serialize;

use super::finding::{Ecosystem, Finding, Group, Issue, IssueKind, Risk};
use super::measure::{Reclaimable, Tally};
use super::places::Places;
use super::repositories::Repositories;
use super::survey::Survey;
use super::view::DirView;
use super::{AnalysisOptions, total_of};
use crate::scan::Scan;
use crate::tree::{Kind, NodeId, NodeRef};

/// After this long without a change or a commit, a project counts as abandoned.
const ABANDONED_AFTER_DAYS: i64 = 180;
const DAY: i64 = 24 * 60 * 60;

/// A directory with source code. A repository with several packages is one project.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Project {
    /// Identifies its directory in the scan.
    pub id: NodeId,
    /// The name of its directory, for display only.
    #[serde(serialize_with = "crate::lossy::serialize")]
    #[cfg_attr(feature = "typescript", ts(type = "string"))]
    pub name: OsString,
    /// The whole path of its directory, for display only.
    #[serde(serialize_with = "crate::lossy::serialize")]
    #[cfg_attr(feature = "typescript", ts(type = "string"))]
    pub path: PathBuf,
    /// The languages and tools whose files describe it, sorted.
    pub ecosystems: Vec<Ecosystem>,
    /// What Git says about it. `None` if it is not in a repository.
    pub git: Option<GitState>,
    /// Disk space that the project uses by itself. A file with several names counts once, and a
    /// project inside this one does not count. It is the sum of the next four.
    pub allocated_bytes: u64,
    /// What is none of the following.
    pub source_bytes: u64,
    /// The `.git` directory.
    pub history_bytes: u64,
    /// Installed packages.
    pub dependency_bytes: u64,
    /// What builds left behind, with their caches.
    pub build_bytes: u64,
    /// Whether everything in it could be read. If not, the sizes are lower limits.
    pub complete: bool,
    /// What the filesystem gets back if every finding in it that is not protected is removed.
    pub reclaimable: Reclaimable,
    /// When a file of the source last changed, in Unix seconds. `None` if there is no such file.
    pub last_change: Option<i64>,
    /// When the last commit was made, in Unix seconds, if it is a repository with commits.
    pub last_commit: Option<i64>,
    /// What does not look right with the project as a whole. The findings in it have their own.
    pub issues: Vec<Issue>,
    /// The folder in the settings because of which nothing in it is suggested for removal: its own, or
    /// one around it. For display only.
    #[serde(serialize_with = "crate::lossy::serialize_optional")]
    #[cfg_attr(feature = "typescript", ts(type = "string | null"))]
    pub kept_by: Option<PathBuf>,
}

/// What Git says about uncommitted changes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum GitState {
    /// There are none.
    Clean,
    /// There are some.
    Changed {
        /// How many files differ from the last commit or are new. A new directory counts as one.
        count: u64,
    },
    /// Git could not be asked. This is treated like uncommitted changes.
    Unknown {
        /// Why not, as a sentence without a full stop.
        reason: String,
    },
}

/// Finds the projects and enters in every finding which project it belongs to.
pub(super) fn find(
    scan: &Scan,
    survey: &Survey,
    repositories: &Repositories,
    findings: &mut [Finding],
    options: &AnalysisOptions,
) -> Vec<Project> {
    let ground = Ground {
        found: findings.iter().map(|finding| finding.id).collect(),
        places: &options.places,
    };
    let roots = ground.roots(scan, survey, findings);
    let parts = sort_into_parts(scan, survey, &ground, &roots, findings);

    // What is in a finding is not looked at one by one, and neither is another project.
    let apart: HashSet<NodeId> = ground.found.iter().chain(roots.keys()).copied().collect();
    let mut own_findings: HashMap<NodeId, Vec<&Finding>> = HashMap::new();
    for finding in findings.iter() {
        let removable = finding.risk != Risk::Protected && finding.group != Group::History;
        if let Some(project) = finding.project.filter(|_| removable) {
            own_findings.entry(project).or_default().push(finding);
        }
    }
    let has_made: HashSet<NodeId> = findings
        .iter()
        .filter(|finding| finding.group != Group::History)
        .filter_map(|finding| finding.project)
        .collect();

    parts
        .into_iter()
        .map(|(id, parts)| {
            let node = scan.tree.node(id);
            let path = node.path();
            let size = measure(node, &parts, &apart, options.now);
            let git = repositories.state_of(node).cloned();
            let last_commit = repositories.last_commit(node);

            let mut issues = Vec::new();
            if roots.get(&id) == Some(&Root::NoManifest) {
                let detail = "There is no manifest that says what belongs in it.";
                issues.push(Issue::new(IssueKind::NoManifest, detail));
            }
            // Without all files and commits, nobody can say that nothing is newer.
            let knows_all = size.complete && !matches!(git, Some(GitState::Unknown { .. }));
            if knows_all
                && has_made.contains(&id)
                && let Some(detail) = abandoned(size.last_change, last_commit, options.now)
            {
                issues.push(Issue::new(IssueKind::Abandoned, detail));
            }

            let removable = own_findings.remove(&id).unwrap_or_default();
            Project {
                id,
                name: path.file_name().unwrap_or(path.as_os_str()).to_owned(),
                ecosystems: parts.ecosystems.into_iter().collect(),
                git,
                allocated_bytes: size.source + size.history + size.dependencies + size.build,
                source_bytes: size.source,
                history_bytes: size.history,
                dependency_bytes: size.dependencies,
                build_bytes: size.build,
                complete: size.complete,
                reclaimable: total_of(&scan.tree, removable),
                last_change: size.last_change,
                last_commit,
                issues,
                kept_by: options
                    .keep
                    .iter()
                    .filter(|keep| path.starts_with(keep))
                    .max_by_key(|keep| keep.components().count())
                    .cloned(),
                path,
            }
        })
        .collect()
}

/// Enters in every finding which project it belongs to, and gathers for each project what is not its
/// source.
fn sort_into_parts<'a>(
    scan: &'a Scan,
    survey: &Survey,
    ground: &Ground<'_>,
    roots: &BTreeMap<NodeId, Root>,
    findings: &mut [Finding],
) -> BTreeMap<NodeId, Parts<'a>> {
    let mut parts: BTreeMap<NodeId, Parts<'_>> =
        roots.keys().map(|&id| (id, Parts::default())).collect();
    for finding in findings.iter_mut() {
        let node = scan.tree.node(finding.id);
        finding.project = owner(roots, node);
        let Some(of) = finding.project.and_then(|id| parts.get_mut(&id)) else {
            continue;
        };
        if finding.ecosystem != Ecosystem::Git {
            of.ecosystems.insert(finding.ecosystem);
        }
        match finding.group {
            // It is `.git`, which is measured with the project.
            Group::History => {}
            Group::Dependencies => of.dependencies.push(node),
            Group::BuildOutput | Group::Cache => of.build.push(node),
            Group::Toolchain | Group::DeviceData => of.other.push(node),
        }
    }
    for manifest in &survey.manifests {
        let node = scan.tree.node(manifest.directory);
        if ground.is_installed_or_found(node) {
            continue;
        }
        if let Some(of) = owner(roots, node).and_then(|id| parts.get_mut(&id)) {
            of.ecosystems.insert(manifest.ecosystem);
        }
    }
    for &id in roots.keys() {
        let node = scan.tree.node(id);
        let around = node.parent().and_then(|parent| owner(roots, parent));
        if let Some(of) = around.and_then(|id| parts.get_mut(&id)) {
            of.inner.push(node);
        }
    }
    parts
}

/// The project that this entry is or lies in, the nearest one.
fn owner(roots: &BTreeMap<NodeId, Root>, node: NodeRef<'_>) -> Option<NodeId> {
    with_ancestors(node)
        .map(NodeRef::id)
        .find(|id| roots.contains_key(id))
}

/// Why a directory is a project.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Root {
    Repository,
    Manifest,
    /// It only holds packages or build output.
    NoManifest,
}

/// What decides where projects can be.
struct Ground<'a> {
    /// The directories of the findings.
    found: HashSet<NodeId>,
    places: &'a Places,
}

impl Ground<'_> {
    /// The directories of the projects.
    fn roots(&self, scan: &Scan, survey: &Survey, findings: &[Finding]) -> BTreeMap<NodeId, Root> {
        let mut roots: BTreeMap<NodeId, Root> = survey
            .repositories
            .iter()
            .map(|&id| scan.tree.node(id))
            .filter(|&node| !self.is_found(node) && !self.places.is_too_wide(&node.path()))
            .map(|node| (node.id(), Root::Repository))
            .collect();
        // Directories come before what is in them, so the outermost manifest is taken first.
        for manifest in &survey.manifests {
            let node = scan.tree.node(manifest.directory);
            if owner(&roots, node).is_none() && self.can_be_project(node) {
                roots.insert(node.id(), Root::Manifest);
            }
        }
        let without: Vec<NodeId> = findings
            .iter()
            .filter(|finding| matches!(finding.group, Group::Dependencies | Group::BuildOutput))
            .filter_map(|finding| scan.tree.node(finding.id).parent())
            .filter(|&holder| owner(&roots, holder).is_none() && self.can_be_project(holder))
            .map(NodeRef::id)
            .collect();
        for id in without {
            roots.insert(id, Root::NoManifest);
        }
        roots
    }

    /// Whether a directory without a repository of its own can be a project.
    fn can_be_project(&self, directory: NodeRef<'_>) -> bool {
        // The name of the scanned directory does not hide it, because the user chose it.
        let is_hidden = with_ancestors(directory)
            .any(|at| at.parent().is_some() && at.name().as_encoded_bytes().starts_with(b"."));
        !is_hidden
            && !self.is_installed_or_found(directory)
            && !self.places.is_too_wide(&directory.path())
    }

    fn is_installed_or_found(&self, directory: NodeRef<'_>) -> bool {
        DirView::new(directory).is_in_package() || self.is_found(directory)
    }

    /// Whether this is a finding or lies in one.
    fn is_found(&self, directory: NodeRef<'_>) -> bool {
        with_ancestors(directory).any(|at| self.found.contains(&at.id()))
    }
}

fn with_ancestors(node: NodeRef<'_>) -> impl Iterator<Item = NodeRef<'_>> {
    std::iter::once(node).chain(node.ancestors())
}

/// What belongs to one project, apart from its source.
#[derive(Default)]
struct Parts<'a> {
    ecosystems: BTreeSet<Ecosystem>,
    dependencies: Vec<NodeRef<'a>>,
    build: Vec<NodeRef<'a>>,
    /// Findings that count with the source.
    other: Vec<NodeRef<'a>>,
    /// The projects directly inside it.
    inner: Vec<NodeRef<'a>>,
}

struct Size {
    source: u64,
    history: u64,
    dependencies: u64,
    build: u64,
    complete: bool,
    last_change: Option<i64>,
}

fn measure(project: NodeRef<'_>, parts: &Parts<'_>, apart: &HashSet<NodeId>, now: i64) -> Size {
    let mut tally = Tally::default();
    // A file that a project inside also has a name for is counted there.
    for &inner in &parts.inner {
        tally.add(inner);
    }
    let git = project
        .child(".git".as_ref())
        .filter(|entry| entry.kind() == Kind::Directory);
    let mut complete = true;
    let mut sum = |nodes: &[NodeRef<'_>]| -> u64 {
        let add = |&node: &NodeRef<'_>| {
            complete &= node.is_complete();
            tally.add(node)
        };
        nodes.iter().map(add).sum()
    };
    let history = sum(git.as_slice());
    let dependencies = sum(&parts.dependencies);
    let build = sum(&parts.build);
    let mut source = sum(&parts.other);

    source += tally.add_entry(project);
    complete &= !project.is_unreadable();
    let mut last_change = None;
    let mut below = project.descendants();
    while let Some(entry) = below.next() {
        let is_directory = entry.kind() == Kind::Directory;
        if is_directory
            && (apart.contains(&entry.id()) || git.is_some_and(|git| git.id() == entry.id()))
        {
            below.skip_contents();
            continue;
        }
        // Not measured, so it says nothing about whether the rest could be read.
        if entry.boundary().is_some() {
            continue;
        }
        source += tally.add_entry(entry);
        complete &= !entry.is_unreadable();
        // A `.git` file says where the history is, and Git writes it.
        if !is_directory && entry.name() != ".git" && entry.modified() <= now {
            last_change = last_change.max(Some(entry.modified()));
        }
    }
    Size {
        source,
        history,
        dependencies,
        build,
        complete,
        last_change,
    }
}

/// The evidence that nobody has worked on a project for a long time, if there is any and none of it is
/// recent.
fn abandoned(last_change: Option<i64>, last_commit: Option<i64>, now: i64) -> Option<String> {
    let age = |time: i64| now.saturating_sub(time);
    let limit = ABANDONED_AFTER_DAYS * DAY;
    if [last_change, last_commit]
        .into_iter()
        .flatten()
        .any(|time| age(time) <= limit)
    {
        return None;
    }
    let days = |time: i64| age(time) / DAY;
    match (last_change.map(days), last_commit.map(days)) {
        (Some(file), Some(commit)) => Some(format!(
            "Its newest file is {file} days old and its last commit {commit} days."
        )),
        (Some(file), None) => Some(format!("Its newest file is {file} days old.")),
        (None, Some(commit)) => Some(format!("Its last commit is {commit} days old.")),
        (None, None) => None,
    }
}

#[cfg(test)]
mod tests {
    use std::fs::{self, File};
    use std::path::Path;
    use std::time::{Duration, SystemTime, UNIX_EPOCH};

    use super::super::finding::{Confidence, Restoration};
    use super::super::git::Status;
    use super::super::testing::Sample;
    use super::*;

    /// A finding as a detector would report it, at a path of the sample.
    type Made<'a> = (&'a str, Group, Ecosystem);

    const MODULES: (Group, Ecosystem) = (Group::Dependencies, Ecosystem::Node);

    fn modules(path: &str) -> Made<'_> {
        (path, MODULES.0, MODULES.1)
    }

    fn target(path: &str) -> Made<'_> {
        (path, Group::BuildOutput, Ecosystem::Rust)
    }

    struct Found {
        scan: Scan,
        base: PathBuf,
        /// By path in the sample.
        projects: BTreeMap<String, Project>,
        findings: Vec<Finding>,
    }

    impl Found {
        fn paths(&self) -> Vec<&str> {
            self.projects.keys().map(String::as_str).collect()
        }

        /// The project of the finding at this path, by path.
        fn project_of(&self, path: &str) -> Option<String> {
            let full = self.base.join(path);
            let finding = self.findings.iter().find(|one| one.path == full).unwrap();
            let project = self.scan.tree.node(finding.project?).path();
            Some(inside(&self.base, &project))
        }

        /// What a directory of the sample uses by itself, as `du` counts it.
        fn used(&self, paths: &[&str]) -> u64 {
            let mut tally = Tally::default();
            for path in paths {
                tally.add(self.scan.tree.find(&self.base.join(path)).unwrap());
            }
            tally.used()
        }
    }

    fn inside(base: &Path, path: &Path) -> String {
        path.strip_prefix(base)
            .unwrap()
            .to_str()
            .unwrap()
            .to_owned()
    }

    /// Finds the projects of a sample. Git says that everything is clean, except where told.
    fn run(
        sample: &Sample,
        made: &[Made<'_>],
        statuses: &[(&str, Result<Status, String>)],
        options: &AnalysisOptions,
    ) -> Found {
        let scan = sample.scan();
        let survey = Survey::new(&scan, &[]);
        let base = sample.path().to_path_buf();
        let repositories: Vec<_> = survey
            .repositories
            .iter()
            .map(|&id| (Some(id), scan.tree.node(id).path()))
            .collect();
        let answers = repositories.iter().map(|(_, path)| {
            let told = statuses.iter().find(|(at, _)| base.join(at) == *path);
            told.map_or_else(|| Ok(Status::default()), |(_, status)| status.clone())
        });
        let answers = answers.collect();
        let mut repositories = Repositories::new(repositories, answers, None, &options.places);
        repositories.settle(&scan, &[]);
        let mut findings: Vec<_> = made
            .iter()
            .map(|&(path, group, ecosystem)| {
                let node = scan.tree.find(&base.join(path)).unwrap();
                finding(node, group, ecosystem)
            })
            .collect();
        let projects = find(&scan, &survey, &repositories, &mut findings, options)
            .into_iter()
            .map(|project| (inside(&base, &project.path), project))
            .collect();
        Found {
            scan,
            base,
            projects,
            findings,
        }
    }

    fn finding(node: NodeRef<'_>, group: Group, ecosystem: Ecosystem) -> Finding {
        let mut tally = Tally::default();
        Finding {
            id: node.id(),
            path: node.path(),
            detector: "test",
            title: "Test",
            group,
            ecosystem,
            project: None,
            allocated_bytes: tally.add(node),
            complete: true,
            modified: node.modified(),
            reclaimable: tally.listed(),
            confidence: Confidence::Confirmed,
            risk: Risk::Low,
            reasons: Vec::new(),
            evidence: Vec::new(),
            issues: Vec::new(),
            restoration: Restoration::default(),
            cleanup: None,
        }
    }

    fn now() -> i64 {
        let since = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
        i64::try_from(since.as_secs()).unwrap()
    }

    fn options() -> AnalysisOptions {
        AnalysisOptions {
            now: now(),
            ..AnalysisOptions::default()
        }
    }

    fn at_home(sample: &Sample) -> AnalysisOptions {
        let mut options = options();
        options.places.home = Some(sample.path().join("home"));
        options
    }

    fn link(sample: &Sample, from: &str, to: &str) {
        fs::hard_link(sample.path().join(from), sample.path().join(to)).unwrap();
    }

    fn parts_add_up(project: &Project) -> bool {
        project.allocated_bytes
            == project.source_bytes
                + project.history_bytes
                + project.dependency_bytes
                + project.build_bytes
    }

    #[test]
    fn a_repository_with_several_packages_is_one_project() {
        let big = "x".repeat(50_000);
        let sample = Sample::new(&[
            ("web-app/.git/objects/pack", &big),
            ("web-app/package.json", "{}"),
            ("web-app/node_modules/a/package.json", "{}"),
            ("web-app/packages/ui/package.json", "{}"),
            ("web-app/packages/ui/node_modules/b/index.js", &big),
            ("web-app/packages/api/Cargo.toml", ""),
            ("web-app/packages/api/target/out", &big),
            ("web-app/packages/api/main.rs", &big),
        ]);
        let made = [
            modules("web-app/node_modules"),
            modules("web-app/packages/ui/node_modules"),
            target("web-app/packages/api/target"),
        ];
        let found = run(&sample, &made, &[], &options());
        assert_eq!(found.paths(), ["web-app"]);
        let app = &found.projects["web-app"];
        assert_eq!(app.name, "web-app");
        assert_eq!(app.ecosystems, [Ecosystem::Node, Ecosystem::Rust]);
        assert_eq!(app.git, Some(GitState::Clean));
        assert!(app.complete && app.issues.is_empty() && parts_add_up(app));
        assert_eq!(app.allocated_bytes, found.used(&["web-app"]));
        assert_eq!(app.history_bytes, found.used(&["web-app/.git"]));
        assert_eq!(
            app.build_bytes,
            found.used(&["web-app/packages/api/target"])
        );
        let both = ["web-app/node_modules", "web-app/packages/ui/node_modules"];
        assert_eq!(app.dependency_bytes, found.used(&both));
        let removable = app.dependency_bytes + app.build_bytes;
        assert_eq!(app.reclaimable, Reclaimable::Exact(removable));
        assert_eq!(found.project_of(made[2].0).as_deref(), Some("web-app"));
    }

    #[test]
    fn a_submodule_and_a_second_working_tree_are_projects_of_their_own() {
        let big = "x".repeat(50_000);
        let sample = Sample::new(&[
            ("web-app/.git/HEAD", ""),
            ("web-app/engine/.git", "gitdir: ../.git/modules/engine"),
            ("web-app/engine/Cargo.toml", ""),
            ("web-app/engine/target/out", &big),
            ("web-app/.worktrees/fix/.git", "gitdir: elsewhere"),
            ("web-app/.worktrees/fix/notes.md", &big),
            // A clone that a tool made.
            ("web-app/node_modules/dep/.git/HEAD", ""),
        ]);
        let made = [
            modules("web-app/node_modules"),
            target("web-app/engine/target"),
        ];
        let found = run(&sample, &made, &[], &options());
        assert_eq!(
            found.paths(),
            ["web-app", "web-app/.worktrees/fix", "web-app/engine"]
        );
        assert_eq!(
            found.project_of(made[1].0).as_deref(),
            Some("web-app/engine")
        );
        let app = &found.projects["web-app"];
        assert_eq!(app.build_bytes, 0);
        assert!(app.ecosystems == [Ecosystem::Node] && parts_add_up(app));
        let inner = ["web-app/engine", "web-app/.worktrees/fix"];
        assert_eq!(
            app.allocated_bytes + found.used(&inner),
            found.used(&["web-app"])
        );
    }

    #[test]
    fn without_git_the_outermost_manifest_makes_the_project() {
        let sample = Sample::new(&[
            ("ml-lab/pyproject.toml", ""),
            ("ml-lab/tools/setup.py", ""),
            (".editor/plugin/package.json", "{}"),
            ("tools/.hidden/package.json", "{}"),
            ("lib/node_modules/a/package.json", "{}"),
            ("notes/todo.md", ""),
        ]);
        let found = run(&sample, &[], &[], &options());
        assert_eq!(found.paths(), ["ml-lab"]);
        let lab = &found.projects["ml-lab"];
        assert_eq!((&lab.git, lab.last_commit), (&None, None));
        assert_eq!(lab.ecosystems, [Ecosystem::Python]);
        assert!(lab.last_change.is_some());
    }

    #[test]
    fn packages_without_a_manifest_make_a_project_that_says_so() {
        let sample = Sample::new(&[
            ("ml-lab/.venv/pyvenv.cfg", ""),
            ("ml-lab/train.py", ""),
            (".tool/env/pyvenv.cfg", ""),
        ]);
        let env = |path| (path, Group::Dependencies, Ecosystem::Python);
        let made = [env("ml-lab/.venv"), env(".tool/env")];
        let found = run(&sample, &made, &[], &options());
        assert_eq!(found.paths(), ["ml-lab"]);
        let lab = &found.projects["ml-lab"];
        assert_eq!(lab.issues[0].kind, IssueKind::NoManifest);
        assert_eq!(lab.ecosystems, [Ecosystem::Python]);
        assert_eq!(found.project_of(".tool/env"), None);
    }

    #[test]
    fn a_linked_file_counts_once_in_each_project_and_comes_back_with_its_last_name() {
        let big = "x".repeat(100_000);
        let sample = Sample::new(&[
            ("store/shared", &big),
            ("web-app/package.json", "{}"),
            ("web-app/node_modules/", ""),
            ("ml-lab/package.json", "{}"),
            ("ml-lab/node_modules/", ""),
            ("outer/.git/HEAD", ""),
            ("outer/asset", &big),
            ("outer/inner/.git/HEAD", ""),
        ]);
        for project in ["web-app", "ml-lab"] {
            link(
                &sample,
                "store/shared",
                &format!("{project}/node_modules/shared"),
            );
        }
        link(&sample, "outer/asset", "outer/inner/asset");
        let made = [
            modules("web-app/node_modules"),
            modules("ml-lab/node_modules"),
        ];
        let found = run(&sample, &made, &[], &options());
        for name in ["web-app", "ml-lab"] {
            let project = &found.projects[name];
            assert_eq!(project.allocated_bytes, found.used(&[name]));
            // The store keeps the file.
            let freed = project.reclaimable.bytes().unwrap();
            assert!(freed < project.dependency_bytes && parts_add_up(project));
        }
        let (outer, inner) = (&found.projects["outer"], &found.projects["outer/inner"]);
        assert_eq!(inner.allocated_bytes, found.used(&["outer/inner"]));
        assert_eq!(
            outer.allocated_bytes + inner.allocated_bytes,
            found.used(&["outer"])
        );
    }

    #[test]
    fn the_home_directory_is_no_project_because_of_a_manifest() {
        let sample = Sample::new(&[
            ("home/package.json", "{}"),
            ("home/node_modules/a/index.js", ""),
            ("home/code/cli-tool/Cargo.toml", ""),
            ("home/scratch/node_modules/a/index.js", ""),
        ]);
        let made = [
            modules("home/node_modules"),
            modules("home/scratch/node_modules"),
        ];
        let found = run(&sample, &made, &[], &at_home(&sample));
        assert_eq!(found.paths(), ["home/code/cli-tool", "home/scratch"]);
        assert_eq!(found.project_of("home/node_modules"), None);
    }

    #[test]
    fn a_repository_of_the_home_directory_says_nothing_about_what_is_below() {
        let sample = Sample::new(&[
            ("home/.git/HEAD", ""),
            ("home/code/cli-tool/Cargo.toml", ""),
            ("home/code/cli-tool/src/main.rs", ""),
            ("home/code/web-app/.git/HEAD", ""),
            ("home/.config/editor/package.json", "{}"),
        ]);
        let dirty = Status {
            changed: 2,
            last_commit: Some(5),
            ..Status::default()
        };
        let found = run(&sample, &[], &[("home", Ok(dirty))], &at_home(&sample));
        assert_eq!(found.paths(), ["home/code/cli-tool", "home/code/web-app"]);
        let tool = &found.projects["home/code/cli-tool"];
        assert_eq!((&tool.git, tool.last_commit), (&None, None));
        let app = &found.projects["home/code/web-app"];
        assert_eq!(app.git, Some(GitState::Clean));
    }

    #[test]
    #[expect(
        clippy::disallowed_methods,
        reason = "sets the times of files that this test created"
    )]
    fn the_last_change_is_that_of_the_source() {
        let sample = Sample::new(&[
            ("web-app/.git/index", ""),
            ("web-app/src/main.js", ""),
            ("web-app/src/tomorrow.js", ""),
            ("web-app/node_modules/a.js", ""),
            ("web-app/tool/.git/HEAD", ""),
            ("web-app/tool/newer.js", ""),
        ]);
        let now = now();
        let set = |path: &str, time: i64| {
            let time = UNIX_EPOCH + Duration::from_secs(time.try_into().unwrap());
            let file = File::options().write(true).open(sample.path().join(path));
            file.unwrap().set_modified(time).unwrap();
        };
        set("web-app/src/main.js", now - 500 * DAY);
        set("web-app/src/tomorrow.js", now + DAY);
        for other in ["web-app/.git/index", "web-app/node_modules/a.js"] {
            set(other, now - DAY);
        }
        let made = [modules("web-app/node_modules")];
        let found = run(&sample, &made, &[], &options());
        let app = &found.projects["web-app"];
        assert_eq!(app.last_change, Some(now - 500 * DAY));
    }

    #[test]
    fn a_project_is_abandoned_only_if_neither_files_nor_commits_are_recent() {
        let sample = Sample::new(&[
            ("web-app/.git/HEAD", ""),
            ("web-app/main.js", ""),
            ("web-app/node_modules/a.js", ""),
        ]);
        let made = [modules("web-app/node_modules")];
        let later = now() + 400 * DAY;
        let issues = |now: i64, made: &[Made<'_>], commit: Option<i64>| {
            let status = Status {
                last_commit: commit,
                ..Status::default()
            };
            let options = AnalysisOptions { now, ..options() };
            let found = run(&sample, made, &[("web-app", Ok(status))], &options);
            found.projects["web-app"].issues.clone()
        };
        let old = issues(later, &made, Some(later - 410 * DAY));
        assert_eq!(old[0].kind, IssueKind::Abandoned);
        assert!(
            old[0].detail.starts_with("Its newest file is ")
                && old[0].detail.ends_with(" and its last commit 410 days."),
            "{}",
            old[0].detail
        );
        assert_eq!(issues(later, &made, Some(later - DAY)), []);
        assert_eq!(issues(now(), &made, Some(5)), []);
        // There is nothing to get back.
        assert_eq!(issues(later, &[], None), []);
        let unknown = [("web-app", Err("it was not asked".into()))];
        let options = AnalysisOptions {
            now: later,
            ..options()
        };
        let found = run(&sample, &made, &unknown, &options);
        assert_eq!(found.projects["web-app"].issues, []);
    }

    #[test]
    fn a_kept_project_names_the_nearest_folder_that_keeps_it() {
        let sample = Sample::new(&[
            ("work/api/Cargo.toml", ""),
            ("work/api/target/out", ""),
            ("work/game/Cargo.toml", ""),
            ("play/Cargo.toml", ""),
            ("play/data/a", ""),
        ]);
        let options = AnalysisOptions {
            keep: ["work", "work/api", "play/data"]
                .map(|path| sample.path().join(path))
                .into(),
            ..options()
        };
        let found = run(&sample, &[target("work/api/target")], &[], &options);
        let kept = |path: &str| found.projects[path].kept_by.clone();
        assert_eq!(kept("work/api"), Some(sample.path().join("work/api")));
        assert_eq!(kept("work/game"), Some(sample.path().join("work")));
        assert_eq!(kept("play"), None);
    }

    /// Xorshift, so that a failure can be repeated from its seed.
    struct Random(u64);

    impl Random {
        fn below(&mut self, limit: u64) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0 % limit
        }

        fn one_in(&mut self, limit: u64) -> bool {
            self.below(limit) == 0
        }
    }

    /// Fills a directory with a random part of what projects consist of.
    fn grow(
        sample: &Sample,
        random: &mut Random,
        directory: &str,
        depth: u32,
        files: &mut Vec<String>,
        made: &mut Vec<(String, Group)>,
    ) {
        let mut file = |random: &mut Random, path: String| {
            let size = usize::try_from(random.below(20_000)).unwrap();
            sample.add(&path, &"x".repeat(size));
            files.push(path);
        };
        for number in 0..random.below(3) {
            file(random, format!("{directory}/file{number}"));
        }
        if random.one_in(3) {
            file(random, format!("{directory}/.git/pack"));
        }
        if random.one_in(3) {
            file(random, format!("{directory}/package.json"));
        }
        let kinds = [
            ("node_modules", Group::Dependencies),
            ("target", Group::BuildOutput),
            (".cache", Group::Cache),
        ];
        for (name, group) in kinds {
            if random.one_in(4) {
                let path = format!("{directory}/{name}");
                file(random, format!("{path}/deep/out"));
                made.push((path, group));
            }
        }
        for number in 0..3 {
            if !files.is_empty() && random.one_in(3) {
                let count = u64::try_from(files.len()).unwrap();
                let from = &files[usize::try_from(random.below(count)).unwrap()];
                let into = match made.last() {
                    Some((last, _)) if random.one_in(2) => last.as_str(),
                    _ => directory,
                };
                fs::create_dir_all(sample.path().join(into)).unwrap();
                link(
                    sample,
                    from,
                    &format!("{into}/link{depth}-{number}-{}", files.len()),
                );
            }
        }
        for number in 0..3 {
            if depth < 3 && random.one_in(2) {
                let path = format!("{directory}/d{number}");
                grow(sample, random, &path, depth + 1, files, made);
            }
        }
    }

    #[test]
    fn in_random_trees_the_parts_add_up() {
        let mut checked = 0;
        for seed in 1..=40_u64 {
            let mut random = Random(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15));
            let sample = Sample::new(&[("top/", "")]);
            let (mut files, mut made) = (Vec::new(), Vec::new());
            grow(&sample, &mut random, "top", 0, &mut files, &mut made);
            let made: Vec<Made<'_>> = made
                .iter()
                .map(|(path, group)| (path.as_str(), *group, Ecosystem::Node))
                .collect();
            let found = run(&sample, &made, &[], &options());
            for (path, project) in &found.projects {
                assert!(parts_add_up(project), "seed {seed}: {project:?}");
                let below = format!("{path}/");
                let mut inner: Vec<&str> = Vec::new();
                // Sorted by path, so what is around comes first.
                for other in found.paths() {
                    if other.starts_with(&below)
                        && !inner
                            .iter()
                            .any(|around| Path::new(other).starts_with(around))
                    {
                        inner.push(other);
                    }
                }
                assert_eq!(
                    project.allocated_bytes + found.used(&inner),
                    found.used(&[path]),
                    "seed {seed}: {path} {made:?}"
                );
                checked += 1;
            }
        }
        assert!(checked > 100, "{checked}");
    }
}
