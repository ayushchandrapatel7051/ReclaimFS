//! Recognises the caches of Go, its downloaded toolchains and vendored packages.

use super::finding::{
    Ecosystem, Group, Installed, Issue, IssueKind, Recognised, Restoration, is_plain_word,
};
use super::view::DirView;
use super::{Clue, Detector};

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
        Some(cache(
            "Go build cache",
            "Its README says that Go keeps build results in it.",
            "go clean -cache",
        ))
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
        Some(found)
    }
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
