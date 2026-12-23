//! The download caches of the package managers. Each is known by the parts that its tool gives it.

use std::path::Path;

use super::super::finding::{Ecosystem, Group, Recognised, Restoration};
use super::super::strangers::{also_holds, is_one_of, strangers};
use super::super::view::DirView;
use super::super::{Clue, Detector};
use crate::tree::{Kind, NodeRef};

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

/// Says what lies at the top of a cache that does not have the form of what its tool writes there.
fn others<'a>(
    directory: DirView<'a>,
    tool: &str,
    is_own: impl Fn(NodeRef<'a>) -> bool,
) -> Vec<String> {
    strangers(directory, tool, is_own).into_iter().collect()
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
        let mut found = cache("npm cache", evidence, Some("npm cache clean --force"));
        let own = [
            "content-v2/",
            "index-v5/",
            "tmp/",
            "_lastverified",
            "CACHEDIR.TAG",
        ];
        found.review = others(directory, "npm", |entry| is_one_of(entry, &own));
        Some(found)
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
        let mut found = cache("Programs that npx downloaded", evidence, None);
        let is_hash =
            |name: &str| name.len() == 16 && name.bytes().all(|byte| byte.is_ascii_hexdigit());
        let mut foreign: Vec<String> = directory
            .node()
            .children()
            .filter(|entry| {
                entry.kind() != Kind::Directory || !entry.name().to_str().is_some_and(is_hash)
            })
            .map(|entry| entry.name().display().to_string())
            .collect();
        let own = [
            "package.json",
            "package-lock.json",
            "node_modules/",
            "concurrency.lock/",
        ];
        for program in directory.directories() {
            foreign.extend(
                program
                    .node()
                    .children()
                    .filter(|entry| !is_one_of(*entry, &own))
                    .map(|entry| format!("{}/{}", program.name(), entry.name().display())),
            );
        }
        foreign.sort_unstable();
        found.review.extend(also_holds(&foreign, "npx"));
        Some(found)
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
        let own = [
            "files/",
            "index/",
            "links/",
            "projects/",
            "server/",
            "tmp/",
            "index.db",
            "index.db-wal",
            "index.db-shm",
        ];
        found.review = others(directory, "pnpm", |entry| is_one_of(entry, &own));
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
        // Each package is unpacked into a `node_modules` of its own.
        found.review = others(directory, "Yarn", |entry| {
            is_one_of(entry, &[".tmp/"])
                || is_one_of(entry, &["npm-*/", "yarn-*/"])
                    && entry.child("node_modules".as_ref()).is_some()
        });
        Some(found)
    }
}

/// Whether it is named as Yarn names an archive: a zip with ten digits of a hash between hyphens.
fn is_archive_of_yarn(entry: NodeRef<'_>) -> bool {
    let name = entry.name().to_str();
    let stem = name.and_then(|name| name.strip_suffix(".zip"));
    entry.kind() == Kind::File
        && stem.is_some_and(|stem| {
            stem.split('-')
                .any(|part| part.len() == 10 && part.bytes().all(|byte| byte.is_ascii_hexdigit()))
        })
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
        let mut found = cache("Yarn cache", evidence, Some(command));
        found.review = others(directory, "Yarn", |entry| {
            is_one_of(entry, &[".gitignore", "*.zip-*.tmp", "*.flock"]) || is_archive_of_yarn(entry)
        });
        Some(found)
    }
}

/// Whether Bun made it: a manifest, a package, or a folder that only links to packages.
fn is_of_bun(entry: NodeRef<'_>) -> bool {
    let Some(name) = entry.name().to_str() else {
        return false;
    };
    let is_index = |folder: NodeRef<'_>| folder.children().all(|one| one.kind() == Kind::Symlink);
    let is_package = |folder: NodeRef<'_>, name: &str| {
        name.contains("@@@")
            || ["@G@", "@GH@", "@T@"]
                .iter()
                .any(|start| name.starts_with(start))
            || is_index(folder)
    };
    match entry.kind() {
        Kind::File => name.strip_suffix(".npm").is_some_and(|hash| {
            hash.bytes()
                .all(|byte| byte.is_ascii_hexdigit() || byte == b'-')
        }),
        Kind::Symlink | Kind::Other => false,
        // What Bun compiled from TypeScript.
        Kind::Directory if name == "@t@" => entry.children().all(|one| {
            Path::new(one.name())
                .extension()
                .is_some_and(|end| end == "pile")
        }),
        // Where it unpacks.
        Kind::Directory if name == ".tmp" => true,
        // A download that did not finish.
        Kind::Directory if name.starts_with('.') => name
            .bytes()
            .skip(1)
            .take(8)
            .all(|byte| byte.is_ascii_hexdigit()),
        Kind::Directory if name.starts_with('@') && !is_package(entry, name) => {
            entry.children().all(|inner| {
                inner.kind() == Kind::Directory
                    && inner
                        .name()
                        .to_str()
                        .is_some_and(|name| is_package(inner, name))
            })
        }
        Kind::Directory => is_package(entry, name),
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
        let mut found = cache("Bun cache", evidence, Some("bun pm cache rm"));
        found.review = others(directory, "Bun", is_of_bun);
        Some(found)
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
        let own = [
            "deps/",
            "dl/",
            "gen/",
            "location_data/",
            "lsp/",
            "npm/",
            "origin_data/",
            "registries/",
            "remote/",
            "canary.txt",
            "deno_history.txt",
            "latest.txt",
        ];
        found.review = others(directory, "Deno", |entry| {
            // Its databases, such as `v8_code_cache_v2` and what SQLite puts next to it.
            entry.kind() == Kind::File
                && entry
                    .name()
                    .to_str()
                    .is_some_and(|n| n.contains("_cache_v"))
                || is_one_of(entry, &own)
        });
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
        let mut found = cache("node-gyp headers", evidence, None);
        let mut foreign: Vec<String> = directory
            .node()
            .children()
            .filter(|entry| entry.kind() != Kind::Directory)
            .map(|entry| entry.name().display().to_string())
            .collect();
        let own = [
            "include/",
            "lib/",
            "Debug/",
            "Release/",
            "ia32/",
            "x64/",
            "arm64/",
            "installVersion",
            "*.gypi",
        ];
        for version in directory.directories() {
            foreign.extend(
                version
                    .node()
                    .children()
                    .filter(|entry| !is_one_of(*entry, &own))
                    .map(|entry| format!("{}/{}", version.name(), entry.name().display())),
            );
        }
        foreign.sort_unstable();
        found.review.extend(also_holds(&foreign, "node-gyp"));
        Some(found)
    }
}
