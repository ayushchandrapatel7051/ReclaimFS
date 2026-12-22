//! The download caches of the package managers. Each is known by the parts that its tool gives it.

use std::path::Path;

use super::super::finding::{Ecosystem, Group, Recognised, Restoration};
use super::super::view::DirView;
use super::super::{Clue, Detector};

fn cache(title: &'static str, evidence: &str, cleanup: Option<&str>) -> Recognised {
    let mut found = Recognised::new(title, Group::Cache, Ecosystem::Node);
    found.evidence = vec![evidence.into()];
    found.cleanup = cleanup.map(Into::into);
    found.restoration = Restoration {
        command: None,
        downloads: true,
    };
    found
}

fn any_entry(directory: DirView<'_>, matches: impl Fn(&str) -> bool) -> bool {
    directory
        .node()
        .children()
        .any(|entry| entry.name().to_str().is_some_and(&matches))
}

pub(super) struct Npm;

impl Detector for Npm {
    fn id(&self) -> &'static str {
        "npm-cache"
    }

    fn clues(&self) -> &'static [Clue] {
        &[Clue::Named("_cacache")]
    }

    fn inspect(&self, directory: DirView<'_>) -> Option<Recognised> {
        directory.directory("content-v2")?;
        directory.directory("index-v5")?;
        let evidence = "It holds content-v2 and index-v5, as the cache of npm does.";
        Some(cache(
            "npm cache",
            evidence,
            Some("npm cache clean --force"),
        ))
    }
}

pub(super) struct Npx;

impl Detector for Npx {
    fn id(&self) -> &'static str {
        "npx-cache"
    }

    fn clues(&self) -> &'static [Clue] {
        &[Clue::Named("_npx")]
    }

    fn inspect(&self, directory: DirView<'_>) -> Option<Recognised> {
        // One directory for each program, each installed by npm.
        let is_program = |program: DirView<'_>| {
            program.has_file("package.json")
                && program
                    .directory("node_modules")
                    .is_some_and(|modules| modules.has_file(".package-lock.json"))
        };
        let mut programs = directory.directories().peekable();
        programs.peek()?;
        // An empty one is left over from a download that did not finish.
        if !programs
            .all(|program| is_program(program) || program.node().children().next().is_none())
            || !directory.directories().any(is_program)
        {
            return None;
        }
        let evidence = "Its folders hold packages that npm installed.";
        Some(cache("Programs that npx downloaded", evidence, None))
    }
}

pub(super) struct PnpmStore;

impl Detector for PnpmStore {
    fn id(&self) -> &'static str {
        "pnpm-store"
    }

    fn clues(&self) -> &'static [Clue] {
        &[Clue::Within("store")]
    }

    fn inspect(&self, directory: DirView<'_>) -> Option<Recognised> {
        let number = directory.name().strip_prefix('v')?;
        number.parse::<u32>().ok()?;
        // Files lie in folders named by the first two digits of their hash.
        let files = directory.directory("files")?;
        let is_hash = |name: &str| name.len() == 2 && name.bytes().all(|b| b.is_ascii_hexdigit());
        let mut parts = files.directories().peekable();
        parts.peek()?;
        if !parts.all(|part| is_hash(part.name())) {
            return None;
        }
        let evidence = "It holds files sorted by their hash, as the store of pnpm does.";
        let mut found = cache("pnpm store", evidence, Some("pnpm store prune"));
        found.shares_blocks = true;
        Some(found)
    }
}

pub(super) struct YarnClassic;

impl Detector for YarnClassic {
    fn id(&self) -> &'static str {
        "yarn-cache"
    }

    fn clues(&self) -> &'static [Clue] {
        &[Clue::Within("yarn"), Clue::Within("Yarn")]
    }

    fn inspect(&self, directory: DirView<'_>) -> Option<Recognised> {
        directory.name().strip_prefix('v')?.parse::<u32>().ok()?;
        let is_package = |name: &str| name.starts_with("npm-") && name.ends_with("-integrity");
        if !any_entry(directory, is_package) {
            return None;
        }
        let evidence = "It holds packages with their checksums, as the cache of Yarn 1 does.";
        let mut found = cache("Yarn cache", evidence, Some("yarn cache clean"));
        found.shares_blocks = true;
        Some(found)
    }
}

/// The archives of Yarn 2 and newer, for all projects or in one.
pub(super) struct YarnBerry;

impl Detector for YarnBerry {
    fn id(&self) -> &'static str {
        "yarn-berry-cache"
    }

    fn clues(&self) -> &'static [Clue] {
        &[Clue::Within("berry"), Clue::Within(".yarn")]
    }

    fn inspect(&self, directory: DirView<'_>) -> Option<Recognised> {
        let is_archive = |name: &str| {
            name.contains("-npm-")
                && Path::new(name)
                    .extension()
                    .is_some_and(|extension| extension == "zip")
        };
        if directory.name() != "cache" || !any_entry(directory, is_archive) {
            return None;
        }
        let evidence = "It holds package archives named as Yarn names them.";
        // The one for all projects lies in `berry`. Yarn leaves it alone unless told otherwise.
        let is_shared = directory
            .parent()
            .is_some_and(|parent| parent.name() == "berry");
        let command = if is_shared {
            "yarn cache clean --all"
        } else {
            "yarn cache clean"
        };
        Some(cache("Yarn cache", evidence, Some(command)))
    }
}

pub(super) struct Bun;

impl Detector for Bun {
    fn id(&self) -> &'static str {
        "bun-cache"
    }

    fn clues(&self) -> &'static [Clue] {
        &[Clue::Within("install")]
    }

    fn inspect(&self, directory: DirView<'_>) -> Option<Recognised> {
        // Manifests end in `.npm`, unpacked packages in `@@@` and a number.
        let is_part = |name: &str| {
            let manifest = name.strip_suffix(".npm").is_some_and(|hash| {
                hash.len() == 16 && hash.bytes().all(|b| b.is_ascii_hexdigit())
            });
            manifest || name.contains("@@@")
        };
        if directory.name() != "cache" || !any_entry(directory, is_part) {
            return None;
        }
        let evidence = "It holds packages and manifests named as Bun names them.";
        Some(cache("Bun cache", evidence, Some("bun pm cache rm")))
    }
}

pub(super) struct Deno;

impl Detector for Deno {
    fn id(&self) -> &'static str {
        "deno-cache"
    }

    fn clues(&self) -> &'static [Clue] {
        &[Clue::Named("deno")]
    }

    fn inspect(&self, directory: DirView<'_>) -> Option<Recognised> {
        directory
            .directory("remote")
            .or_else(|| directory.directory("npm"))?;
        let is_database = |name: &str| {
            name.starts_with("dep_analysis_cache") || name.starts_with("node_analysis_cache")
        };
        if !any_entry(directory, is_database) {
            return None;
        }
        let evidence = "It holds the analysis caches that Deno writes.";
        let mut found = cache("Deno cache", evidence, Some("deno clean"));
        if directory.child("location_data").is_some() {
            let reason = "It holds data that programs stored with Deno, which does not come back.";
            found.review.push(reason.into());
        }
        Some(found)
    }
}

/// The headers of Node.js, which node-gyp downloads to compile add-ons.
pub(super) struct NodeGyp;

impl Detector for NodeGyp {
    fn id(&self) -> &'static str {
        "node-gyp-headers"
    }

    fn clues(&self) -> &'static [Clue] {
        &[Clue::Named("node-gyp")]
    }

    fn inspect(&self, directory: DirView<'_>) -> Option<Recognised> {
        let mut versions = directory.directories().peekable();
        versions.peek()?;
        if !versions.all(|version| version.has_file("installVersion")) {
            return None;
        }
        let evidence = "Its folders hold installVersion, which node-gyp writes.";
        Some(cache("node-gyp headers", evidence, None))
    }
}
