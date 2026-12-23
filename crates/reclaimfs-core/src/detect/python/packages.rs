//! What lies among the packages of an environment although no package brought it, and what was changed
//! in a package after it was installed.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use super::super::strangers::also_holds;
use super::super::view::DirView;
use crate::tree::{Kind, NodeRef};

/// How much later than the list of its package a file may be written. The list is written last, so
/// this is only for clocks and copies that are not exact.
const SLACK_SECONDS: i64 = 60;

/// What installers put into `site-packages` without listing it in any package.
const OWN: [&str; 6] = [
    "__pycache__",
    "_virtualenv.py",
    "_virtualenv.pth",
    "distutils-precedence.pth",
    "pipx_shared.pth",
    "easy-install.pth",
];

/// What the packages say is theirs.
#[derive(Default)]
struct Listed {
    /// Below `site-packages`, the entry and when the newest list that names it was written.
    packages: BTreeMap<String, i64>,
    /// Names in `bin`.
    programs: BTreeSet<String>,
    /// Entries above `site-packages`, as paths below the environment.
    above: BTreeSet<String>,
    /// The names of the distributions, lower case and with `_` for `-` and `.`.
    names: BTreeSet<String>,
    /// Distributions that do not say which files are theirs.
    unlisted: Vec<String>,
}

/// Says what in `site-packages` and `bin` of an environment no package brought there. `known` holds
/// files that something else notes, as paths below the environment.
pub(in super::super) fn foreign_packages(
    environment: DirView<'_>,
    known: &BTreeSet<String>,
) -> Vec<String> {
    let mut listed = Listed::default();
    let mut all = Vec::new();
    for lib in ["lib", "lib64"] {
        let Some(library) = environment.directory(lib) else {
            continue;
        };
        for python in library.directories() {
            let Some(packages) = python.directory("site-packages") else {
                continue;
            };
            let base = format!("{lib}/{}", python.name());
            read_lists(packages, &base, &mut listed);
            all.push((base, python, packages));
        }
    }
    if all.is_empty() {
        return Vec::new();
    }
    for file in known {
        let mut parts = file.split('/');
        match (parts.next(), parts.next(), parts.next(), parts.next()) {
            (Some("bin"), Some(name), None, _) => {
                listed.programs.insert(name.into());
            }
            (Some("lib" | "lib64"), Some(_), Some("site-packages"), Some(name)) => {
                listed.packages.entry(name.into()).or_insert(i64::MAX);
            }
            _ => {}
        }
    }

    let mut reasons = Vec::new();
    listed.unlisted.sort_unstable();
    listed.unlisted.retain(|name| {
        // Conda notes the files of its own packages elsewhere.
        known.is_empty() || !listed.names.contains(name)
    });
    if let Some(first) = listed.unlisted.first() {
        // Its files cannot be told from those of a person, so nothing else is named.
        reasons.push(format!(
            "Nothing lists the files of {first}, so what you added cannot be told apart."
        ));
        return reasons;
    }

    let mut strangers = Vec::new();
    let mut changed = Vec::new();
    for (base, python, packages) in all {
        for entry in packages.node().children() {
            let name = entry.name().to_string_lossy();
            match listed.packages.get(name.as_ref()) {
                Some(&written) => newer(
                    entry,
                    written,
                    &format!("site-packages/{name}"),
                    &mut changed,
                ),
                // A link holds nothing that goes with it.
                None if entry.kind() == Kind::Symlink || is_own(entry, &listed) => {}
                None => strangers.push(format!("site-packages/{name}")),
            }
        }
        // Conda keeps the whole of Python there.
        if known.is_empty() {
            let beside = python
                .node()
                .children()
                .filter(|entry| entry.name() != "site-packages")
                .map(|entry| (entry, format!("{base}/{}", entry.name().to_string_lossy())));
            strangers.extend(
                beside
                    .filter(|(entry, path)| {
                        entry.kind() != Kind::Symlink && !listed.above.contains(path)
                    })
                    .map(|(_, path)| path),
            );
        }
    }
    if let Some(bin) = environment.directory("bin") {
        strangers.extend(
            bin.node()
                .children()
                .filter(|entry| entry.kind() != Kind::Symlink)
                .map(|entry| entry.name().to_string_lossy())
                .filter(|name| !listed.programs.contains(name.as_ref()) && !is_of_venv(name))
                .map(|name| format!("bin/{name}")),
        );
    }
    strangers.sort_unstable();
    strangers.dedup();
    reasons.extend(also_holds(&strangers, "Python"));
    changed.sort_unstable();
    changed.dedup();
    if let Some((first, others)) = changed.split_first() {
        reasons.push(match others.len() {
            0 => format!("{first} was changed after it was installed."),
            count => format!("{first} and {count} more were changed after they were installed."),
        });
    }
    reasons
}

/// The scripts that make an environment, and its interpreters if they are copies.
fn is_of_venv(name: &str) -> bool {
    let is_interpreter = ["python", "pypy"].iter().any(|start| {
        name.strip_prefix(start)
            .is_some_and(|rest| rest.bytes().all(|b| b.is_ascii_digit() || b == b'.'))
    });
    let stem = name.split('.').next().unwrap_or(name);
    is_interpreter
        || name == "__pycache__"
        || name == "activate_this.py"
        || matches!(stem, "activate" | "Activate" | "deactivate" | "pydoc")
}

/// Whether an entry of `site-packages` that no list names is still an installer's.
fn is_own(entry: NodeRef<'_>, listed: &Listed) -> bool {
    let name = entry.name().to_string_lossy();
    let ends = [
        ".dist-info",
        ".egg-info",
        ".egg",
        ".egg-link",
        ".virtualenv",
    ];
    OWN.contains(&name.as_ref())
        || ends.iter().any(|end| name.ends_with(end))
        || name.starts_with("__editable__")
        || name.starts_with("_editable_impl_")
        // What pip renamed while it removed a package, and did not get to remove.
        || name.starts_with('~') && entry.kind() == Kind::Directory
        // The libraries that come with the binary parts of a package.
        || name
            .strip_suffix(".libs")
            .is_some_and(|package| listed.names.contains(&normalised(package)))
}

fn normalised(name: &str) -> String {
    name.to_ascii_lowercase().replace(['-', '.'], "_")
}

/// Notes the files below `entry` that were written after `written`.
fn newer(entry: NodeRef<'_>, written: i64, path: &str, changed: &mut Vec<String>) {
    let latest = written.saturating_add(SLACK_SECONDS);
    let is_source = |file: NodeRef<'_>| {
        let is_compiled = Path::new(file.name())
            .extension()
            .is_some_and(|end| end == "pyc");
        file.kind() == Kind::File && !is_compiled
    };
    if is_source(entry) && entry.modified() > latest {
        changed.push(path.to_owned());
    }
    let mut below = entry.descendants();
    while let Some(file) = below.next() {
        if file.name() == "__pycache__" {
            below.skip_contents();
        } else if is_source(file) && file.modified() > latest {
            let mut parts: Vec<_> = std::iter::once(file)
                .chain(file.ancestors())
                .take_while(|at| at.id() != entry.id())
                .map(|at| at.name().to_string_lossy())
                .collect();
            parts.reverse();
            changed.push(format!("{path}/{}", parts.join("/")));
        }
    }
}

/// Reads what each distribution in `packages` says about its files. `base` is the path of the folder
/// around `packages` below the environment.
fn read_lists(packages: DirView<'_>, base: &str, listed: &mut Listed) {
    for entry in packages.node().children() {
        let Some(name) = entry.name().to_str() else {
            continue;
        };
        if let Some(stem) = name.strip_suffix(".dist-info") {
            let distribution = stem.split('-').next().unwrap_or(stem);
            listed.names.insert(normalised(distribution));
            let folder = packages.directory(name);
            let record = folder.and_then(|folder| {
                let written = folder.child("RECORD")?.modified();
                Some((folder.read_text("RECORD")?, written))
            });
            let Some((record, written)) = record else {
                listed.unlisted.push(normalised(distribution));
                continue;
            };
            for line in record.lines() {
                note(first_field(line), written, base, listed);
            }
        } else if name.ends_with(".egg-info") {
            read_egg(packages, name, base, listed);
        }
    }
}

/// The path at the start of a line of `RECORD`, which is in quotes if it holds a comma.
fn first_field(line: &str) -> &str {
    match line.strip_prefix('"') {
        Some(quoted) => quoted.split('"').next().unwrap_or_default(),
        None => line.split(',').next().unwrap_or_default(),
    }
}

/// Notes one path of a list, which starts at `site-packages`.
fn note(path: &str, written: i64, base: &str, listed: &mut Listed) {
    if let Some(program) = path.strip_prefix("../../../bin/") {
        listed.programs.insert(program.into());
    } else if let Some(beside) = path.strip_prefix("../") {
        if !beside.starts_with("../") {
            let first = beside.split('/').next().unwrap_or(beside);
            listed.above.insert(format!("{base}/{first}"));
        }
    } else {
        let first = path.split('/').next().unwrap_or(path);
        if let Some(latest) = listed.packages.get_mut(first) {
            *latest = written.max(*latest);
        } else if !first.is_empty() {
            listed.packages.insert(first.into(), written);
        }
    }
}

/// An older kind of list: the names in `top_level.txt`, or the files in `installed-files.txt`. The
/// times say nothing here.
fn read_egg(packages: DirView<'_>, name: &str, base: &str, listed: &mut Listed) {
    let distribution = name.split('-').next().unwrap_or(name);
    let distribution = normalised(distribution.trim_end_matches(".egg_info"));
    listed.names.insert(distribution.clone());
    let folder = packages.directory(name);
    let read = |file| folder.and_then(|folder| folder.read_text(file));
    let files = read("installed-files.txt");
    let top_level = read("top_level.txt");
    if files.is_none() && top_level.is_none() {
        listed.unlisted.push(distribution);
        return;
    }
    for path in files.iter().flat_map(|files| files.lines()) {
        // These paths start in the folder of the list.
        let path = path.strip_prefix("../").unwrap_or(path);
        note(path, i64::MAX, base, listed);
    }
    for module in top_level.iter().flat_map(|names| names.lines()) {
        let module = module.trim();
        for entry in packages.node().children() {
            let found = entry.name().to_str();
            if let Some(found) = found.filter(|found| found.split('.').next() == Some(module)) {
                listed.packages.insert(found.into(), i64::MAX);
            }
        }
    }
    let entry_points = read("entry_points.txt").unwrap_or_default();
    listed.programs.extend(
        entry_points
            .lines()
            .filter_map(|line| Some(line.split_once('=')?.0.trim().to_owned())),
    );
}

/// Says which packages were installed into an installation of Python besides what it comes with.
/// `library` is its `lib`.
pub(super) fn added_to_installation(library: DirView<'_>) -> Option<String> {
    let comes_with = [
        "pip",
        "setuptools",
        "wheel",
        "cffi",
        "greenlet",
        "hpy",
        "readline",
    ];
    let mut names: Vec<_> = library
        .directories()
        .filter_map(|python| python.directory("site-packages"))
        .flat_map(DirView::directories)
        .filter_map(|folder| folder.name().strip_suffix(".dist-info")?.split('-').next())
        .filter(|name| !comes_with.contains(&name.to_ascii_lowercase().as_str()))
        .map(str::to_owned)
        .collect();
    names.sort_unstable();
    names.dedup();
    let (first, others) = names.split_first()?;
    Some(match others.len() {
        0 => format!("{first} was installed into it and would go too."),
        count => format!("{first} and {count} more were installed into it and would go too."),
    })
}

#[cfg(test)]
mod tests {
    use std::fs::File;
    use std::os::unix::fs::symlink;
    use std::time::{Duration, SystemTime};

    use super::super::super::testing::Sample;
    use super::*;

    const PACKAGES: &str = "env/lib/python3.12/site-packages";

    /// An environment with one package, which has a script, a manual page and a file with a comma.
    fn environment() -> Sample {
        let sample = Sample::new(&[("env/bin/activate", ""), ("env/bin/tool", "")]);
        let record = "a/__init__.py,sha256=0,1\n\"a/x,y.py\",,\n../../../bin/tool,,\n\
            ../../../share/man/man1/a.1,,\na.libs.pth,,\n";
        for (path, text) in [
            ("a-1.0.dist-info/RECORD", record),
            ("a/__init__.py", ""),
            ("a/x,y.py", ""),
            ("a/__pycache__/x.pyc", ""),
            ("a.libs/lib.so", ""),
            ("_virtualenv.py", ""),
            ("__editable__.web_app-1.0.pth", ""),
        ] {
            sample.add(&format!("{PACKAGES}/{path}"), text);
        }
        symlink("/usr/bin/python3", sample.path().join("env/bin/python")).unwrap();
        sample
    }

    fn said(sample: &Sample, known: &[&str]) -> Vec<String> {
        let scan = sample.scan();
        let environment = DirView::new(scan.tree.root()).directory("env").unwrap();
        let known = known.iter().map(|&path| path.to_owned()).collect();
        foreign_packages(environment, &known)
    }

    #[test]
    fn what_no_package_lists_is_named() {
        let sample = environment();
        assert_eq!(said(&sample, &[]), [""; 0]);
        sample.add(&format!("{PACKAGES}/my_code.py"), "");
        sample.add("env/bin/backup.sh", "");
        sample.add("env/lib/python3.12/notes.txt", "");
        assert_eq!(
            said(&sample, &[]),
            ["It also holds bin/backup.sh and 2 more, which Python did not put there."]
        );
    }

    #[test]
    #[expect(
        clippy::disallowed_methods,
        reason = "dates a file that this test made"
    )]
    fn a_file_changed_after_the_install_is_named() {
        let sample = environment();
        let record = sample
            .path()
            .join(format!("{PACKAGES}/a-1.0.dist-info/RECORD"));
        let hour_ago = SystemTime::now() - Duration::from_secs(3600);
        File::open(record).unwrap().set_modified(hour_ago).unwrap();
        assert_eq!(
            said(&sample, &[]),
            ["site-packages/a/__init__.py and 1 more were changed after they were installed."]
        );
    }

    #[test]
    fn without_a_list_of_one_package_nothing_is_taken_for_foreign() {
        let sample = environment();
        sample.add(&format!("{PACKAGES}/b-2.0.dist-info/METADATA"), "");
        sample.add(&format!("{PACKAGES}/b/__init__.py"), "");
        assert_eq!(
            said(&sample, &[]),
            ["Nothing lists the files of b, so what you added cannot be told apart."]
        );
    }

    #[test]
    fn old_lists_and_those_of_conda_count() {
        let sample = environment();
        for (path, text) in [
            ("old-1.0.egg-info/top_level.txt", "old\n"),
            (
                "old-1.0.egg-info/entry_points.txt",
                "[console_scripts]\nold-run = old:main\n",
            ),
            ("old/__init__.py", ""),
            ("conda_made/__init__.py", ""),
        ] {
            sample.add(&format!("{PACKAGES}/{path}"), text);
        }
        sample.add("env/bin/old-run", "");
        sample.add("env/bin/openssl", "");
        let known = [
            "bin/openssl",
            "lib/python3.12/site-packages/conda_made/__init__.py",
        ];
        assert_eq!(said(&sample, &known), [""; 0]);
    }

    #[test]
    fn packages_added_to_an_installation_are_named() {
        let sample = Sample::new(&[
            ("lib/python3.12/site-packages/pip-1.0.dist-info/", ""),
            ("lib/python3.12/site-packages/requests-2.0.dist-info/", ""),
        ]);
        let scan = sample.scan();
        let library = DirView::new(scan.tree.root()).directory("lib").unwrap();
        assert_eq!(
            added_to_installation(library).as_deref(),
            Some("requests was installed into it and would go too.")
        );
    }
}
