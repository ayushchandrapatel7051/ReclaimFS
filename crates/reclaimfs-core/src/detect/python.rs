//! Recognises virtual environments, caches and installations of Python.

mod packages;

pub(super) use packages::foreign_packages;
use std::collections::BTreeSet;
use std::ffi::{OsStr, OsString};
use std::fs;
use std::io::ErrorKind;
use std::os::unix::ffi::OsStringExt;
use std::path::{Path, PathBuf};

use super::finding::{
    Ecosystem, Group, Installed, Issue, IssueKind, Recognised, Restoration, is_plain_word,
};
use super::strangers::{also_holds, is_one_of, strangers};
use super::view::DirView;
use super::{Clue, Detector};
use crate::tree::{Kind, NodeRef};

pub(super) const DETECTORS: &[&dyn Detector] = &[
    &Environment,
    &Runner::TOX,
    &Runner::NOX,
    // Pipenv's cache looks like the one of pip, so it comes first.
    &PIPENV_CACHE,
    &PIP_CACHE,
    &UV_CACHE,
    &POETRY_CACHE,
    &PDM_CACHE,
    &UV_PYTHON,
    &PYENV_PYTHON,
];

/// What `venv`, `virtualenv`, uv, pipx, pip and the test runners put at the top of an environment.
/// Packages add some of the folders.
const OWN_ENTRIES: [&str; 21] = [
    "bin",
    "lib",
    "lib64",
    "include",
    "share",
    "etc",
    "src",
    "man",
    "local",
    "pyvenv.cfg",
    ".gitignore",
    "CACHEDIR.TAG",
    ".lock",
    ".project",
    "uv-receipt.toml",
    "pipx_metadata.json",
    "file.lock",
    "pip-selfcheck.json",
    ".tox-info.json",
    "log",
    "tmp",
];

/// Lockfiles that lie next to the manifest, and the command that installs from them.
const LOCKFILES: [(&str, Option<&str>); 5] = [
    ("uv.lock", Some("uv sync")),
    ("poetry.lock", Some("poetry install")),
    ("pdm.lock", Some("pdm sync")),
    ("Pipfile.lock", Some("pipenv sync")),
    ("pylock.toml", None),
];

/// A virtual environment.
struct Environment;

impl Detector for Environment {
    fn id(&self) -> &'static str {
        "python-environment"
    }

    fn clues(&self) -> &'static [Clue] {
        &[Clue::Holds("pyvenv.cfg")]
    }

    fn inspect(&self, directory: DirView<'_>) -> Option<Recognised> {
        let settings = directory.read_text("pyvenv.cfg")?;
        let home = setting(&settings, "home")?;
        // In a hidden folder, or with the receipt of uv or pipx, it was not made for what is around
        // it.
        let is_tool = tool_of(directory).is_some();
        let group = if is_tool || directory.is_in_hidden() {
            Group::Toolchain
        } else {
            Group::Dependencies
        };
        let mut found = Recognised::new("Python environment", group, Ecosystem::Python);
        found.evidence = vec!["It holds pyvenv.cfg, which Python writes.".into()];
        // uv clones packages from its cache where the filesystem can do that.
        found.shares_blocks = setting(&settings, "uv").is_some();
        found.installed = installed(directory);
        if let Some(gone) = missing_interpreter(directory, home) {
            let detail = format!(
                "The Python that it was made with is gone: {}.",
                gone.display()
            );
            found.issues.push(Issue::new(IssueKind::Broken, detail));
        }

        let project = directory.parent();
        let command = project.and_then(|project| assess(project, directory, &mut found));
        if project.is_none() {
            found.issues.push(no_manifest());
        }
        let root = project.map(|project| project.node().path());
        let own = directory.node().path();
        let local = local_packages(directory, |path, editable| {
            // The project around the environment, installed to be worked on.
            editable
                && !path.starts_with(&own)
                && root.as_ref().is_some_and(|root| path.starts_with(root))
        });
        found.issues.extend(local_issue(&local));
        if directory.directory("Scripts").is_some() && directory.directory("bin").is_none() {
            let reason = "It was made on Windows, so what is in it cannot be checked.";
            found.review.push(reason.into());
        } else {
            found.review.extend(extras(directory));
            found
                .review
                .extend(foreign_packages(directory, &BTreeSet::new()));
        }
        found.restoration = Restoration {
            downloads: command.is_some(),
            command,
        };
        if group == Group::Toolchain {
            describe_owner(directory, &mut found);
        }
        Some(found)
    }
}

/// Looks for a manifest and a lockfile, notes what is missing, and returns the command that brings
/// the environment back.
fn assess(
    project: DirView<'_>,
    environment: DirView<'_>,
    found: &mut Recognised,
) -> Option<String> {
    let requirements = requirement_files(project);
    let has_manifest = !requirements.is_empty()
        || [
            "pyproject.toml",
            "setup.py",
            "setup.cfg",
            "Pipfile",
            "environment.yml",
        ]
        .iter()
        .any(|name| project.has_file(name));
    if !has_manifest {
        found.issues.push(no_manifest());
    }
    let lockfile = lockfile(project);
    if let Some((name, _)) = lockfile {
        found.evidence.push(format!("{name} belongs to it."));
    } else if !all_pinned(project, &requirements) {
        let detail = "No file fixes the versions, so a new install can bring others.";
        found.issues.push(Issue::new(IssueKind::NoLockfile, detail));
    }
    if let Some((_, Some(command))) = lockfile {
        Some(command.into())
    } else if project.has_file("requirements.txt") {
        let name = Some(environment.name()).filter(|name| is_plain_word(name))?;
        Some(format!(
            "python3 -m venv {name} && {name}/bin/pip install -r requirements.txt"
        ))
    } else {
        project.has_file("Pipfile").then(|| "pipenv install".into())
    }
}

/// The lockfile of the project, or of the uv workspace that it is a member of.
fn lockfile(project: DirView<'_>) -> Option<(&'static str, Option<&'static str>)> {
    if let Some(&found) = LOCKFILES.iter().find(|(name, _)| project.has_file(name)) {
        return Some(found);
    }
    let (above, _) = project.nearest_with(&["uv.lock"])?;
    let manifest = above.read_toml("pyproject.toml")?;
    let workspace = manifest.get("tool")?.get("uv")?.get("workspace");
    workspace.map(|_| LOCKFILES[0])
}

fn no_manifest() -> Issue {
    let detail = "Nothing next to it says which packages belong in it.";
    Issue::new(IssueKind::NoManifest, detail)
}

/// The value of a line `key = value` in `pyvenv.cfg`.
fn setting<'a>(settings: &'a str, key: &str) -> Option<&'a str> {
    settings.lines().find_map(|line| {
        let (name, value) = line.split_once('=')?;
        (name.trim() == key && !value.trim().is_empty()).then(|| value.trim())
    })
}

/// The interpreter that the environment needs, if it is not on the disk any more.
fn missing_interpreter(environment: DirView<'_>, home: &str) -> Option<PathBuf> {
    if let Some(bin) = environment.directory("bin") {
        let mut path = bin.node().path().join("python");
        // As many links as Linux follows.
        for _ in 0..40 {
            match fs::symlink_metadata(&path) {
                Ok(entry) if entry.is_symlink() => {
                    let target = fs::read_link(&path).ok()?;
                    path = path.parent()?.join(target);
                }
                Err(error)
                    if matches!(error.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) =>
                {
                    return Some(path);
                }
                // It is there, or not being allowed to look says nothing.
                Ok(_) | Err(_) => break,
            }
        }
    }
    let home = Path::new(home);
    (home.is_absolute() && matches!(home.try_exists(), Ok(false))).then(|| home.to_owned())
}

fn requirement_files(project: DirView<'_>) -> Vec<&str> {
    let mut names: Vec<_> = project
        .node()
        .children()
        .filter_map(|entry| entry.name().to_str())
        .filter(|name| {
            name.starts_with("requirements")
                && Path::new(name).extension() == Some(OsStr::new("txt"))
                && project.has_file(name)
        })
        .collect();
    names.sort_unstable();
    names
}

/// Whether there are requirements files and every requirement in all of them names one version.
fn all_pinned(project: DirView<'_>, files: &[&str]) -> bool {
    let mut any = false;
    let pinned = files.iter().all(|file| {
        let Some(text) = project.read_text(file) else {
            return false;
        };
        let text = text.replace("\\\r\n", " ").replace("\\\n", " ");
        text.lines().all(|line| {
            let line = line.split(" #").next().unwrap_or_default().trim();
            if line.is_empty() || line.starts_with('#') || line.starts_with("--") {
                return true;
            }
            // An included file is fine if it is one of those that are checked here.
            if let Some(included) = line.strip_prefix("-r ") {
                return files.contains(&included.trim());
            }
            any = true;
            // A marker after the semicolon can hold `==` as well.
            let requirement = line.split(';').next().unwrap_or_default();
            let exact = requirement.contains("==") && !requirement.contains('*');
            !line.starts_with('-') && (exact || line.contains("--hash="))
        })
    });
    pinned && any
}

/// The `site-packages` folders of an environment.
fn site_packages(environment: DirView<'_>) -> impl Iterator<Item = DirView<'_>> {
    ["lib", "lib64"]
        .into_iter()
        .filter_map(move |lib| environment.directory(lib))
        .flat_map(DirView::directories)
        .filter(|python| python.name().starts_with("python"))
        .filter_map(|python| python.directory("site-packages"))
}

/// The name and version in the name of a `*.dist-info` folder.
fn distribution(name: &str) -> Option<(&str, &str)> {
    name.strip_suffix(".dist-info")?.split_once('-')
}

/// Well-known frameworks in an environment.
pub(super) fn installed(environment: DirView<'_>) -> Vec<Installed> {
    let mut found: Vec<_> = site_packages(environment)
        .flat_map(DirView::directories)
        .filter_map(|folder| {
            let (name, version) = distribution(folder.name())?;
            let name = match name.to_ascii_lowercase().as_str() {
                "torch" => "PyTorch",
                "tensorflow" | "tensorflow_cpu" => "TensorFlow",
                "jax" => "JAX",
                "transformers" => "Transformers",
                "django" => "Django",
                _ => return None,
            };
            Some(Installed {
                name,
                version: version.into(),
            })
        })
        .collect();
    found.sort_by(|a, b| (a.name, &a.version).cmp(&(b.name, &b.version)));
    found
}

/// The packages in an environment that came from this computer. `is_usual` gets where one came from
/// and whether it was installed to be worked on.
pub(super) fn local_packages(
    environment: DirView<'_>,
    is_usual: impl Fn(&Path, bool) -> bool,
) -> Vec<String> {
    let mut local = Vec::new();
    for packages in site_packages(environment) {
        let mut usual = Vec::new();
        for folder in packages.directories() {
            let Some((name, _)) = distribution(folder.name()) else {
                continue;
            };
            let Some(origin) = folder.read_json("direct_url.json") else {
                continue;
            };
            let Some(path) = origin["url"].as_str().and_then(file_url) else {
                continue;
            };
            let editable = origin["dir_info"]["editable"].as_bool() == Some(true);
            if is_usual(&path, editable) {
                usual.push(name.to_ascii_lowercase());
            } else {
                local.push(name.to_owned());
            }
        }
        // Older tools only leave these behind, without saying where the package came from.
        for entry in packages.node().children() {
            let Some(file) = entry.name().to_str() else {
                continue;
            };
            let name = if let Some(rest) = file.strip_prefix("__editable__") {
                let rest = rest.trim_start_matches(['.', '_']);
                rest.split(['-', '.']).next().unwrap_or(rest)
            } else if let Some(name) = file.strip_suffix(".egg-link") {
                let target = packages.read_text(file).unwrap_or_default();
                let target = Path::new(target.lines().next().unwrap_or_default());
                if is_usual(target, true) {
                    continue;
                }
                name
            } else {
                continue;
            };
            let lower = name.to_ascii_lowercase().replace('-', "_");
            if !usual.iter().any(|usual| lower.starts_with(usual.as_str())) {
                local.push(name.to_owned());
            }
        }
    }
    local.sort_unstable();
    local.dedup();
    local
}

/// The path of a `file://` address.
fn file_url(url: &str) -> Option<PathBuf> {
    let mut rest = url.strip_prefix("file://")?.as_bytes();
    let mut path = Vec::new();
    while let Some((&byte, after)) = rest.split_first() {
        let escaped = (byte == b'%')
            .then(|| std::str::from_utf8(after.get(..2)?).ok())
            .flatten()
            .and_then(|hex| u8::from_str_radix(hex, 16).ok());
        path.push(escaped.unwrap_or(byte));
        rest = if escaped.is_some() {
            &after[2..]
        } else {
            after
        };
    }
    Some(OsString::from_vec(path).into())
}

pub(super) fn local_issue(packages: &[String]) -> Option<Issue> {
    let (first, others) = packages.split_first()?;
    let detail = match others.len() {
        0 => format!("{first} was installed from this computer."),
        count => format!("{first} and {count} more were installed from this computer."),
    };
    Some(Issue::new(IssueKind::LocalPackages, detail))
}

/// What is in an environment that no tool puts there.
fn extras(environment: DirView<'_>) -> Option<String> {
    let mut names: Vec<String> = environment
        .node()
        .children()
        .map(NodeRef::name)
        .filter(|name| !OWN_ENTRIES.iter().any(|own| *name == OsStr::new(own)))
        .map(|name| name.display().to_string())
        .collect();
    // pip clones repositories into `src`. Anything else in there was put there by a person.
    if let Some(sources) = environment.directory("src") {
        let by_hand = sources.node().children().filter(|entry| {
            entry.name() != OsStr::new("pip-delete-this-directory.txt") && !is_checkout(*entry)
        });
        names.extend(by_hand.map(|entry| format!("src/{}", entry.name().display())));
    }
    names.sort_unstable();
    also_holds(&names, "Python")
}

fn is_checkout(entry: NodeRef<'_>) -> bool {
    [".git", ".hg", ".svn", ".bzr"]
        .iter()
        .any(|mark| entry.child(OsStr::new(mark)).is_some())
}

/// The program that installed an environment as a tool, with its commands to do and undo that.
fn tool_of(environment: DirView<'_>) -> Option<(&'static str, &'static str, &'static str)> {
    if environment.has_file("uv-receipt.toml") {
        Some(("uv", "uv tool install", "uv tool uninstall"))
    } else if environment.has_file("pipx_metadata.json") {
        Some(("pipx", "pipx install", "pipx uninstall"))
    } else {
        None
    }
}

/// Says which program or project an environment in a hidden folder belongs to.
fn describe_owner(environment: DirView<'_>, found: &mut Recognised) {
    let is_of_poetry = environment.parent().is_some_and(|around| {
        around.name() == "virtualenvs"
            && around
                .parent()
                .is_some_and(|poetry| poetry.name() == "pypoetry")
    });
    let owner = if let Some((tool, install, uninstall)) = tool_of(environment) {
        let name = Some(environment.name()).filter(|name| is_plain_word(name));
        // The name alone would fetch something else than what came from this computer.
        let is_local = found
            .issues
            .iter()
            .any(|issue| issue.kind == IssueKind::LocalPackages);
        let command = name
            .filter(|_| !is_local)
            .map(|name| format!("{install} {name}"));
        found.restoration = Restoration {
            downloads: command.is_some(),
            command,
        };
        found.cleanup = name.map(|name| format!("{uninstall} {name}"));
        format!("{tool} installed it as a tool: {}.", environment.name())
    } else if let Some(project) = environment.read_text(".project") {
        format!("It belongs to the project in {}.", project.trim())
    } else if is_of_poetry {
        "Poetry made it for one of your projects.".into()
    } else {
        "It lies in a hidden folder, so it belongs to a program or to a project elsewhere.".into()
    };
    found.evidence.push(owner);
}

/// The environments that tox or Nox keep for a project.
struct Runner {
    id: &'static str,
    title: &'static str,
    folder: &'static str,
    command: &'static str,
}

impl Runner {
    const TOX: Self = Self {
        id: "tox-environments",
        title: "tox environments",
        folder: ".tox",
        command: "tox",
    };
    const NOX: Self = Self {
        id: "nox-environments",
        title: "Nox environments",
        folder: ".nox",
        command: "nox",
    };

    /// The file next to the folder that tells the tool what to build.
    fn settings(&self, project: DirView<'_>) -> Option<&'static str> {
        if self.command == "nox" {
            return project.has_file("noxfile.py").then_some("noxfile.py");
        }
        if project.has_file("tox.ini") {
            return Some("tox.ini");
        }
        let manifest = project.read_toml("pyproject.toml")?;
        manifest.get("tool")?.get("tox")?;
        Some("pyproject.toml")
    }
}

/// Whether tox or Nox made it: an environment, or one of the files and folders of the runner.
fn is_of_runner(entry: NodeRef<'_>) -> bool {
    let own = [
        ".pkg*/",
        ".tmp/",
        "dist/",
        "log/",
        "tmp/",
        ".gitignore",
        ".package.lock",
        ".tox-info.json",
        "CACHEDIR.TAG",
    ];
    // What is left of an environment that was not made to the end holds only these.
    let unfinished = [".tox-info.json", "file.lock", "log/", "tmp/"];
    is_one_of(entry, &own)
        || entry.kind() == Kind::Directory
            && (entry.child(OsStr::new("pyvenv.cfg")).is_some()
                || entry.child(OsStr::new("conda-meta")).is_some()
                || entry.children().all(|inner| is_one_of(inner, &unfinished)))
}

impl Detector for Runner {
    fn id(&self) -> &'static str {
        self.id
    }

    fn clues(&self) -> &'static [Clue] {
        match self.command {
            "nox" => &[Clue::Named(".nox")],
            _ => &[Clue::Named(".tox")],
        }
    }

    fn inspect(&self, directory: DirView<'_>) -> Option<Recognised> {
        if directory.name() != self.folder {
            return None;
        }
        let project = directory.parent()?;
        let settings = self.settings(project)?;
        let environments: Vec<_> = directory
            .directories()
            .filter(|environment| environment.has_file("pyvenv.cfg"))
            .collect();
        if environments.is_empty() {
            return None;
        }
        let mut found = Recognised::new(self.title, Group::Dependencies, Ecosystem::Python);
        found.evidence = vec![
            "It holds environments with pyvenv.cfg.".into(),
            format!("{settings} is next to it."),
        ];
        if lockfile(project).is_none() && !all_pinned(project, &requirement_files(project)) {
            let detail = "No file fixes the versions, so a new run can bring others.";
            found.issues.push(Issue::new(IssueKind::NoLockfile, detail));
        }
        let root = project.node().path();
        let mut local = Vec::new();
        for &environment in &environments {
            // The project itself, also as the package that was built from it for the tests.
            local.extend(local_packages(environment, |path, _| {
                path.starts_with(&root)
            }));
            found.installed.extend(installed(environment));
            found.review.extend(extras(environment));
            found
                .review
                .extend(foreign_packages(environment, &BTreeSet::new()));
            found.shares_blocks |= environment
                .read_text("pyvenv.cfg")
                .is_some_and(|settings| setting(&settings, "uv").is_some());
        }
        local.sort_unstable();
        local.dedup();
        found.issues.extend(local_issue(&local));
        found
            .review
            .extend(strangers(directory, self.command, is_of_runner));
        found.restoration = Restoration {
            command: Some(self.command.into()),
            downloads: true,
        };
        Some(found)
    }
}

/// A detector of a cache or an installation, which only differ in what they look at.
struct ByLayout {
    id: &'static str,
    clue: &'static [Clue],
    inspect: fn(DirView<'_>) -> Option<Recognised>,
}

impl Detector for ByLayout {
    fn id(&self) -> &'static str {
        self.id
    }

    fn clues(&self) -> &'static [Clue] {
        self.clue
    }

    fn inspect(&self, directory: DirView<'_>) -> Option<Recognised> {
        (self.inspect)(directory)
    }
}

/// Says what lies at the top of a cache that its tool does not write there.
fn others(directory: DirView<'_>, tool: &str, own: &[&str]) -> Vec<String> {
    strangers(directory, tool, |entry| is_one_of(entry, own))
        .into_iter()
        .collect()
}

/// A cache that its tool fills again by itself.
fn cache(title: &'static str, evidence: &str, cleanup: Option<&str>) -> Recognised {
    let mut found = Recognised::new(title, Group::Cache, Ecosystem::Python);
    found.evidence = vec![evidence.into()];
    found.restoration.downloads = true;
    found.cleanup = cleanup.map(Into::into);
    found
}

fn has_any(directory: DirView<'_>, names: &[&str]) -> bool {
    names.iter().any(|name| directory.directory(name).is_some())
}

const PIP_CACHE: ByLayout = ByLayout {
    id: "pip-cache",
    clue: &[Clue::Holds("selfcheck")],
    inspect: pip_cache,
};

fn pip_cache(directory: DirView<'_>) -> Option<Recognised> {
    if directory.directory("selfcheck").is_none() || !has_any(directory, &["http-v2", "http"]) {
        return None;
    }
    let evidence = "It holds the folders of pip's downloads and version checks.";
    let mut found = cache("pip cache", evidence, Some("pip cache purge"));
    let own = ["http", "http-v2", "selfcheck", "wheels", "CACHEDIR.TAG"];
    let mut others: Vec<_> = directory
        .node()
        .children()
        .filter(|entry| !own.iter().any(|own| entry.name() == OsStr::new(own)))
        .map(|entry| entry.name().display().to_string())
        .collect();
    others.sort_unstable();
    found.review.extend(also_holds(&others, "pip"));
    Some(found)
}

const PIPENV_CACHE: ByLayout = ByLayout {
    id: "pipenv-cache",
    clue: &[Clue::Named("pipenv")],
    inspect: pipenv_cache,
};

fn pipenv_cache(directory: DirView<'_>) -> Option<Recognised> {
    // A source folder of Pipenv has the name, but not these.
    if directory.name() != "pipenv"
        || !has_any(directory, &["http-v2", "http"])
        || !has_any(directory, &["wheels", "hashes", "hash-cache"])
    {
        return None;
    }
    let evidence = "It holds the folders of Pipenv's downloads.";
    let mut found = cache("Pipenv cache", evidence, Some("pipenv --clear"));
    let own = [
        "hash-cache/",
        "hashes/",
        "http/",
        "http-v2/",
        "locks/",
        "selfcheck/",
        "wheels/",
        "depcache-*.json",
        "CACHEDIR.TAG",
    ];
    found.review = others(directory, "Pipenv", &own);
    Some(found)
}

const UV_CACHE: ByLayout = ByLayout {
    id: "uv-cache",
    clue: &[Clue::Holds("CACHEDIR.TAG")],
    inspect: uv_cache,
};

/// Whether uv made it: its marks, or a folder with the number of its layout, such as `wheels-v5`.
fn is_of_uv(entry: NodeRef<'_>) -> bool {
    const BUCKETS: [&str; 17] = [
        "archive",
        "archive-metadata",
        "binaries",
        "built-wheels",
        "builds",
        "environments",
        "files",
        "flat-index",
        "git",
        "installers",
        "interpreter",
        "osv",
        "python",
        "sdists",
        "simple",
        "wheels",
        "bin",
    ];
    let is_bucket = entry.kind() == Kind::Directory
        && entry.name().to_str().is_some_and(|name| {
            name.starts_with(".tmp")
                || name.rsplit_once("-v").is_some_and(|(bucket, number)| {
                    BUCKETS.contains(&bucket) && number.parse::<u32>().is_ok()
                })
        });
    is_bucket || is_one_of(entry, &[".gitignore", ".lock", "CACHEDIR.TAG"])
}

fn uv_cache(directory: DirView<'_>) -> Option<Recognised> {
    const PARTS: [&str; 6] = [
        "archive-v",
        "builds-v",
        "interpreter-v",
        "sdists-v",
        "simple-v",
        "wheels-v",
    ];
    // uv numbers the layout of each part.
    let parts = directory
        .directories()
        .filter(|part| PARTS.iter().any(|prefix| part.name().starts_with(prefix)))
        .count();
    if parts < 2 || !directory.has_file("CACHEDIR.TAG") {
        return None;
    }
    let evidence = "It holds CACHEDIR.TAG and the numbered folders of uv's cache.";
    let mut found = cache("uv cache", evidence, Some("uv cache clean"));
    found.shares_blocks = true;
    found.review = strangers(directory, "uv", is_of_uv).into_iter().collect();
    Some(found)
}

/// The downloads of Poetry. The folder around them holds its environments too, so it is not one
/// finding.
const POETRY_CACHE: ByLayout = ByLayout {
    id: "poetry-cache",
    clue: &[Clue::Within("pypoetry")],
    inspect: poetry_cache,
};

fn poetry_cache(directory: DirView<'_>) -> Option<Recognised> {
    if directory.parent()?.name() != "pypoetry" {
        return None;
    }
    let mut review = Vec::new();
    let cleanup = match directory.name() {
        "cache" => {
            let repositories = directory.directory("repositories")?;
            review = others(directory, "Poetry", &["repositories/", "CACHEDIR.TAG"]);
            // Poetry looks for a folder with exactly this name.
            repositories
                .directory("PyPI")
                .map(|_| "poetry cache clear --all PyPI")
        }
        "artifacts" => {
            // Sorted by the first two digits of a hash.
            let is_hash = |part: DirView<'_>| {
                let name = part.name();
                name.len() == 2 && name.bytes().all(|byte| byte.is_ascii_hexdigit())
            };
            let mut parts = directory.directories().peekable();
            parts.peek()?;
            if !parts.all(is_hash) {
                return None;
            }
            review.extend(strangers(directory, "Poetry", |entry| {
                entry.kind() == Kind::Directory
            }));
            None
        }
        _ => return None,
    };
    let evidence = "It is laid out like the downloads of Poetry.";
    let mut found = cache("Poetry cache", evidence, cleanup);
    found.review = review;
    Some(found)
}

const PDM_CACHE: ByLayout = ByLayout {
    id: "pdm-cache",
    clue: &[Clue::Named("pdm")],
    inspect: pdm_cache,
};

fn pdm_cache(directory: DirView<'_>) -> Option<Recognised> {
    if directory.name() != "pdm"
        || directory.directory("metadata").is_none()
        || !has_any(directory, &["http", "wheels", "hashes"])
    {
        return None;
    }
    let evidence = "It holds the folders of PDM's cache.";
    let mut found = cache("PDM cache", evidence, Some("pdm cache clear"));
    let own = [
        "hashes/",
        "http/",
        "metadata/",
        "packages/",
        "plugins/",
        "python/",
        "selfcheck/",
        "wheels/",
        "CACHEDIR.TAG",
    ];
    found.review = others(directory, "PDM", &own);
    if directory.directory("packages").is_some() {
        let reason = "Environments can link to the packages in it.";
        found.review.push(reason.into());
    }
    Some(found)
}

/// An installation of Python that a tool manages.
fn installation(
    directory: DirView<'_>,
    evidence: &str,
    tool: &str,
    version: Option<&str>,
) -> Option<Recognised> {
    let library = directory.directory("lib")?;
    directory.directory("bin")?;
    library
        .directories()
        .find(|python| python.name().starts_with("python") || python.name().starts_with("pypy"))?;
    let mut found = Recognised::new("Python installation", Group::Toolchain, Ecosystem::Python);
    found.evidence = vec![evidence.into()];
    found.installed = version
        .filter(|version| version.starts_with(|c: char| c.is_ascii_digit()))
        .map(|version| Installed {
            name: "Python",
            version: version.into(),
        })
        .into_iter()
        .collect();
    found
        .review
        .extend(packages::added_to_installation(library));
    let name = directory.name();
    if is_plain_word(name) {
        found.restoration = Restoration {
            command: Some(format!("{tool} install {name}")),
            downloads: true,
        };
        found.cleanup = Some(format!("{tool} uninstall {name}"));
    }
    Some(found)
}

const UV_PYTHON: ByLayout = ByLayout {
    id: "uv-python",
    clue: &[Clue::Within("python")],
    inspect: uv_python,
};

fn uv_python(directory: DirView<'_>) -> Option<Recognised> {
    let store = directory.parent()?;
    if store.name() != "python" || store.parent()?.name() != "uv" {
        return None;
    }
    // For example `cpython-3.12.4-linux-x86_64-gnu`.
    let mut parts = directory.name().split('-');
    if !matches!(parts.next()?, "cpython" | "pypy" | "graalpy") {
        return None;
    }
    let version = parts.next()?.split('+').next();
    let evidence = "It lies where uv installs Python, and is named like its installations.";
    installation(directory, evidence, "uv python", version)
}

const PYENV_PYTHON: ByLayout = ByLayout {
    id: "pyenv-python",
    clue: &[Clue::Within("versions")],
    inspect: pyenv_python,
};

fn pyenv_python(directory: DirView<'_>) -> Option<Recognised> {
    let versions = directory.parent()?;
    // pyenv's `shims` next to `versions`. Other version managers have them too, but not `lib/python`.
    if versions.name() != "versions" || versions.parent()?.directory("shims").is_none() {
        return None;
    }
    let evidence = "It lies in the versions of pyenv, next to its shims.";
    let mut found = installation(directory, evidence, "pyenv", Some(directory.name()))?;
    if directory
        .directory("envs")
        .is_some_and(|environments| environments.directories().next().is_some())
    {
        let reason = "It holds environments that were made with it.";
        found.review.push(reason.into());
    }
    Some(found)
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::symlink;

    use super::super::testing::Sample;
    use super::super::{AnalysisOptions, Risk};
    use super::*;

    /// A `pyvenv.cfg` whose `home` is there on every system.
    const SETTINGS: &str = "home = /\nversion = 3.12.4\n";

    fn only(files: &[(&str, &str)]) -> Vec<(String, Recognised)> {
        Sample::new(files)
            .recognise(DETECTORS)
            .into_iter()
            .collect()
    }

    fn kinds(found: &Recognised) -> Vec<IssueKind> {
        found.issues.iter().map(|issue| issue.kind).collect()
    }

    #[test]
    fn an_environment_is_recognised_by_its_settings_and_not_by_its_name() {
        let found = only(&[
            ("web-app/pyproject.toml", ""),
            ("web-app/uv.lock", ""),
            ("web-app/env 1/pyvenv.cfg", "home = /\nuv = 0.9.0\n"),
            (
                "web-app/env 1/lib/python3.12/site-packages/torch-2.5.0.dist-info/RECORD",
                "torch-2.5.0.dist-info/RECORD,,\n",
            ),
            // Near misses: the name alone, and settings without a `home`.
            ("ml-lab/venv/bin/python", ""),
            ("ml-lab/.venv/pyvenv.cfg", "version = 3.12.4\n"),
        ]);
        let [(path, environment)] = &found[..] else {
            panic!("{found:?}");
        };
        assert_eq!(path, "web-app/env 1");
        assert_eq!(environment.group, Group::Dependencies);
        assert_eq!((environment.issues.len(), environment.review.len()), (0, 0));
        assert_eq!(environment.restoration.command.as_deref(), Some("uv sync"));
        assert!(environment.shares_blocks);
        assert_eq!(environment.installed[0].name, "PyTorch");
        assert_eq!(environment.installed[0].version, "2.5.0");
    }

    /// The files around an environment, and the issues that follow.
    type Case = (
        &'static [(&'static str, &'static str)],
        &'static [IssueKind],
    );

    #[test]
    fn what_cannot_be_installed_again_is_said() {
        use IssueKind::{NoLockfile, NoManifest};
        let cases: [Case; 7] = [
            (&[], &[NoManifest, NoLockfile]),
            (&[("app/pyproject.toml", "")], &[NoLockfile]),
            (
                &[(
                    "app/requirements.txt",
                    "a==1.0 # pinned\nb==2 \\\n  --hash=sha256:0\n",
                )],
                &[],
            ),
            (
                &[("app/requirements.txt", "a>=1.0; python_version == '3'\n")],
                &[NoLockfile],
            ),
            (
                &[
                    ("app/requirements.txt", "a\n"),
                    ("app/requirements-dev.txt", "b==1\n"),
                ],
                &[NoLockfile],
            ),
            (
                &[("app/pyproject.toml", ""), ("uv.lock", "")],
                &[NoLockfile],
            ),
            (
                &[
                    ("app/pyproject.toml", ""),
                    (
                        "pyproject.toml",
                        "[tool.uv.workspace]\nmembers = [\"app\"]\n",
                    ),
                    ("uv.lock", ""),
                ],
                &[],
            ),
        ];
        for (files, expected) in cases {
            let mut all = vec![("app/.venv/pyvenv.cfg", SETTINGS)];
            all.extend_from_slice(files);
            assert_eq!(kinds(&only(&all)[0].1), expected, "{files:?}");
        }
    }

    #[test]
    fn packages_from_this_computer_and_foreign_files_need_a_look() {
        let sample = Sample::new(&[
            ("web-app/requirements.txt", "a==1\n"),
            ("web-app/env/pyvenv.cfg", SETTINGS),
            ("web-app/env/notes.md", "mine"),
            ("web-app/env/share/man/page", ""),
        ]);
        let packages = "web-app/env/lib/python3.12/site-packages";
        let add = |name: &str, url: &str, editable: bool| {
            let origin = format!(r#"{{"url":"{url}","dir_info":{{"editable":{editable}}}}}"#);
            sample.add(
                &format!("{packages}/{name}-1.0.dist-info/direct_url.json"),
                &origin,
            );
        };
        for name in ["web_app", "remote"] {
            sample.add(&format!("{packages}/{name}-1.0.dist-info/RECORD"), "");
        }
        sample.add(
            &format!("{packages}/web_app-1.0.dist-info/METADATA"),
            "Name: web-app\n",
        );
        let project = format!("file://{}/web-app", sample.path().display());
        add("web_app", &project, true);
        sample.add(&format!("{packages}/__editable__.web_app-1.0.pth"), "");
        add("remote", "https://example.org/remote.tar.gz", false);
        let found = sample.recognise(DETECTORS);
        let environment = &found["web-app/env"];
        assert_eq!(kinds(environment), []);
        assert_eq!(
            environment.review,
            ["It also holds notes.md, which Python did not put there."]
        );
        assert_eq!(
            environment.restoration.command.as_deref(),
            Some("python3 -m venv env && env/bin/pip install -r requirements.txt")
        );

        add("shared_lib", "file:///data/shared%20lib", true);
        sample.add(
            &format!("{packages}/old-tool.egg-link"),
            "/data/old-tool\n.",
        );
        sample.add("tools/lint/pyvenv.cfg", SETTINGS);
        sample.add("tools/lint/uv-receipt.toml", "");
        sample.add(
            "tools/lint/lib/python3.12/site-packages/lint-1.0.dist-info/direct_url.json",
            r#"{"url":"file:///data/lint"}"#,
        );
        let found = sample.recognise(DETECTORS);
        // Its name would fetch something else.
        assert_eq!(found["tools/lint"].restoration.command, None);
        let issues = &found["web-app/env"].issues;
        assert_eq!(issues[0].kind, IssueKind::LocalPackages);
        assert_eq!(
            issues[0].detail,
            "old-tool and 1 more were installed from this computer."
        );
    }

    #[test]
    fn a_missing_interpreter_is_followed_through_the_links() {
        let sample = Sample::new(&[
            ("app/.venv/pyvenv.cfg", SETTINGS),
            ("app/.venv/bin/", ""),
            ("lib/.venv/pyvenv.cfg", "home = /data/no-such-python/bin\n"),
            ("cli/.venv/pyvenv.cfg", SETTINGS),
            ("cli/.venv/bin/python", "a copy"),
        ]);
        let bin = sample.path().join("app/.venv/bin");
        let gone = sample.path().join("gone/python3.8");
        symlink("python3", bin.join("python")).unwrap();
        symlink(&gone, bin.join("python3")).unwrap();
        let found = sample.recognise(DETECTORS);
        assert_eq!(found["app/.venv"].issues[0].kind, IssueKind::Broken);
        assert_eq!(
            found["app/.venv"].issues[0].detail,
            format!(
                "The Python that it was made with is gone: {}.",
                gone.display()
            )
        );
        assert_eq!(found["lib/.venv"].issues[0].kind, IssueKind::Broken);
        assert!(!kinds(&found["cli/.venv"]).contains(&IssueKind::Broken));
    }

    #[test]
    fn an_environment_in_a_hidden_folder_is_a_tool_and_says_whose() {
        let sample = Sample::new(&[
            (".local/share/uv/tools/cli-tool/pyvenv.cfg", SETTINGS),
            (".local/share/uv/tools/cli-tool/uv-receipt.toml", ""),
            ("tools/cli-tool/pyvenv.cfg", SETTINGS),
            ("tools/cli-tool/pipx_metadata.json", "{}"),
            ("old/venv/pyvenv.cfg", "home = C:\\Python312\n"),
            ("old/venv/Scripts/", ""),
            ("old/venv/Lib/", ""),
            (".local/share/virtualenvs/web-app-x1/pyvenv.cfg", SETTINGS),
            (
                ".local/share/virtualenvs/web-app-x1/.project",
                "/data/web-app\n",
            ),
        ]);
        let found = sample.recognise(&[&Environment]);
        // Without a repository around them, tools in hidden folders still count.
        assert_eq!(found.len(), 4);
        // Also where no hidden folder says so.
        assert_eq!(found["tools/cli-tool"].group, Group::Toolchain);
        assert_eq!(
            found["old/venv"].review,
            ["It was made on Windows, so what is in it cannot be checked."]
        );
        let tool = &found[".local/share/uv/tools/cli-tool"];
        assert_eq!(tool.group, Group::Toolchain);
        assert_eq!(tool.cleanup.as_deref(), Some("uv tool uninstall cli-tool"));
        assert_eq!(tool.evidence[1], "uv installed it as a tool: cli-tool.");
        let other = &found[".local/share/virtualenvs/web-app-x1"];
        assert_eq!(
            other.evidence[1],
            "It belongs to the project in /data/web-app."
        );
    }

    #[test]
    fn low_needs_a_manifest_and_a_lockfile() {
        let sample = Sample::new(&[
            ("web-app/pyproject.toml", ""),
            ("web-app/poetry.lock", ""),
            ("web-app/.venv/pyvenv.cfg", SETTINGS),
            ("ml-lab/.venv/pyvenv.cfg", SETTINGS),
        ]);
        let analysis = sample.analyse(&AnalysisOptions::default());
        let risk = |path: &str| {
            let path = sample.path().join(path);
            analysis
                .findings
                .iter()
                .find(|f| f.path == path)
                .unwrap()
                .risk
        };
        assert_eq!(risk("web-app/.venv"), Risk::Low);
        assert_eq!(risk("ml-lab/.venv"), Risk::Review);
    }

    #[test]
    fn test_environments_need_their_settings_and_an_environment() {
        let found = only(&[
            ("web-app/tox.ini", ""),
            ("web-app/.tox/py312/pyvenv.cfg", SETTINGS),
            ("web-app/.tox/py312/log/1.log", ""),
            ("ml-lab/noxfile.py", ""),
            ("ml-lab/uv.lock", ""),
            ("ml-lab/.nox/tests/pyvenv.cfg", SETTINGS),
            // Settings without an environment, and the other way round.
            ("empty/tox.ini", ""),
            ("empty/.tox/log/", ""),
            ("cli-tool/.nox/notes", ""),
        ]);
        let [(nox_path, nox), (tox_path, tox)] = &found[..] else {
            panic!("{found:?}");
        };
        assert_eq!(
            (nox_path.as_str(), tox_path.as_str()),
            ("ml-lab/.nox", "web-app/.tox")
        );
        assert_eq!(
            (nox.title, tox.title),
            ("Nox environments", "tox environments")
        );
        assert_eq!(kinds(nox), []);
        assert_eq!(kinds(tox), [IssueKind::NoLockfile]);
        assert_eq!(tox.restoration.command.as_deref(), Some("tox"));
    }

    #[test]
    fn caches_are_recognised_by_what_is_in_them() {
        let found = only(&[
            (".cache/pip/http-v2/", ""),
            (".cache/pip/selfcheck/", ""),
            (".cache/pipenv/http-v2/", ""),
            (".cache/pipenv/selfcheck/", ""),
            (".cache/pipenv/wheels/", ""),
            (".cache/uv/CACHEDIR.TAG", ""),
            (".cache/uv/interpreter-v4/", ""),
            (".cache/uv/sdists-v9/", ""),
            (".cache/pdm/metadata/", ""),
            (".cache/pdm/http/", ""),
            (".cache/pdm/packages/", ""),
            (".cache/pypoetry/cache/repositories/PyPI/", ""),
            (".cache/pypoetry/artifacts/0a/", ""),
            // Only the names.
            ("data/pip/selfcheck/", ""),
            ("data/uv/CACHEDIR.TAG", ""),
            ("data/pipenv/wheels/", ""),
            ("data/pdm/http/", ""),
            ("data/pypoetry/cache/", ""),
            ("data/pypoetry/artifacts/release/", ""),
        ]);
        let titles: Vec<_> = found
            .iter()
            .map(|(path, found)| (path.as_str(), found.title, found.review.len()))
            .collect();
        assert_eq!(
            titles,
            [
                (".cache/pdm", "PDM cache", 1),
                (".cache/pip", "pip cache", 0),
                (".cache/pipenv", "Pipenv cache", 0),
                (".cache/pypoetry/artifacts", "Poetry cache", 0),
                (".cache/pypoetry/cache", "Poetry cache", 0),
                (".cache/uv", "uv cache", 0),
            ]
        );
    }

    #[test]
    fn what_does_not_fit_a_cache_or_the_folder_of_a_runner_is_said() {
        let sample = Sample::new(&[
            ("web-app/tox.ini", ""),
            ("web-app/.tox/py312/pyvenv.cfg", SETTINGS),
            ("web-app/.tox/py312/file.lock", ""),
            ("web-app/.tox/broken/log/1.log", ""),
            ("web-app/.tox/.pkg/dist/a", ""),
            ("web-app/.tox/CACHEDIR.TAG", ""),
            ("web-app/.tox/thesis/chapter", ""),
            ("ml-lab/noxfile.py", ""),
            ("ml-lab/.nox/tests/pyvenv.cfg", SETTINGS),
            ("ml-lab/.nox/results.csv", ""),
            (".cache/pipenv/http-v2/", ""),
            (".cache/pipenv/wheels/", ""),
            (".cache/pipenv/results.csv", ""),
            (".cache/uv/CACHEDIR.TAG", ""),
            (".cache/uv/.lock", ""),
            (".cache/uv/archive-v0/", ""),
            (".cache/uv/sdists-v9/", ""),
            (".cache/uv/thesis/chapter", ""),
            (".cache/pdm/metadata/", ""),
            (".cache/pdm/http/", ""),
            (".cache/pdm/results.csv", ""),
            (".cache/pypoetry/cache/repositories/PyPI/", ""),
            (".cache/pypoetry/cache/results.csv", ""),
            (".cache/pypoetry/artifacts/0a/", ""),
            (".cache/pypoetry/artifacts/results.csv", ""),
        ]);
        let found = sample.recognise(DETECTORS);
        for (path, name, tool) in [
            ("web-app/.tox", "thesis", "tox"),
            ("ml-lab/.nox", "results.csv", "nox"),
            (".cache/pipenv", "results.csv", "Pipenv"),
            (".cache/uv", "thesis", "uv"),
            (".cache/pdm", "results.csv", "PDM"),
            (".cache/pypoetry/cache", "results.csv", "Poetry"),
            (".cache/pypoetry/artifacts", "results.csv", "Poetry"),
        ] {
            let expected = format!("It also holds {name}, which {tool} did not put there.");
            assert_eq!(found[path].review, [expected], "{path}");
        }
    }

    #[test]
    fn installations_of_uv_and_pyenv_are_tools_with_a_version() {
        let found = only(&[
            ("uv/python/cpython-3.12.4-linux-x86_64-gnu/bin/", ""),
            (
                "uv/python/cpython-3.12.4-linux-x86_64-gnu/lib/python3.12/",
                "",
            ),
            ("pyenv/shims/", ""),
            ("pyenv/versions/3.11.9/bin/", ""),
            ("pyenv/versions/3.11.9/lib/python3.11/", ""),
            ("pyenv/versions/3.11.9/envs/web-app/", ""),
            // Another version manager.
            ("rbenv/shims/", ""),
            ("rbenv/versions/3.3.0/bin/", ""),
            ("rbenv/versions/3.3.0/lib/ruby/", ""),
        ]);
        let got: Vec<_> = found
            .iter()
            .map(|(_, found)| {
                assert_eq!(found.group, Group::Toolchain);
                (found.installed[0].version.as_str(), found.review.len())
            })
            .collect();
        assert_eq!(got, [("3.11.9", 1), ("3.12.4", 0)]);
    }
}
