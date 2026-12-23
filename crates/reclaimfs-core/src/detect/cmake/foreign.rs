//! What lies in a build directory of `CMake` although no build put it there.
//!
//! The names of what gets built are free, so this goes by kind: what a compiler and a linker write,
//! and the files that `CMake` names itself. Programs, which have no ending, pass. Sources, scripts and
//! settings count only if the project has them, or the template that they are made from. What `CMake`
//! keeps for itself and what it downloads are not looked into.

use super::super::strangers::{Verdict, ending, foreign_below, is_one_of, text};
use super::super::view::DirView;
use super::super::web::copies::Copies;
use crate::tree::{Kind, NodeRef};

/// Endings of what a compiler, a linker and a generator of project files write.
const BUILT: [&str; 29] = [
    "o", "obj", "a", "so", "dylib", "dll", "lib", "exp", "exe", "pdb", "ilk", "d", "dep", "gch",
    "pch", "pcm", "gcda", "gcno", "qm", "qmlc", "elf", "uf2", "class", "jar", "pyc", "sln",
    "vcxproj", "filters", "pc",
];
/// Files that `CMake`, `CTest` and `CPack` name themselves.
const NAMED: [&str; 16] = [
    "CMakeCache.txt",
    "CMakeLists.txt",
    "install_manifest*.txt",
    "compile_commands.json",
    "build*.ninja",
    "rules.ninja",
    "cmake_install.cmake",
    "CTestTestfile.cmake",
    "CPack*Config.cmake",
    "*Config.cmake",
    "*ConfigVersion.cmake",
    "*Targets.cmake",
    "*_include.cmake",
    "*_tests.cmake",
    "DartConfiguration.tcl",
    "*.rsp",
];

/// What does not belong into a build directory.
pub(super) fn in_build(build: DirView<'_>) -> Vec<String> {
    let copies = Copies::of(build, None);
    foreign_below(build, (), |(), entry| {
        if entry.kind() == Kind::Directory {
            if is_of_cmake(entry) {
                Verdict::Own
            } else {
                Verdict::Look(())
            }
        } else if entry.kind() != Kind::File
            || is_built(entry)
            || copies.explain(entry, None)
            || is_made_from(entry, &copies)
        {
            Verdict::Own
        } else {
            Verdict::Foreign
        }
    })
}

/// Whether only `CMake` or a generator makes such a directory.
fn is_of_cmake(directory: NodeRef<'_>) -> bool {
    let name = text(directory);
    let holds = |name: &str| directory.child(name.as_ref()).is_some();
    matches!(
        name,
        "CMakeFiles" | "_deps" | ".cmake" | "_CPack_Packages" | "vcpkg_installed"
    ) || name.ends_with("_autogen")
        || name == "Testing" && (holds("Temporary") || holds("TAG"))
        // What `ExternalProject` builds another project in.
        || name.ends_with("-prefix")
            && directory.child("src".as_ref()).is_some_and(|src| {
                src.children().any(|entry| text(entry).ends_with("-stamp"))
            })
}

fn is_built(entry: NodeRef<'_>) -> bool {
    let name = text(entry);
    let ending = ending(name);
    // A firmware image or a linker map lies next to the program that it is made from.
    let is_beside_program = ["bin", "hex", "map"].contains(&ending.as_str())
        && name.rsplit_once('.').is_some_and(|(stem, _)| {
            entry.parent().is_some_and(|folder| {
                [stem.to_owned(), format!("{stem}.elf")]
                    .iter()
                    .filter_map(|program| folder.child(program.as_ref()))
                    .any(|program| program.kind() == Kind::File)
            })
        });
    !name.is_empty() && ending.is_empty()
        || BUILT.contains(&ending.as_str())
        || is_versioned_library(name)
        || is_beside_program
        // `appTargets-release.cmake`
        || ending == "cmake" && name.contains("Targets-")
        || is_one_of(entry, &NAMED)
}

/// Such as `libfoo.so.1.2`.
fn is_versioned_library(name: &str) -> bool {
    name.split_once(".so.").is_some_and(|(_, version)| {
        version.starts_with(|c: char| c.is_ascii_digit())
            && version.bytes().all(|b| b.is_ascii_digit() || b == b'.')
    })
}

/// Whether the project has the template of a generated file: `config.h.in` for `config.h`, or
/// `shop.proto` for `shop.pb.cc`.
fn is_made_from(entry: NodeRef<'_>, copies: &Copies<'_>) -> bool {
    let name = text(entry);
    [".in", ".cmake", ".cmake.in"]
        .iter()
        .any(|end| copies.has_name(&format!("{name}{end}")))
        || [".pb.h", ".pb.cc"]
            .iter()
            .filter_map(|end| name.strip_suffix(end))
            .any(|stem| copies.has_name(&format!("{stem}.proto")))
}

#[cfg(test)]
mod tests {
    use super::super::super::testing::Sample;
    use super::*;

    #[test]
    fn what_a_build_writes_passes_and_results_are_named() {
        let sample = Sample::new(&[
            ("app/assets/levels/one.json", "1"),
            ("app/build/Makefile", ""),
            ("app/build/CMakeCache.txt", ""),
            ("app/build/cmake_install.cmake", ""),
            ("app/build/bin/app", ""),
            ("app/build/lib/libapp.so.1.2", ""),
            ("app/build/src/CMakeFiles/app.dir/main.cpp.o", ""),
            ("app/build/_deps/lib-src/README.md", ""),
            ("app/src/config.h.in", ""),
            ("app/build/config.h", ""),
            ("app/proto/shop.proto", ""),
            ("app/build/shop.pb.cc", ""),
            ("app/scripts/start.sh", "run"),
            ("app/build/scripts/start.sh", "run"),
            ("app/build/firmware", ""),
            ("app/build/firmware.bin", ""),
            ("app/build/Testing/Temporary/LastTest.log", ""),
            ("app/build/build.ninja", ""),
            ("app/build/appTargets-noconfig.cmake", ""),
            ("app/build/assets/levels/one.json", "1"),
        ]);
        let said = |sample: &Sample| {
            let scan = sample.scan();
            let app = DirView::new(scan.tree.root()).directory("app").unwrap();
            in_build(app.directory("build").unwrap())
        };
        assert_eq!(said(&sample), [""; 0]);
        for added in [
            "bin/results.csv",
            "bin/scores.json",
            "bin/log.txt",
            "plot.png",
            "run.sh",
            "tune.py",
            "try.cpp",
            "other.h",
            "seed.cfg",
            "output.bin",
            "train.log",
            "job.cmake",
            "doc/Testing/notes.md",
        ] {
            sample.add(&format!("app/build/{added}"), "x");
        }
        assert_eq!(said(&sample).len(), 13, "{:?}", said(&sample));
        // A script of the project that was changed in the build, and is as long as before.
        sample.add("app/tools/go.sh", "one");
        sample.add("app/build/tools/go.sh", "two");
        assert!(said(&sample).contains(&"tools/go.sh".to_owned()));
    }

    #[test]
    fn a_project_as_large_as_a_home_directory_explains_nothing() {
        let sample = Sample::new(&[
            ("home/build/CMakeCache.txt", ""),
            ("home/run.sh", "1"),
            ("home/build/run.sh", "1"),
        ]);
        let said = |sample: &Sample| {
            let scan = sample.scan();
            let home = DirView::new(scan.tree.root()).directory("home").unwrap();
            in_build(home.directory("build").unwrap())
        };
        assert_eq!(said(&sample), [""; 0]);
        for number in 0..1_000 {
            sample.add(&format!("home/photos/{number}"), "");
        }
        assert_eq!(said(&sample), ["run.sh"]);
    }
}
