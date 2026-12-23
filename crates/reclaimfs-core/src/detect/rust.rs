//! Recognises what Cargo and rustup build and download.

use std::path::Path;

use super::finding::{
    Ecosystem, Group, Installed, Issue, IssueKind, Recognised, Restoration, is_plain_word,
};
use super::strangers::also_holds;
use super::view::DirView;
use super::{Clue, Detector};
use crate::tree::Kind;

mod foreign;

pub(super) const DETECTORS: &[&dyn Detector] = &[&Target, &Registry, &GitCheckouts, &Toolchain];

/// The build output of a Cargo project.
struct Target;

impl Detector for Target {
    fn id(&self) -> &'static str {
        "cargo-target"
    }

    fn clues(&self) -> &'static [Clue] {
        // Cargo writes it into every target directory, whatever that is called. `CACHEDIR.TAG` is
        // missing if the directory was there before Cargo was.
        &[Clue::Holds(".rustc_info.json")]
    }

    fn inspect(&self, directory: DirView<'_>) -> Option<Recognised> {
        let project = directory.parent()?;
        if !project.has_file("Cargo.toml") {
            return None;
        }
        let mut found = Recognised::new("Rust build output", Group::BuildOutput, Ecosystem::Rust);
        found.evidence = vec![
            "It holds .rustc_info.json, which Cargo writes.".into(),
            "Cargo.toml is next to it.".into(),
        ];
        if project.has_file("Cargo.lock") {
            found.evidence.push("Cargo.lock is next to it.".into());
        } else if is_locked_by_workspace(project) {
            let fact = "The workspace around the project has a Cargo.lock.";
            found.evidence.push(fact.into());
        } else {
            let detail = "There is no Cargo.lock, so a new build can use other versions.";
            found.issues = vec![Issue::new(IssueKind::NoLockfile, detail)];
        }
        found.restoration = Restoration {
            command: Some("cargo build".into()),
            // Unless the crates are still in the cache of Cargo, which can be removed as well.
            downloads: true,
        };
        found.cleanup = Some("cargo clean".into());
        found
            .review
            .extend(also_holds(&foreign::in_target(directory), "Cargo"));
        Some(found)
    }
}

/// A member of a workspace has its `Cargo.lock` at the root of the workspace.
fn is_locked_by_workspace(project: DirView<'_>) -> bool {
    let is_own_root = project
        .read_toml("Cargo.toml")
        .is_none_or(|manifest| manifest.contains_key("workspace"));
    if is_own_root {
        return false;
    }
    let Some((root, _)) = project.nearest_with(&["Cargo.lock"]) else {
        return false;
    };
    let Some(manifest) = root.read_toml("Cargo.toml") else {
        return false;
    };
    let Some(workspace) = manifest.get("workspace") else {
        return false;
    };
    let path = project.node().path();
    let Ok(inside) = path.strip_prefix(root.node().path()) else {
        return false;
    };
    let excluded = workspace.get("exclude").and_then(|list| list.as_array());
    !excluded
        .into_iter()
        .flatten()
        .filter_map(|entry| entry.as_str())
        .any(|entry| inside.starts_with(Path::new(entry)))
}

/// Cargo names what it keeps for one source with a hash of the address, as in
/// `index.crates.io-1949cf8c6b5b557f`.
fn holds_hashed_names(directory: DirView<'_>) -> bool {
    directory.directories().any(|entry| {
        entry.name().rsplit_once('-').is_some_and(|(_, hash)| {
            hash.len() == 16 && hash.bytes().all(|byte| byte.is_ascii_hexdigit())
        })
    })
}

/// The index and the crates that Cargo downloaded.
struct Registry;

impl Detector for Registry {
    fn id(&self) -> &'static str {
        "cargo-registry"
    }

    fn clues(&self) -> &'static [Clue] {
        &[Clue::Named("registry")]
    }

    fn inspect(&self, directory: DirView<'_>) -> Option<Recognised> {
        let index = directory.directory("index")?;
        let has_crates = ["cache", "src"]
            .iter()
            .any(|name| directory.directory(name).is_some());
        if !has_crates || !holds_hashed_names(index) {
            return None;
        }
        let mut found = Recognised::new("Cargo packages", Group::Cache, Ecosystem::Rust);
        found.evidence = vec!["It holds the index and the crates that Cargo downloads.".into()];
        found
            .review
            .extend(also_holds(&foreign::in_registry(directory), "Cargo"));
        found.restoration.downloads = true;
        Some(found)
    }
}

/// The repositories of dependencies that Cargo fetched with Git.
struct GitCheckouts;

impl Detector for GitCheckouts {
    fn id(&self) -> &'static str {
        "cargo-git"
    }

    fn clues(&self) -> &'static [Clue] {
        &[Clue::Named("git")]
    }

    fn inspect(&self, directory: DirView<'_>) -> Option<Recognised> {
        let database = directory.directory("db")?;
        directory.directory("checkouts")?;
        if !holds_hashed_names(database) {
            return None;
        }
        let mut found = Recognised::new("Cargo Git checkouts", Group::Cache, Ecosystem::Rust);
        found.evidence = vec!["It holds db and checkouts, named as Cargo names them.".into()];
        found
            .review
            .extend(also_holds(&foreign::in_checkouts(directory), "Cargo"));
        found.restoration.downloads = true;
        Some(found)
    }
}

/// One compiler with its tools, usually installed by rustup.
struct Toolchain;

impl Detector for Toolchain {
    fn id(&self) -> &'static str {
        "rust-toolchain"
    }

    fn clues(&self) -> &'static [Clue] {
        // Only directories, so a linked toolchain never gets here.
        &[Clue::Within("toolchains")]
    }

    fn inspect(&self, directory: DirView<'_>) -> Option<Recognised> {
        let rustlib = directory.directory("lib")?.directory("rustlib")?;
        if !directory.directory("bin")?.has_file("rustc") {
            return None;
        }
        let mut found = Recognised::new("Rust toolchain", Group::Toolchain, Ecosystem::Rust);
        found.evidence = vec!["It holds bin/rustc and lib/rustlib.".into()];
        let is_downloaded = rustlib
            .child("multirust-channel-manifest.toml")
            .is_some_and(|entry| entry.kind() == Kind::File);
        if !is_downloaded {
            let reason = "Nothing says that rustup downloaded it, so it may not come back.";
            found.review.push(reason.into());
            return Some(found);
        }
        if let Some(version) = version_of(rustlib) {
            found.installed.push(Installed {
                name: "Rust",
                version,
            });
        }
        let name = directory.name();
        if is_plain_word(name) {
            found.cleanup = Some(format!("rustup toolchain uninstall {name}"));
            found.restoration = Restoration {
                command: Some(format!("rustup toolchain install {name}")),
                downloads: true,
            };
        }
        Some(found)
    }
}

/// The version of the compiler. The manifest is about a megabyte, so it is searched and not parsed.
fn version_of(rustlib: DirView<'_>) -> Option<String> {
    let manifest = rustlib.read_text("multirust-channel-manifest.toml")?;
    let (_, after) = manifest.split_once("\n[pkg.rustc]\n")?;
    let line = after.lines().next()?.strip_prefix("version = \"")?;
    let version = line.split([' ', '"']).next()?;
    (!version.is_empty()).then(|| version.to_owned())
}

#[cfg(test)]
mod tests {
    use super::super::testing::Sample;
    use super::*;

    #[test]
    fn a_target_directory_is_recognised_next_to_its_manifest() {
        let sample = Sample::new(&[
            ("cli-tool/Cargo.toml", "[package]\nname = \"cli-tool\"\n"),
            ("cli-tool/Cargo.lock", "version = 4\n"),
            ("cli-tool/target/.rustc_info.json", "{}"),
            ("cli-tool/target/debug/deps/libcli_tool.rlib", "code"),
        ]);
        let found = sample.recognise(DETECTORS);
        let [(path, target)] = &found.iter().collect::<Vec<_>>()[..] else {
            panic!("{found:?}");
        };
        assert_eq!(path.as_str(), "cli-tool/target");
        assert_eq!(target.title, "Rust build output");
        assert_eq!(target.issues, []);
        assert_eq!(target.cleanup.as_deref(), Some("cargo clean"));
    }

    #[test]
    fn a_missing_lockfile_is_an_issue() {
        let sample = Sample::new(&[
            ("lib/Cargo.toml", ""),
            ("lib/target/.rustc_info.json", "{}"),
        ]);
        let found = sample.recognise(DETECTORS);
        assert_eq!(found["lib/target"].issues[0].kind, IssueKind::NoLockfile);
    }

    #[test]
    fn a_directory_that_only_has_the_name_is_left_alone() {
        let sample = Sample::new(&[
            // No manifest next to it.
            ("backup/target/.rustc_info.json", "{}"),
            // Nothing that Cargo wrote.
            ("game/Cargo.toml", ""),
            ("game/target/practice.txt", "my notes"),
        ]);
        assert_eq!(sample.recognise(DETECTORS).len(), 0);
    }

    #[test]
    fn a_member_of_a_workspace_uses_the_lockfile_of_the_workspace() {
        let member = "[package]\nname = \"a\"\n";
        let sample = Sample::new(&[
            ("shop/Cargo.toml", "[workspace]\nexclude = [\"old\"]\n"),
            ("shop/Cargo.lock", "version = 4\n"),
            ("shop/api/Cargo.toml", member),
            ("shop/api/target/.rustc_info.json", "{}"),
            ("shop/old/Cargo.toml", member),
            ("shop/old/target/.rustc_info.json", "{}"),
            ("shop/own/Cargo.toml", "[workspace]\n"),
            ("shop/own/target/.rustc_info.json", "{}"),
        ]);
        let found = sample.recognise(DETECTORS);
        assert_eq!(found["shop/api/target"].issues, []);
        for path in ["shop/old/target", "shop/own/target"] {
            assert_eq!(found[path].issues[0].kind, IssueKind::NoLockfile, "{path}");
        }
    }

    #[test]
    fn what_cargo_downloads_is_a_cache() {
        let sample = Sample::new(&[
            ("cargo/registry/index/index.crates.io-0123456789abcdef/", ""),
            ("cargo/registry/cache/", ""),
            ("cargo/git/db/tool-0123456789abcdef/HEAD", ""),
            ("cargo/git/checkouts/", ""),
            // The names alone.
            ("site/registry/index/pages/", ""),
            ("site/registry/src/", ""),
            ("site/git/db/backup/", ""),
            ("site/git/checkouts/", ""),
        ]);
        let found = sample.recognise(DETECTORS);
        assert_eq!(
            found.keys().collect::<Vec<_>>(),
            ["cargo/git", "cargo/registry"]
        );
        assert_eq!(found["cargo/registry"].title, "Cargo packages");
        assert!(found["cargo/git"].restoration.downloads);
    }

    #[test]
    fn a_toolchain_says_its_version_and_how_to_get_it_back() {
        let manifest = "[pkg.cargo]\nversion = \"0.90.0\"\n\n[pkg.rustc]\nversion = \"1.90.0 (abc 2025-01-01)\"\n";
        let sample = Sample::new(&[
            ("toolchains/stable/bin/rustc", ""),
            (
                "toolchains/stable/lib/rustlib/multirust-channel-manifest.toml",
                manifest,
            ),
            ("toolchains/custom/bin/rustc", ""),
            ("toolchains/custom/lib/rustlib/", ""),
            ("toolchains/llvm/bin/clang", ""),
            ("toolchains/llvm/lib/rustlib/", ""),
        ]);
        std::os::unix::fs::symlink("stable", sample.path().join("toolchains/linked")).unwrap();
        let found = sample.recognise(DETECTORS);
        assert_eq!(
            found.keys().collect::<Vec<_>>(),
            ["toolchains/custom", "toolchains/stable"]
        );
        let stable = &found["toolchains/stable"];
        assert_eq!(stable.installed[0].version, "1.90.0");
        assert_eq!(
            stable.cleanup.as_deref(),
            Some("rustup toolchain uninstall stable")
        );
        assert_eq!(
            stable.restoration.command.as_deref(),
            Some("rustup toolchain install stable")
        );
        let custom = &found["toolchains/custom"];
        assert_eq!((custom.review.len(), &custom.cleanup), (1, &None));
    }
}
