//! What lies in `node_modules` although no package manager put it there, and what was changed in it
//! after the install.

use std::collections::{BTreeMap, BTreeSet};

use serde::Deserialize;
use serde::de::IgnoredAny;
use serde_json::Value;

use super::super::strangers::also_holds;
use super::super::view::DirView;
use super::Manager;
use crate::tree::{Kind, NodeRef};

/// Folders that tools are known to make in `node_modules`, mostly for their caches.
const OWN_FOLDERS: [&str; 23] = [
    ".bin",
    ".cache",
    ".vite",
    ".vite-temp",
    ".vite-inspect",
    ".vitest",
    ".vitest-cache",
    ".tmp",
    ".prisma",
    ".pnpm",
    ".store",
    ".bun",
    ".deno",
    ".ignored",
    ".staging",
    ".astro",
    ".angular",
    ".nitro",
    ".nuxt",
    ".rspack",
    ".zenstack",
    ".wrangler",
    ".mf",
];

/// Files that package managers and tools write there.
const OWN_FILES: [&str; 9] = [
    ".package-lock.json",
    ".modules.yaml",
    ".yarn-integrity",
    ".yarn-state.yml",
    ".eslintcache",
    ".pnpm-debug.log",
    ".DS_Store",
    "__ngcc_entry_points__.json",
    "__ngcc_lock_file__",
];

/// How much later than the list of npm a file may be written. npm writes that list last, so this is
/// only for clocks and copies that are not exact.
const SLACK_SECONDS: i64 = 60;

/// How long it can take until all files of a package are there. npm unpacks it while it still loads, and
/// the install scripts run after all packages were unpacked, which takes minutes on a slow connection.
const UNPACKING_SECONDS: i64 = 15 * 60;

/// Says what is in `node_modules` that the package manager did not install.
pub(super) fn foreign(
    modules: DirView<'_>,
    project: DirView<'_>,
    mark: Option<Manager>,
    lockfile: Option<(Manager, &str, DirView<'_>)>,
    manifest: &Value,
) -> Vec<String> {
    let mut reasons = Vec::new();
    let Top {
        mut strangers,
        folders,
    } = top_level(modules);
    if !folders.is_empty() {
        match listed(modules, project, mark, lockfile) {
            Some(names) => {
                strangers.extend(folders.into_iter().filter(|name| !names.contains(name)));
            }
            // Without a mark and a lockfile there is a reason to look already.
            None if mark.is_none() && lockfile.is_none() => {}
            None => reasons.push(
                "The list of what was installed in it cannot be read, so what you added cannot be \
                 told apart."
                    .into(),
            ),
        }
    }
    strangers.extend(in_tool_folders(modules, mark));
    strangers.sort_unstable();
    reasons.extend(also_holds(&strangers, "the package manager"));
    if mark == Some(Manager::Npm) {
        reasons.extend(changed(modules, project, manifest));
    }
    reasons
}

/// What a person put into a folder of tools whose files are known: TypeScript keeps only its build
/// information directly in `.tmp`, and npm makes links in `.bin`, or scripts for Windows in threes.
fn in_tool_folders(modules: DirView<'_>, mark: Option<Manager>) -> Vec<String> {
    let mut names = Vec::new();
    let files = |folder: &str| {
        let folder = modules.directory(folder);
        folder
            .into_iter()
            .flat_map(|folder| folder.node().children())
            .filter(|entry| entry.kind() == Kind::File)
    };
    for file in files(".tmp") {
        let name = file.name().to_string_lossy();
        if !is_build_information(&name) {
            names.push(format!(".tmp/{name}"));
        }
    }
    if mark == Some(Manager::Npm) {
        for file in files(".bin") {
            let name = file.name().to_string_lossy();
            let stem = name
                .strip_suffix(".cmd")
                .or_else(|| name.strip_suffix(".ps1"));
            let script = format!("{}.cmd", stem.unwrap_or(&name));
            if !modules
                .directory(".bin")
                .is_some_and(|bin| bin.has_file(&script))
            {
                names.push(format!(".bin/{name}"));
            }
        }
    }
    names
}

fn is_build_information(name: &str) -> bool {
    std::path::Path::new(name)
        .extension()
        .is_some_and(|end| end == "tsbuildinfo")
}

/// What is directly in `node_modules` and in its scopes.
struct Top {
    /// What no package manager makes.
    strangers: Vec<String>,
    /// The folders that have to be in the list.
    folders: Vec<String>,
}

fn top_level(modules: DirView<'_>) -> Top {
    let mut top = Top {
        strangers: Vec::new(),
        folders: Vec::new(),
    };
    for entry in modules.node().children() {
        let name = entry.name().to_string_lossy();
        if name.starts_with('@') && entry.kind() == Kind::Directory {
            for inner in entry.children() {
                let full = format!("{name}/{}", inner.name().to_string_lossy());
                sort(inner, full, &mut top);
            }
        } else {
            sort(entry, name.into_owned(), &mut top);
        }
    }
    top
}

fn sort(entry: NodeRef<'_>, full: String, top: &mut Top) {
    let name = entry.name().to_string_lossy();
    match entry.kind() {
        // Workspaces, `npm link` and pnpm make links, and removing one leaves what it leads to.
        Kind::Symlink => {}
        Kind::Directory if name.starts_with('.') => {
            let is_own = OWN_FOLDERS.contains(&name.as_ref())
                || name.starts_with(".vite-")
                || name.starts_with(".ignored_")
                || is_left_over(entry);
            if !is_own {
                top.strangers.push(full);
            }
        }
        Kind::Directory => top.folders.push(full),
        Kind::File | Kind::Other => {
            let is_own = OWN_FILES.contains(&name.as_ref())
                || name.starts_with(".pnpm-workspace-state") && name.ends_with(".json");
            if !is_own {
                top.strangers.push(full);
            }
        }
    }
}

/// Whether it is what npm leaves behind if it is stopped: `.name-` and eight letters and digits, with
/// a package in it.
fn is_left_over(folder: NodeRef<'_>) -> bool {
    let name = folder.name().to_string_lossy();
    let has_suffix = name.rsplit_once('-').is_some_and(|(_, end)| {
        end.len() == 8 && end.bytes().all(|byte| byte.is_ascii_alphanumeric())
    });
    has_suffix && DirView::new(folder).has_file("package.json")
}

/// The names of the packages that may lie in `modules`. `None` if nothing lists them.
fn listed(
    modules: DirView<'_>,
    project: DirView<'_>,
    mark: Option<Manager>,
    lockfile: Option<(Manager, &str, DirView<'_>)>,
) -> Option<BTreeSet<String>> {
    match mark {
        Some(Manager::Npm) => return npm_list(modules, ""),
        Some(Manager::Berry) => return berry_list(modules, "node_modules/"),
        // The members of a workspace have no list of their own. The one at the root says where
        // everything was put.
        None => {
            let mut below = String::from("node_modules/");
            let mut at = project;
            while let Some(above) = at.parent() {
                below = format!("{}/{below}", at.name());
                if let Some(root) = above.directory("node_modules") {
                    if root.has_file(".package-lock.json") {
                        return npm_list(root, below.trim_end_matches("node_modules/"));
                    }
                    if root.has_file(".yarn-state.yml") {
                        return berry_list(root, &below);
                    }
                }
                at = above;
            }
        }
        Some(Manager::Pnpm | Manager::Yarn | Manager::Bun | Manager::Deno) => {}
    }
    let (_, name, directory) = lockfile?;
    match name {
        "package-lock.json" | "npm-shrinkwrap.json" => {
            let lock: Value = directory.read_json(name)?;
            let mut names = BTreeSet::new();
            if let Some(packages) = lock.get("packages").and_then(Value::as_object) {
                names.extend(packages.keys().filter_map(|key| last_package(key)));
            }
            old_names(&lock, &mut names);
            Some(names)
        }
        "yarn.lock" => Some(yarn_names(&directory.read_text(name)?)),
        "pnpm-lock.yaml" => Some(pnpm_names(&directory.read_text(name)?)),
        "bun.lock" => Some(bun_names(&directory.read_text(name)?)),
        // `bun.lockb` is binary, and Deno puts only links at the top.
        _ => None,
    }
}

/// Only the names are kept, so a long list is read quickly.
#[derive(Deserialize)]
#[expect(
    clippy::zero_sized_map_values,
    reason = "serde has no set of the keys alone"
)]
struct Hidden {
    packages: BTreeMap<String, IgnoredAny>,
}

/// The packages that the list of npm puts directly into the `node_modules` below `prefix`.
fn npm_list(root: DirView<'_>, prefix: &str) -> Option<BTreeSet<String>> {
    let list: Hidden = serde_json::from_slice(&root.read(".package-lock.json")?).ok()?;
    let start = format!("{prefix}node_modules/");
    Some(
        list.packages
            .keys()
            .filter_map(|key| key.strip_prefix(&start))
            .filter(|name| !name.contains("/node_modules/"))
            .map(str::to_owned)
            .collect(),
    )
}

/// The packages that the state of Yarn puts directly into the folder `below`.
fn berry_list(root: DirView<'_>, below: &str) -> Option<BTreeSet<String>> {
    let state = root.read_text(".yarn-state.yml")?;
    let names: BTreeSet<_> = state
        .lines()
        .filter_map(|line| line.trim().strip_prefix("- \""))
        .filter_map(|line| line.split('"').next()?.strip_prefix(below))
        .filter(|name| !name.contains("/node_modules/"))
        .map(str::to_owned)
        .collect();
    (!names.is_empty()).then_some(names)
}

/// The package at the end of a key such as `node_modules/a/node_modules/@scope/b`.
fn last_package(key: &str) -> Option<String> {
    let (_, name) = key.rsplit_once("node_modules/")?;
    Some(name.to_owned())
}

/// The names in the `dependencies` of an old `package-lock.json`, which are nested.
fn old_names(lock: &Value, names: &mut BTreeSet<String>) {
    let Some(dependencies) = lock.get("dependencies").and_then(Value::as_object) else {
        return;
    };
    for (name, package) in dependencies {
        names.insert(name.clone());
        old_names(package, names);
    }
}

/// `name` of `name@range`, where the name can start with an `@`.
fn before_range(spec: &str) -> Option<&str> {
    let end = spec.get(1..)?.find('@')?;
    spec.get(..=end)
}

/// The names in `yarn.lock`: its entries start in the first column, such as `"a@^1", "a@^2":`.
fn yarn_names(lock: &str) -> BTreeSet<String> {
    lock.lines()
        .filter(|line| !line.starts_with([' ', '#']))
        .filter_map(|line| line.strip_suffix(':'))
        .flat_map(|line| line.split(", "))
        .filter_map(|spec| before_range(spec.trim_matches('"')))
        .map(str::to_owned)
        .collect()
}

/// The names in `pnpm-lock.yaml`: keys such as `  '@scope/a@1.0.0':`.
fn pnpm_names(lock: &str) -> BTreeSet<String> {
    lock.lines()
        .filter_map(|line| line.strip_prefix("  "))
        .filter(|line| !line.starts_with(' '))
        .filter_map(|line| before_range(line.trim_start_matches(['\'', '"', '/'])))
        .map(str::to_owned)
        .collect()
}

/// The names in `bun.lock`: lines such as `"a/@scope/b": ["@scope/b@1.0.0", …`.
fn bun_names(lock: &str) -> BTreeSet<String> {
    lock.lines()
        .filter_map(|line| line.trim_start().split_once("\": [\""))
        .filter_map(|(_, rest)| before_range(rest.split('"').next()?))
        .map(str::to_owned)
        .chain(
            // The key is the name of an alias.
            lock.lines().filter_map(|line| {
                let (key, _) = line.trim_start().strip_prefix('"')?.split_once("\": [")?;
                Some(key.to_owned())
            }),
        )
        .collect()
}

/// Says which files of packages were written after their package was unpacked.
///
/// npm unpacks without the times of the archive (`noMtime` in pacote), so the files of a package are
/// as old as its install. It writes its list at the end, so a file that is newer than the list was
/// changed. A later install leaves the package alone but writes the list again, which hides an edit from
/// before it. So a file that is much newer than the oldest one of its own package was changed as well.
///
/// Only npm is known to do this. Yarn 1 keeps the times of the archive, and pnpm links the files of its
/// store, which are as old as their first download.
fn changed(modules: DirView<'_>, project: DirView<'_>, manifest: &Value) -> Option<String> {
    let list = modules
        .child(".package-lock.json")
        .filter(|list| list.kind() == Kind::File)?;
    let mut newer = Vec::new();
    let mut packages = Vec::new();
    add_packages(modules.node(), &mut packages);
    let mut files = Vec::new();
    while let Some(package) = packages.pop() {
        files.clear();
        let mut entries = package.descendants();
        while let Some(entry) = entries.next() {
            let name = entry.name().to_str().unwrap_or_default();
            match entry.kind() {
                Kind::Directory if name == "node_modules" => {
                    add_packages(entry, &mut packages);
                    entries.skip_contents();
                }
                Kind::Directory if is_written_later(entry, name) => entries.skip_contents(),
                Kind::File if !is_written_later(entry, name) => files.push(entry),
                _ => {}
            }
        }
        let Some(oldest) = files.iter().map(|file| file.modified()).min() else {
            continue;
        };
        let latest = oldest
            .saturating_add(UNPACKING_SECONDS)
            .min(list.modified().saturating_add(SLACK_SECONDS));
        newer.extend(
            files
                .iter()
                .filter(|file| file.modified() > latest)
                .map(|&file| inside(modules.node(), file)),
        );
    }
    if newer.is_empty() {
        return None;
    }
    let patched = patched(project, manifest);
    newer.retain(|file| !patched.contains(file));
    newer.sort_unstable();
    let (first, others) = newer.split_first()?;
    Some(match others.len() {
        0 => format!("{first} was changed after its package was installed."),
        count => {
            format!("{first} and {count} more were changed after their packages were installed.")
        }
    })
}

/// The folders of the packages in a `node_modules`, also those in a scope.
fn add_packages<'a>(modules: NodeRef<'a>, packages: &mut Vec<NodeRef<'a>>) {
    let is_folder = |entry: &NodeRef<'_>| {
        entry.kind() == Kind::Directory && !entry.name().to_string_lossy().starts_with('.')
    };
    for entry in modules.children().filter(is_folder) {
        if entry.name().to_string_lossy().starts_with('@') {
            packages.extend(entry.children().filter(is_folder));
        } else {
            packages.push(entry);
        }
    }
}

/// Whether something in a package is written after it was unpacked, by the install or by a tool.
fn is_written_later(entry: NodeRef<'_>, name: &str) -> bool {
    let beside = |file: &str| {
        entry
            .parent()
            .is_some_and(|parent| DirView::new(parent).has_file(file))
    };
    let of_electron = || {
        entry
            .parent()
            .is_some_and(|parent| parent.name() == "electron")
    };
    if entry.kind() == Kind::Directory {
        matches!(name, ".bin" | ".cache" | ".vite" | ".prisma" | "__pycache__")
            // Next.js downloads its compiler there.
            || name == "next-swc-fallback"
            // What node-gyp compiled, also when a script of the project asked for it.
            || name == "build" && beside("binding.gyp")
            // What the install script of Electron downloads.
            || name == "dist" && of_electron()
    } else {
        name == ".DS_Store"
            || std::path::Path::new(name)
                .extension()
                .is_some_and(|end| end == "pyc")
            || name == "path.txt" && of_electron()
    }
}

/// The path of an entry below `top`, with slashes.
fn inside(top: NodeRef<'_>, entry: NodeRef<'_>) -> String {
    let mut parts: Vec<_> = std::iter::once(entry)
        .chain(entry.ancestors())
        .take_while(|at| at.id() != top.id())
        .map(|at| at.name().to_string_lossy())
        .collect();
    parts.reverse();
    parts.join("/")
}

/// The files below `node_modules` that `patch-package` writes again after an install, as the patches
/// in `patches` name them.
fn patched(project: DirView<'_>, manifest: &Value) -> BTreeSet<String> {
    let mut files = BTreeSet::new();
    let has_tool = ["dependencies", "devDependencies"].iter().any(|section| {
        manifest
            .get(section)
            .and_then(|s| s.get("patch-package"))
            .is_some()
    });
    let Some(patches) = project.directory("patches").filter(|_| has_tool) else {
        return files;
    };
    for patch in patches.node().children() {
        let is_patch = std::path::Path::new(patch.name())
            .extension()
            .is_some_and(|end| end == "patch");
        let Some(name) = patch.name().to_str().filter(|_| is_patch) else {
            continue;
        };
        let text = patches.read_text(name).unwrap_or_default();
        files.extend(
            text.lines()
                .filter_map(|line| line.strip_prefix("+++ b/node_modules/"))
                .map(|path| path.trim_end().to_owned()),
        );
    }
    files
}
