//! Recognises the packages, caches and tools of Node.js, npm, pnpm, Yarn, Bun and Deno.

mod caches;
mod installed;
mod tools;

use std::collections::BTreeSet;
use std::fs;
use std::io::ErrorKind;
use std::path::{Component, Path, PathBuf};

use serde_json::Value;

use super::finding::{
    Confidence, Ecosystem, Group, Installed, Issue, IssueKind, Recognised, Restoration,
};
use super::view::DirView;
use super::{Clue, Detector};
use crate::tree::Kind;

pub(super) const DETECTORS: &[&dyn Detector] = &[
    &NodeModules,
    &caches::Npm,
    &caches::Npx,
    &caches::PnpmStore,
    &caches::YarnClassic,
    &caches::YarnBerry,
    &caches::Bun,
    &caches::Deno,
    &caches::NodeGyp,
    &tools::NodeJs,
    &tools::Playwright,
    &tools::Puppeteer,
    &tools::Cypress,
];

/// A program that installs the packages of a project.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Manager {
    Npm,
    Pnpm,
    /// Yarn 1.
    Yarn,
    /// Yarn 2 and newer.
    Berry,
    Bun,
    Deno,
}

/// What each manager leaves in `node_modules`. npm comes last, since a change to another manager can
/// leave its file behind.
const MARKS: [(&str, Manager); 6] = [
    (".modules.yaml", Manager::Pnpm),
    (".yarn-state.yml", Manager::Berry),
    (".yarn-integrity", Manager::Yarn),
    (".bun", Manager::Bun),
    (".deno", Manager::Deno),
    (".package-lock.json", Manager::Npm),
];

const LOCKFILES: [(&str, Manager); 7] = [
    ("package-lock.json", Manager::Npm),
    ("npm-shrinkwrap.json", Manager::Npm),
    ("pnpm-lock.yaml", Manager::Pnpm),
    ("yarn.lock", Manager::Yarn),
    ("bun.lock", Manager::Bun),
    ("bun.lockb", Manager::Bun),
    ("deno.lock", Manager::Deno),
];

impl Manager {
    fn title(self) -> &'static str {
        match self {
            Self::Npm => "npm packages",
            Self::Pnpm => "pnpm packages",
            Self::Yarn | Self::Berry => "Yarn packages",
            Self::Bun => "Bun packages",
            Self::Deno => "Deno packages",
        }
    }

    /// Installs what the lockfile names, or whatever is current if there is none.
    fn install(self, locked: bool) -> &'static str {
        match (self, locked) {
            (Self::Npm, true) => "npm ci",
            (Self::Npm, false) => "npm install",
            (Self::Pnpm, true) => "pnpm install --frozen-lockfile",
            (Self::Pnpm, false) => "pnpm install",
            (Self::Yarn, true) => "yarn install --frozen-lockfile",
            (Self::Berry, true) => "yarn install --immutable",
            (Self::Yarn | Self::Berry, false) => "yarn install",
            (Self::Bun, true) => "bun install --frozen-lockfile",
            (Self::Bun, false) => "bun install",
            (Self::Deno, true) => "deno install --frozen",
            (Self::Deno, false) => "deno install",
        }
    }

    pub(super) fn run_build(self) -> &'static str {
        match self {
            Self::Npm => "npm run build",
            Self::Pnpm => "pnpm run build",
            Self::Yarn | Self::Berry => "yarn build",
            Self::Bun => "bun run build",
            Self::Deno => "deno task build",
        }
    }

    /// Whether it can copy files as reflinks. npm writes them from the download, and Bun and Deno use
    /// hard links, which the measurement sees.
    fn shares_blocks(self) -> bool {
        matches!(self, Self::Pnpm | Self::Yarn | Self::Berry)
    }
}

/// The lockfile of a project, which in a workspace lies further up, and its manager. Only the files of
/// `manager` count if that is known, since a manager does not install from the file of another.
pub(super) fn lockfile(
    project: DirView<'_>,
    manager: Option<Manager>,
) -> Option<(Manager, &'static str, DirView<'_>)> {
    // Both kinds of Yarn use the same name.
    let family = |one: Manager| {
        if one == Manager::Berry {
            Manager::Yarn
        } else {
            one
        }
    };
    let names: Vec<_> = LOCKFILES
        .iter()
        .filter(|(_, of)| manager.is_none_or(|wanted| family(wanted) == *of))
        .map(|&(name, _)| name)
        .collect();
    let (directory, name) = project.nearest_with(&names)?;
    let mut found = LOCKFILES.iter().find(|(known, _)| *known == name)?.1;
    if found == Manager::Yarn {
        // Only Yarn 1 writes this line.
        let is_classic = directory
            .read_text(name)
            .is_some_and(|text| text.contains("# yarn lockfile v1"));
        found = manager.unwrap_or(if is_classic { found } else { Manager::Berry });
    }
    Some((found, name, directory))
}

/// The packages of one project.
struct NodeModules;

impl Detector for NodeModules {
    fn id(&self) -> &'static str {
        "node-modules"
    }

    fn clues(&self) -> &'static [Clue] {
        &[Clue::Named("node_modules")]
    }

    fn inspect(&self, directory: DirView<'_>) -> Option<Recognised> {
        let project = directory.parent()?;
        let mark = MARKS
            .iter()
            .find(|(name, _)| directory.child(name).is_some())
            .copied();
        let has_manifest = project.has_file("package.json")
            || matches!(mark, Some((_, Manager::Deno)))
                && (project.has_file("deno.json") || project.has_file("deno.jsonc"));
        let is_laid_out = mark.is_none() && holds_only_packages(directory);
        if mark.is_none() && !is_laid_out && !has_manifest {
            return None;
        }
        let marked = mark.map(|(_, manager)| manager);
        let locked = lockfile(project, marked);
        let manager = marked.or_else(|| locked.map(|(manager, ..)| manager));

        let title = manager.map_or("Node.js packages", Manager::title);
        let mut found = Recognised::new(title, Group::Dependencies, Ecosystem::Node);
        match mark {
            Some((name, _)) => found.evidence.push(format!(
                "It holds {name}, which the package manager writes."
            )),
            // Bun, old versions of npm, and the members of a workspace have no mark.
            None if is_laid_out => {
                let evidence = "Every folder in it holds a package.json, as installed packages do.";
                found.evidence.push(evidence.into());
            }
            None => found.confidence = Confidence::Inferred,
        }
        if has_manifest {
            found.evidence.push("A manifest is next to it.".into());
        } else {
            let detail = "There is no package.json, so nothing says which packages belong in it.";
            found.issues.push(Issue::new(IssueKind::NoManifest, detail));
        }
        if let Some((_, name, _)) = locked {
            found.evidence.push(format!("{name} records the versions."));
        } else {
            let detail = "There is no lockfile, so a new install can bring other versions.";
            found.issues.push(Issue::new(IssueKind::NoLockfile, detail));
        }

        let manifest = project.read_json("package.json").unwrap_or_default();
        found.issues.extend(missing(directory, project, &manifest));
        let root = workspace_root(project, locked.map(|(.., at)| at));
        found
            .issues
            .extend(local_packages(directory, project, &root, &manifest));
        found.review.extend(installed::foreign(
            directory, project, marked, locked, &manifest,
        ));
        let install = manager.unwrap_or(Manager::Npm).install(locked.is_some());
        if !found.review.is_empty() {
            found.evidence.push(format!(
                "{install} reinstalls packages. It cannot restore files you added or edits you made by hand. Keep a copy before cleaning up."
            ));
        }
        found.installed = frameworks(directory);
        found.shares_blocks = manager.is_some_and(Manager::shares_blocks);
        found.restoration = Restoration {
            command: Some(install.into()),
            downloads: true,
        };
        Some(found)
    }
}

/// Whether every folder in it is a package, or a scope such as `@types` with packages.
fn holds_only_packages(modules: DirView<'_>) -> bool {
    let is_package = |folder: DirView<'_>| folder.has_file("package.json");
    let mut folders = modules
        .directories()
        .filter(|folder| !folder.name().starts_with('.'))
        .peekable();
    folders.peek().is_some()
        && folders.all(|folder| {
            is_package(folder)
                || folder.name().starts_with('@') && folder.directories().all(is_package)
        })
}

/// The names of the packages in one section of `package.json`.
fn names<'a>(manifest: &'a Value, section: &str) -> impl Iterator<Item = &'a String> {
    let section = manifest.get(section).and_then(Value::as_object);
    section.into_iter().flat_map(serde_json::Map::keys)
}

/// The directory of a package, such as `react` or `@scope/name`, in a `node_modules`.
fn package<'a>(modules: DirView<'a>, name: &str) -> Option<DirView<'a>> {
    name.split('/').try_fold(modules, DirView::directory)
}

fn holds_package(modules: DirView<'_>, name: &str) -> bool {
    let (scope, name) = match name.split_once('/') {
        Some((scope, name)) => (modules.directory(scope), name),
        None => (Some(modules), name),
    };
    // A symlink counts, as pnpm and workspaces use them.
    scope.is_some_and(|scope| scope.child(name).is_some())
}

/// Says how many of the required packages are not installed, here or further up.
fn missing(modules: DirView<'_>, project: DirView<'_>, manifest: &Value) -> Option<Issue> {
    let optional: BTreeSet<_> = names(manifest, "optionalDependencies").collect();
    let required: Vec<_> = names(manifest, "dependencies")
        .filter(|name| !optional.contains(name))
        .collect();
    let around: Vec<_> = std::iter::once(modules)
        .chain(
            project
                .ancestors()
                .filter_map(|directory| directory.directory("node_modules")),
        )
        .collect();
    let count = required
        .iter()
        .filter(|name| !around.iter().any(|modules| holds_package(*modules, name)))
        .count();
    let verb = if count == 1 { "is" } else { "are" };
    let total = required.len();
    let noun = if total == 1 { "package" } else { "packages" };
    (count > 0).then(|| {
        let detail = format!("{count} of {total} {noun} in package.json {verb} not installed.");
        Issue::new(IssueKind::Incomplete, detail)
    })
}

/// The outermost directory that belongs to the project: its repository, or else where its lockfile is.
fn workspace_root(project: DirView<'_>, lockfile: Option<DirView<'_>>) -> PathBuf {
    std::iter::once(project)
        .chain(project.ancestors())
        .find(|directory| directory.child(".git").is_some())
        .or(lockfile)
        .unwrap_or(project)
        .node()
        .path()
}

/// Resolves `.` and `..` by the names alone.
fn normalise(path: &Path) -> PathBuf {
    let mut result = PathBuf::new();
    for part in path.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => {
                result.pop();
            }
            other => result.push(other),
        }
    }
    result
}

/// Whether a link leads into the shared store of pnpm, which has `v<number>/links` in its path.
fn is_in_store(target: &Path) -> bool {
    let parts: Vec<_> = target.components().map(Component::as_os_str).collect();
    parts.windows(2).any(|pair| {
        let version = pair[0].to_str().and_then(|name| name.strip_prefix('v'));
        pair[1] == "links" && version.is_some_and(|number| number.parse::<u32>().is_ok())
    })
}

/// Looks for packages that came from this computer and that an install cannot bring back.
fn local_packages(
    modules: DirView<'_>,
    project: DirView<'_>,
    root: &Path,
    manifest: &Value,
) -> Option<Issue> {
    let scopes = modules
        .directories()
        .filter(|directory| directory.name().starts_with('@'));
    let mut outside = BTreeSet::new();
    for directory in std::iter::once(modules).chain(scopes) {
        for entry in directory.node().children() {
            if entry.kind() != Kind::Symlink {
                continue;
            }
            let name = entry.name().to_str();
            let target = name.and_then(|name| directory.link(name));
            let stays = target.is_some_and(|target| {
                let target = normalise(&target);
                target.starts_with(root) || is_in_store(&target)
            });
            if !stays {
                outside.insert(entry.name().display().to_string());
            }
        }
    }
    if let Some(name) = outside.first() {
        let detail = format!("{name} is a link to a folder outside of the project.");
        return Some(Issue::new(IssueKind::LocalPackages, detail));
    }

    let sections = ["dependencies", "devDependencies", "optionalDependencies"];
    let base = project.node().path();
    sections
        .iter()
        .filter_map(|section| manifest.get(section)?.as_object())
        .flatten()
        .find(|(_, wanted)| {
            let target = wanted.as_str().and_then(|wanted| {
                ["file:", "link:", "portal:"]
                    .iter()
                    .find_map(|scheme| wanted.strip_prefix(scheme))
            });
            // Only a target that is certainly not there counts.
            target.is_some_and(|target| {
                fs::symlink_metadata(normalise(&base.join(target)))
                    .is_err_and(|error| error.kind() == ErrorKind::NotFound)
            })
        })
        .map(|(name, _)| {
            let detail = format!("The local folder or file that {name} comes from is gone.");
            Issue::new(IssueKind::LocalPackages, detail)
        })
}

/// The frameworks whose version is worth knowing, by their package.
const FRAMEWORKS: [(&str, &str); 7] = [
    ("next", "Next.js"),
    ("react", "React"),
    ("@angular/core", "Angular"),
    ("vue", "Vue"),
    ("svelte", "Svelte"),
    ("nuxt", "Nuxt"),
    ("electron", "Electron"),
];

fn frameworks(modules: DirView<'_>) -> Vec<Installed> {
    FRAMEWORKS
        .iter()
        .filter_map(|&(package_name, name)| {
            let version = match package(modules, package_name) {
                Some(directory) => {
                    let manifest = directory.read_json("package.json")?;
                    manifest.get("version")?.as_str()?.to_owned()
                }
                None => linked_version(modules, package_name)?,
            };
            Some(Installed { name, version })
        })
        .collect()
}

/// The version of a package that is a link into `.pnpm`, `.bun` or the like, whose directories are
/// called `name@version`, with a `+` for the slash of a scope.
fn linked_version(modules: DirView<'_>, package_name: &str) -> Option<String> {
    let (directory, name) = match package_name.split_once('/') {
        Some((scope, name)) => (modules.directory(scope)?, name),
        None => (modules, package_name),
    };
    let prefix = format!("{}@", package_name.replace('/', "+"));
    let target = directory.link(name)?;
    let version = target
        .components()
        .find_map(|part| part.as_os_str().to_str()?.strip_prefix(&prefix))?;
    // What follows names the versions of its peers.
    let version = version.split(['_', '(']).next()?;
    version
        .starts_with(|first: char| first.is_ascii_digit())
        .then(|| version.to_owned())
}

#[cfg(test)]
#[path = "node/tests.rs"]
mod tests;
