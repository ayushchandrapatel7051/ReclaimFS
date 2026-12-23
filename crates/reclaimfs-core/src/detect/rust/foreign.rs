//! What lies in the directories of Cargo although Cargo did not put it there.
//!
//! Programs that people run write their results into `target/debug`, so every level of which the form
//! is fixed is held against it. What build scripts and tests write can have any name, so `out` of a
//! build script, `tmp` and the results of benchmarks are not looked into.

use super::super::sensitive::is_document;
use super::super::strangers::{
    Verdict, ending, foreign_below, is_hex, is_numbered, is_one_of, text,
};
use super::super::view::DirView;
use crate::tree::{Kind, NodeRef};

/// What a directory below `target` is.
#[derive(Debug, Clone, Copy)]
enum Folder {
    /// `target` itself, and what has the same form: a triple or the directory of a tool.
    Target,
    /// `debug`, `release` or a profile of the user.
    Profile {
        /// Whether Cargo wrote a `.d` file next to a program here, as it does for every one.
        lists_dependencies: bool,
    },
    /// `bundle`, where Tauri puts the packages of an app.
    Bundle,
    /// One format in there.
    BundleFormat,
    /// `debian` of cargo-deb and `generate-rpm`, which hold packages.
    Packages,
    /// `deps` and `examples`.
    Compiled,
    /// `build`.
    BuildScripts,
    /// `.fingerprint` and `incremental`.
    PerCrate,
    Doc,
    Package,
    Timings,
}

/// Directories of tools in which anything can have any name.
const TOOLS: [&str; 9] = [
    "tmp/",
    "criterion/",
    "nextest/",
    "tarpaulin/",
    "llvm-cov/",
    "cxxbridge/",
    "wasm-bindgen/",
    "wasm-pack/",
    "semver-checks/",
];
/// Directories of tools that have the form of `target`.
const NESTED: [&str; 3] = ["rust-analyzer", "miri", "llvm-cov-target"];
/// What the compiler writes, by its ending.
const COMPILED: [&str; 19] = [
    "d", "rlib", "rmeta", "o", "a", "so", "dylib", "dll", "lib", "exp", "exe", "pdb", "dwp", "dwo",
    "wasm", "bc", "ll", "s", "mir",
];

pub(super) fn in_target(target: DirView<'_>) -> Vec<String> {
    foreign_below(target, Folder::Target, judge)
}

fn judge(folder: Folder, entry: NodeRef<'_>) -> Verdict<Folder> {
    let name = text(entry);
    let is_directory = entry.kind() == Kind::Directory;
    let own = |is_own: bool| {
        if is_own {
            Verdict::Own
        } else {
            Verdict::Foreign
        }
    };
    match folder {
        Folder::Target if is_directory => in_top(entry),
        Folder::Target => own(is_one_of(
            entry,
            &[
                ".rustc_info.json",
                ".rustdoc_fingerprint.json",
                ".future-incompat-report.json",
                "CACHEDIR.TAG",
                ".cargo-*lock",
                "*.profraw",
                "*.profdata",
                "*-profraw-list",
            ],
        )),
        Folder::Profile { lists_dependencies } => match name {
            "deps" | "examples" if is_directory => Verdict::Look(Folder::Compiled),
            "build" if is_directory => Verdict::Look(Folder::BuildScripts),
            ".fingerprint" | "incremental" if is_directory => Verdict::Look(Folder::PerCrate),
            "native" if is_directory => Verdict::Own,
            "bundle" if is_directory => Verdict::Look(Folder::Bundle),
            _ if is_directory => own(name.ends_with(".dSYM")),
            _ => own(is_one_of(entry, &[".cargo-*lock"])
                || COMPILED.contains(&ending(name).as_str())
                || is_program(entry, lists_dependencies)),
        },
        Folder::Bundle => {
            let formats = [
                "deb", "rpm", "appimage", "msi", "nsis", "macos", "dmg", "share",
            ];
            if is_directory && formats.contains(&name) {
                Verdict::Look(Folder::BundleFormat)
            } else {
                Verdict::Foreign
            }
        }
        // The directories are what a package is put together in.
        Folder::BundleFormat => own(is_directory
            || is_one_of(
                entry,
                &[
                    "*.deb",
                    "*.rpm",
                    "*.AppImage",
                    "*.msi",
                    "*.exe",
                    "*.dmg",
                    "*.sig",
                    "*.tar.gz",
                    "*.zip",
                    "*.sh",
                ],
            )),
        Folder::Packages => own(!is_directory && is_one_of(entry, &["*.deb", "*.ddeb", "*.rpm"])),
        Folder::Compiled if is_directory => own(name == "artifact" || name.ends_with(".dSYM")),
        Folder::Compiled => own(ending(name).is_empty()
            || COMPILED.contains(&ending(name).as_str())
            || name.contains(".so.")
            || name.contains(".long-type-") && ending(name) == "txt"),
        // `name-hash`, or in newer versions of Cargo `name/hash`.
        Folder::BuildScripts => own(is_directory
            && (ends_in_hash(name) || entry.children().any(|inner| is_hex(text(inner), 16)))),
        Folder::PerCrate => own(is_directory && name.contains('-')),
        Folder::Doc if is_directory => Verdict::Look(Folder::Doc),
        Folder::Doc => own(!is_document(name)
            && (name == ".lock"
                || [
                    "html", "js", "css", "json", "woff", "woff2", "ttf", "otf", "svg", "png",
                    "txt", "md", "gz",
                ]
                .contains(&ending(name).as_str()))),
        Folder::Package if is_directory => own(name == "tmp-crate"
            || name == "tmp-registry"
            || entry.child("Cargo.toml".as_ref()).is_some()),
        Folder::Package => own(is_one_of(entry, &["*.crate"])),
        Folder::Timings => own(is_one_of(entry, &["cargo-timing*.html"])),
    }
}

/// A directory in `target`, a triple or the directory of a tool.
fn in_top(entry: NodeRef<'_>) -> Verdict<Folder> {
    let name = text(entry);
    match name {
        "doc" => Verdict::Look(Folder::Doc),
        "package" => Verdict::Look(Folder::Package),
        "cargo-timings" => Verdict::Look(Folder::Timings),
        "debian" | "generate-rpm" => Verdict::Look(Folder::Packages),
        _ if is_one_of(entry, &TOOLS) || is_numbered(name, &["flycheck"]) => Verdict::Own,
        _ if NESTED.contains(&name) => Verdict::Look(Folder::Target),
        "debug" | "release" => Verdict::Look(profile(entry)),
        _ if is_profile(entry) => Verdict::Look(profile(entry)),
        // A triple, such as `x86_64-unknown-linux-gnu`, holds profiles.
        _ if entry.children().any(is_profile) => Verdict::Look(Folder::Target),
        _ => Verdict::Foreign,
    }
}

/// Whether Cargo built into this directory, going by what it makes there.
fn is_profile(directory: NodeRef<'_>) -> bool {
    directory.kind() == Kind::Directory
        && directory.children().any(|entry| {
            let name = text(entry);
            match entry.kind() {
                Kind::Directory => matches!(name, "deps" | ".fingerprint" | "incremental"),
                _ => name == ".cargo-lock",
            }
        })
}

fn profile(directory: NodeRef<'_>) -> Folder {
    let lists_dependencies = directory
        .children()
        .any(|entry| ending(text(entry)) == "d" && entry.kind() == Kind::File);
    Folder::Profile { lists_dependencies }
}

/// A program has no ending. Cargo writes `name.d` next to it.
fn is_program(entry: NodeRef<'_>, lists_dependencies: bool) -> bool {
    let name = text(entry);
    !name.is_empty()
        && !name.contains('.')
        && (!lists_dependencies
            || entry
                .parent()
                .is_some_and(|folder| folder.child(format!("{name}.d").as_ref()).is_some()))
}

fn ends_in_hash(name: &str) -> bool {
    name.rsplit_once('-')
        .is_some_and(|(_, hash)| hash.len() == 16 && is_hex(hash, 16))
}

/// What does not belong into the cache of crates: it holds `index`, `cache` and `src`, each with one
/// directory per source.
pub(super) fn in_registry(registry: DirView<'_>) -> Vec<String> {
    #[derive(Clone, Copy)]
    enum Part {
        Top,
        Sources(&'static str),
        Index,
        Crates,
        Unpacked,
    }
    foreign_below(registry, Part::Top, |part, entry| {
        let name = text(entry);
        let is_directory = entry.kind() == Kind::Directory;
        let own = |is_own: bool| {
            if is_own {
                Verdict::Own
            } else {
                Verdict::Foreign
            }
        };
        match part {
            Part::Top => match name {
                "index" if is_directory => Verdict::Look(Part::Sources("index")),
                "cache" if is_directory => Verdict::Look(Part::Sources("cache")),
                "src" if is_directory => Verdict::Look(Part::Sources("src")),
                _ => own(is_one_of(entry, &["CACHEDIR.TAG"])),
            },
            Part::Sources(kind) if is_directory => Verdict::Look(match kind {
                "index" => Part::Index,
                "cache" => Part::Crates,
                _ => Part::Unpacked,
            }),
            Part::Sources(_) => Verdict::Foreign,
            Part::Index => own(is_one_of(
                entry,
                &[
                    ".cache/",
                    ".git/",
                    "config.json",
                    ".last-updated",
                    ".cargo-index-lock",
                ],
            )),
            Part::Crates => own(is_one_of(entry, &["*.crate"])),
            Part::Unpacked => own(is_directory),
        }
    })
}

/// What does not belong into the repositories that Cargo fetched: `db` and `checkouts`, each with one
/// directory per repository.
pub(super) fn in_checkouts(git: DirView<'_>) -> Vec<String> {
    foreign_below(git, true, |is_top, entry| {
        if is_top && is_one_of(entry, &["db/", "checkouts/"]) {
            Verdict::Look(false)
        } else if is_top && is_one_of(entry, &["CACHEDIR.TAG"])
            || !is_top && entry.kind() == Kind::Directory
        {
            Verdict::Own
        } else {
            Verdict::Foreign
        }
    })
}

#[cfg(test)]
mod tests {
    use super::super::super::testing::Sample;
    use super::super::DETECTORS;

    /// What Cargo and common tools leave in `target`.
    const OWN: [&str; 26] = [
        "debug/deps/libz.so.1",
        "debug/deps/tool.long-type-123.txt",
        ".rustc_info.json",
        ".rustdoc_fingerprint.json",
        "debug/.cargo-lock",
        "debug/.cargo-build-lock",
        "debug/tool",
        "debug/tool.d",
        "debug/libtool.rlib",
        "debug/deps/tool-0123456789abcdef",
        "debug/deps/libx-0123456789abcdef.rmeta",
        "debug/examples/demo",
        "debug/build/x-0123456789abcdef/out/table.csv",
        "debug/build/y/0123456789abcdef/out/a",
        "debug/.fingerprint/x-0123456789abcdef/lib-x",
        "debug/incremental/x-1abc/s-1/dep-graph.bin",
        "release/bundle/deb/tool_1.0_amd64.deb",
        "x86_64-unknown-linux-musl/release/tool",
        "x86_64-unknown-linux-musl/release/deps/tool-1",
        "bench-lto/deps/tool-1",
        "doc/tool/index.html",
        "package/tool-1.0.0.crate",
        "criterion/sum/new/raw.csv",
        "tmp/out.csv",
        "llvm-cov-target/debug/deps/tool-1",
        "llvm-cov-target/tool-1.profraw",
    ];

    fn said(added: &[&str]) -> Vec<String> {
        let sample = Sample::new(&[("cli-tool/Cargo.toml", ""), ("cli-tool/Cargo.lock", "")]);
        for path in OWN.iter().chain(added) {
            sample.add(&format!("cli-tool/target/{path}"), "x");
        }
        sample.recognise(DETECTORS)["cli-tool/target"]
            .review
            .clone()
    }

    #[test]
    fn what_cargo_and_its_tools_write_is_not_named() {
        assert_eq!(said(&[]), [""; 0]);
    }

    #[test]
    fn what_a_program_writes_next_to_the_build_is_named() {
        for added in [
            "debug/results.csv",
            "debug/output.json",
            // Cargo would have written `trained.d` next to it.
            "debug/trained",
            "debug/runs/1.log",
            "debug/deps/plot.png",
            "debug/examples/answers.txt",
            "debug/build/notes.md",
            "debug/incremental/notes.md",
            "release/bundle/keys.txt",
            "release/bundle/deb/notes.txt",
            "debian/control-notes.md",
            "flycheck-notes/a",
            "doc/thesis.docx",
            "package/notes.md",
            "deploy/program-keypair.json",
            "x86_64-unknown-linux-musl/results.csv",
        ] {
            let said = said(&[added]);
            assert_eq!(said.len(), 1, "{added}: {said:?}");
            assert!(said[0].starts_with("It also holds "), "{added}: {said:?}");
        }
    }
}
