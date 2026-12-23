//! Recognises the caches of Go, its downloaded toolchains and vendored packages.

use super::finding::{
    Ecosystem, Group, Installed, Issue, IssueKind, Recognised, Restoration, is_plain_word,
};
use std::collections::HashSet;

use super::strangers::{Verdict, also_holds, foreign_below, is_hex, is_one_of, path_from, text};
use super::view::DirView;
use super::{Clue, Detector};
use crate::tree::Kind;

pub(super) const DETECTORS: &[&dyn Detector] = &[&Modules, &BuildCache, &Sdk, &Vendor];

fn cache(title: &'static str, evidence: &str, command: &str) -> Recognised {
    let mut found = Recognised::new(title, Group::Cache, Ecosystem::Go);
    found.evidence = vec![evidence.into()];
    found.cleanup = Some(command.into());
    found
}

/// The modules that Go downloaded. Go makes its directories read-only on purpose.
struct Modules;

impl Detector for Modules {
    fn id(&self) -> &'static str {
        "go-modules"
    }

    fn clues(&self) -> &'static [Clue] {
        &[Clue::Named("mod")]
    }

    fn inspect(&self, directory: DirView<'_>) -> Option<Recognised> {
        if directory.parent()?.name() != "pkg" {
            return None;
        }
        directory.directory("cache")?.directory("download")?;
        let mut found = cache(
            "Go module cache",
            "It is pkg/mod and holds cache/download, where Go keeps modules.",
            "go clean -modcache",
        );
        found.restoration.downloads = true;
        found
            .review
            .extend(also_holds(&not_in_modules(directory), "Go"));
        Some(found)
    }
}

/// The results of earlier builds.
struct BuildCache;

impl Detector for BuildCache {
    fn id(&self) -> &'static str {
        "go-build-cache"
    }

    fn clues(&self) -> &'static [Clue] {
        &[Clue::Named("go-build")]
    }

    fn inspect(&self, directory: DirView<'_>) -> Option<Recognised> {
        let has_entries = directory.has_file("trim.txt")
            || directory.directories().any(|entry| {
                let name = entry.name();
                name.len() == 2 && name.bytes().all(|byte| byte.is_ascii_hexdigit())
            });
        let readme = directory.read_text("README")?;
        if !has_entries || !readme.contains("cached build artifacts from the Go build system") {
            return None;
        }
        let mut found = cache(
            "Go build cache",
            "Its README says that Go keeps build results in it.",
            "go clean -cache",
        );
        found
            .review
            .extend(also_holds(&not_in_build_cache(directory), "Go"));
        Some(found)
    }
}

/// A Go toolchain that was downloaded next to the installed one, as `golang.org/dl` does.
struct Sdk;

impl Detector for Sdk {
    fn id(&self) -> &'static str {
        "go-sdk"
    }

    fn clues(&self) -> &'static [Clue] {
        &[Clue::Within("sdk")]
    }

    fn inspect(&self, directory: DirView<'_>) -> Option<Recognised> {
        let name = directory.name();
        if !name.starts_with("go1") || !directory.directory("bin")?.has_file("go") {
            return None;
        }
        let file = directory.read_text("VERSION")?;
        let version = file.lines().next()?.strip_prefix("go")?.trim();
        if !version.starts_with("1.") {
            return None;
        }
        let mut found = Recognised::new("Go toolchain", Group::Toolchain, Ecosystem::Go);
        found.evidence = vec!["It holds bin/go, and VERSION names a Go release.".into()];
        found.installed.push(Installed {
            name: "Go",
            version: version.to_owned(),
        });
        if is_plain_word(name) {
            found.restoration = Restoration {
                command: Some(format!(
                    "go install golang.org/dl/{name}@latest && {name} download"
                )),
                downloads: true,
            };
        }
        Some(found)
    }
}

/// The packages that `go mod vendor` copied into a project.
struct Vendor;

impl Detector for Vendor {
    fn id(&self) -> &'static str {
        "go-vendor"
    }

    fn clues(&self) -> &'static [Clue] {
        &[Clue::Named("vendor")]
    }

    fn inspect(&self, directory: DirView<'_>) -> Option<Recognised> {
        let project = directory.parent()?;
        if !project.has_file("go.mod") {
            return None;
        }
        let modules = directory.read_text("modules.txt")?;
        // Every module has a line such as `# example.com/name v1.0.0`.
        if !modules.lines().any(|line| line.starts_with("# ")) {
            return None;
        }
        let mut found = Recognised::new(
            "Go packages of the project",
            Group::Dependencies,
            Ecosystem::Go,
        );
        found.evidence = vec![
            "It holds modules.txt, which go mod vendor writes.".into(),
            "go.mod is next to it.".into(),
        ];
        if !project.has_file("go.sum") {
            let detail = "There is no go.sum, so the copied code cannot be checked.";
            found.issues.push(Issue::new(IssueKind::NoLockfile, detail));
        }
        // A module that is replaced by a directory, as in `# name v1.0.0 => ../name`.
        let is_local = modules.lines().any(|line| {
            line.split_once(" => ")
                .is_some_and(|(_, target)| target.starts_with(['.', '/']))
        });
        if is_local {
            let detail = "Some of it was copied from a folder on this computer.";
            found
                .issues
                .push(Issue::new(IssueKind::LocalPackages, detail));
        }
        found.restoration = Restoration {
            command: Some("go mod vendor".into()),
            downloads: true,
        };
        found
            .review
            .extend(also_holds(&not_vendored(directory, &modules), "Go"));
        Some(found)
    }
}

/// What does not belong into the module cache: `cache`, and directories named by the host or by the
/// module and its version.
fn not_in_modules(modules: DirView<'_>) -> Vec<String> {
    foreign_below(modules, true, |is_top, entry| {
        let name = text(entry);
        let is_directory = entry.kind() == Kind::Directory;
        if is_top && is_directory && name == "cache" {
            Verdict::Look(false)
        } else if is_top && is_directory && is_host(name)
            || !is_top && is_one_of(entry, &["download/", "vcs/", "lock"])
        {
            Verdict::Own
        } else {
            Verdict::Foreign
        }
    })
}

/// Whether a name is a host such as `github.com`, or a module with its version.
fn is_host(name: &str) -> bool {
    name.contains('@')
        || name.rsplit_once('.').is_some_and(|(_, domain)| {
            domain.len() >= 2 && domain.bytes().all(|byte| byte.is_ascii_alphabetic())
        })
}

/// What does not belong into the build cache: entries in directories named by two digits of their
/// hash, a few files of its own, and what fuzzing has found.
fn not_in_build_cache(cache: DirView<'_>) -> Vec<String> {
    foreign_below(cache, true, |is_top, entry| {
        let name = text(entry);
        let is_part = entry.kind() == Kind::Directory && name.len() == 2 && is_hex(name, 2);
        let is_result = name
            .strip_suffix("-a")
            .or_else(|| name.strip_suffix("-d"))
            .is_some_and(|hash| is_hex(hash, 1));
        if is_top && is_part {
            Verdict::Look(false)
        } else if !is_top && is_result
            || is_top
                && is_one_of(
                    entry,
                    &["README", "trim.txt", "testexpire.txt", "log.txt", "fuzz/"],
                )
        {
            Verdict::Own
        } else {
            Verdict::Foreign
        }
    })
}

/// What `modules.txt` does not account for. It names the modules and the packages that were copied,
/// and what lies in one of them can have any name.
fn not_vendored(vendor: DirView<'_>, modules: &str) -> Vec<String> {
    let listed: HashSet<&str> = modules
        .lines()
        .filter_map(|line| match line.strip_prefix("# ") {
            Some(module) => module.split(' ').next(),
            None => (!line.starts_with('#')).then_some(line),
        })
        .collect();
    let on_the_way: HashSet<&str> = listed
        .iter()
        .flat_map(|path| path.match_indices('/').map(|(end, _)| &path[..end]))
        .collect();
    let root = vendor.node();
    foreign_below(vendor, (), |(), entry| {
        let path = path_from(root, entry);
        if listed.contains(path.as_str()) || path == "modules.txt" {
            Verdict::Own
        } else if on_the_way.contains(path.as_str()) && entry.kind() == Kind::Directory {
            Verdict::Look(())
        } else {
            Verdict::Foreign
        }
    })
}

#[cfg(test)]
mod tests {
    use super::super::testing::Sample;
    use super::*;

    const README: &str = "This directory holds cached build artifacts from the Go build system.\n";

    #[test]
    fn the_caches_and_toolchains_of_go_are_recognised() {
        let sample = Sample::new(&[
            ("go/pkg/mod/cache/download/", ""),
            (".cache/go-build/README", README),
            (".cache/go-build/00/", ""),
            ("sdk/go1.23.4/VERSION", "go1.23.4\ntime 2024-12-03\n"),
            ("sdk/go1.23.4/bin/go", ""),
            // Near misses.
            ("web-app/mod/cache/download/", ""),
            ("ml-lab/go-build/README", "How to build.\n"),
            ("ml-lab/go-build/trim.txt", "1"),
            ("cli-tool/go-build/README", README),
            ("sdk/go1.0/bin/go", ""),
            ("sdk/go1-notes/VERSION", "draft"),
            ("sdk/go1-notes/bin/go", ""),
        ]);
        let found = sample.recognise(DETECTORS);
        assert_eq!(
            found.keys().collect::<Vec<_>>(),
            [".cache/go-build", "go/pkg/mod", "sdk/go1.23.4"]
        );
        assert_eq!(found["go/pkg/mod"].title, "Go module cache");
        let sdk = &found["sdk/go1.23.4"];
        assert_eq!(sdk.group, Group::Toolchain);
        assert_eq!(sdk.installed[0].version, "1.23.4");
    }

    #[test]
    fn what_go_does_not_write_is_named() {
        let modules = "# example.com/lib v1.0.0\n## explicit\nexample.com/lib/sub\n";
        let sample = Sample::new(&[
            ("go.mod", ""),
            ("go.sum", ""),
            ("vendor/modules.txt", modules),
            ("vendor/example.com/lib/sub/a.go", ""),
            ("vendor/example.com/lib/LICENSE", ""),
            ("vendor/example.com/other/a.go", ""),
            ("go/pkg/mod/cache/download/a", ""),
            ("go/pkg/mod/example.com/a@v1.0.0/a.go", ""),
            ("go/pkg/mod/cache/notes.txt", ""),
            (".cache/go-build/README", README),
            (".cache/go-build/0a/0a1b-d", ""),
            (".cache/go-build/fuzz/a", ""),
            (".cache/go-build/0a/notes.txt", ""),
        ]);
        let mut found = sample.recognise(DETECTORS);
        let mut said = |path: &str| found.remove(path).unwrap().review.join(" ");
        assert_eq!(
            said("go/pkg/mod"),
            "It also holds cache/notes.txt, which Go did not put there."
        );
        assert_eq!(
            said(".cache/go-build"),
            "It also holds 0a/notes.txt, which Go did not put there."
        );
        let vendor = not_vendored_in(&sample, modules);
        assert_eq!(vendor, ["example.com/other"]);
    }

    fn not_vendored_in(sample: &Sample, modules: &str) -> Vec<String> {
        let scan = sample.scan();
        let vendor = DirView::new(scan.tree.root()).directory("vendor").unwrap();
        not_vendored(vendor, modules)
    }

    #[test]
    fn vendored_packages_need_go_sum_and_nothing_local_to_be_of_low_risk() {
        let modules = "# example.com/lib v1.0.0\n## explicit\nexample.com/lib\n";
        let sample = Sample::new(&[
            ("api/go.mod", ""),
            ("api/go.sum", ""),
            ("api/vendor/modules.txt", modules),
            ("cli/go.mod", ""),
            ("cli/vendor/modules.txt", "# example.com/x v1.0.0 => ../x\n"),
            ("php/vendor/modules.txt", modules),
            ("notes/go.mod", ""),
            ("notes/vendor/modules.txt", "a list of modules\n"),
        ]);
        let found = sample.recognise(DETECTORS);
        assert_eq!(
            found.keys().collect::<Vec<_>>(),
            ["api/vendor", "cli/vendor"]
        );
        assert_eq!(found["api/vendor"].issues, []);
        let kinds: Vec<_> = found["cli/vendor"].issues.iter().map(|i| i.kind).collect();
        assert_eq!(kinds, [IssueKind::NoLockfile, IssueKind::LocalPackages]);
    }
}
