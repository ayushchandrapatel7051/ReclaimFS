//! Recognises build directories of `CMake` and Meson.
//!
//! Both can be told to build where the source is. Such a directory must never be found, so both
//! detectors give up unless they know that the source lies somewhere else.

use std::ffi::OsStr;
use std::fs;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

use super::finding::{Ecosystem, Group, Issue, IssueKind, Recognised, Restoration, is_plain_word};
use super::strangers::also_holds;
use super::view::DirView;
use super::{Clue, Detector};

mod foreign;

pub(super) const DETECTORS: &[&dyn Detector] = &[&CMake, &Meson];

/// The build directory of a `CMake` project.
struct CMake;

impl Detector for CMake {
    fn id(&self) -> &'static str {
        "cmake-build"
    }

    fn clues(&self) -> &'static [Clue] {
        &[Clue::Holds("CMakeCache.txt")]
    }

    fn inspect(&self, directory: DirView<'_>) -> Option<Recognised> {
        directory.directory("CMakeFiles")?;
        // A source directory has one, also after it was moved.
        if directory.child("CMakeLists.txt").is_some() {
            return None;
        }
        let cache = directory.read("CMakeCache.txt")?;
        let source = entry(&cache, "CMAKE_HOME_DIRECTORY:INTERNAL=")?;
        let built_in = entry(&cache, "CMAKE_CACHEFILE_DIR:INTERNAL=")?;
        // Compared as recorded, this also holds for a project that was moved after the build.
        if source.starts_with(&built_in) {
            return None;
        }
        let path = directory.node().path();
        let source_now = fs::canonicalize(&source).ok();
        if source_now.as_ref().is_some_and(|at| at.starts_with(&path)) {
            return None;
        }

        let mut found = Recognised::new("CMake build output", Group::BuildOutput, Ecosystem::Cpp);
        found.evidence = vec![
            "It holds CMakeCache.txt and CMakeFiles, which CMake writes.".into(),
            "The source that it was built from lies outside of it.".into(),
        ];
        if fs::canonicalize(&built_in).ok().as_ref() != Some(&path) {
            let reason = "It was moved or copied after the build.";
            found.review.push(reason.into());
        }
        found.restoration.downloads = directory.directory("_deps").is_some();
        found
            .review
            .extend(also_holds(&foreign::in_build(directory), "the build"));
        match source_now.filter(|at| at.join("CMakeLists.txt").is_file()) {
            None => {
                let detail = "The source that it was built from is not there any more.";
                found.issues.push(Issue::new(IssueKind::NoManifest, detail));
            }
            Some(source) => {
                if !source.join("CMakePresets.json").is_file() {
                    let reason =
                        "There are no presets, so the options of this build would be lost.";
                    found.review.push(reason.into());
                }
                found.restoration.command =
                    name_below(&path, &source).map(|name| format!("cmake -S . -B {name}"));
            }
        }
        Some(found)
    }
}

/// The path on the line of `CMakeCache.txt` that starts with the key.
fn entry(cache: &[u8], key: &str) -> Option<PathBuf> {
    let value = cache
        .split(|&byte| byte == b'\n')
        .find_map(|line| line.strip_prefix(key.as_bytes()))?;
    let path = Path::new(OsStr::from_bytes(value));
    path.is_absolute().then(|| path.to_path_buf())
}

/// The name of the directory, if the source is the directory around it and the name can be typed.
fn name_below<'a>(path: &'a Path, source: &Path) -> Option<&'a str> {
    if path.parent() != Some(source) {
        return None;
    }
    path.file_name()?
        .to_str()
        .filter(|name| is_plain_word(name))
}

/// The build directory of a Meson project.
struct Meson;

impl Detector for Meson {
    fn id(&self) -> &'static str {
        "meson-build"
    }

    fn clues(&self) -> &'static [Clue] {
        &[Clue::Holds("meson-private")]
    }

    fn inspect(&self, directory: DirView<'_>) -> Option<Recognised> {
        directory.directory("meson-private")?;
        let info = directory.directory("meson-info")?;
        // A build directory never holds one, so finding one means that there is source in it.
        let holds_source = directory
            .node()
            .descendants()
            .any(|entry| entry.name() == "meson.build");
        if holds_source {
            return None;
        }
        // The files that describe the build. The one of the whole project is the outermost.
        let files = info.read_json("intro-buildsystem_files.json")?;
        let top = files
            .as_array()?
            .iter()
            .filter_map(|file| Some(Path::new(file.as_str()?)))
            .filter(|file| file.is_absolute() && file.ends_with("meson.build"))
            .min_by_key(|file| file.components().count())?;
        let source = top.parent()?;
        let path = directory.node().path();
        let source_now = fs::canonicalize(source).ok();
        if source.starts_with(&path) || source_now.as_ref().is_some_and(|at| at.starts_with(&path))
        {
            return None;
        }

        let mut found = Recognised::new("Meson build output", Group::BuildOutput, Ecosystem::Cpp);
        found.evidence = vec![
            "It holds meson-private and meson-info, which Meson writes.".into(),
            "The source that it was built from lies outside of it.".into(),
        ];
        match source_now.filter(|at| at.join("meson.build").is_file()) {
            None => {
                let detail = "The source that it was built from is not there any more.";
                found.issues.push(Issue::new(IssueKind::NoManifest, detail));
            }
            Some(source) => {
                let reason = "The options of this build would be lost.";
                found.review.push(reason.into());
                found.restoration = Restoration {
                    command: name_below(&path, &source).map(|name| format!("meson setup {name}")),
                    downloads: false,
                };
            }
        }
        Some(found)
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::symlink;

    use super::super::testing::Sample;
    use super::*;

    /// Adds what `cmake` leaves in a build directory, with paths that start in the sample.
    fn configured(sample: &Sample, directory: &str, built_in: &str, source: &str) {
        let full = |path: &str| sample.path().join(path).display().to_string();
        let cache = format!(
            "# This is the CMakeCache file.\nCMAKE_CACHEFILE_DIR:INTERNAL={}\nCMAKE_HOME_DIRECTORY:INTERNAL={}\n",
            full(built_in),
            full(source)
        );
        sample.add(&format!("{directory}/CMakeCache.txt"), &cache);
        sample.add(&format!("{directory}/CMakeFiles/"), "");
    }

    #[test]
    fn a_build_directory_is_recognised_and_presets_decide_the_risk() {
        let sample = Sample::new(&[
            ("app/CMakeLists.txt", ""),
            ("app/CMakePresets.json", "{}"),
            ("tool/CMakeLists.txt", ""),
        ]);
        configured(&sample, "app/build", "app/build", "app");
        sample.add("app/build/_deps/", "");
        configured(&sample, "tool/out", "tool/out", "tool");
        configured(&sample, "lost/build", "lost/build", "gone");
        configured(&sample, "copy/build", "app/build", "app");
        let found = sample.recognise(DETECTORS);

        let app = &found["app/build"];
        assert_eq!((app.review.len(), app.issues.len()), (0, 0));
        assert!(app.restoration.downloads);
        assert_eq!(
            app.restoration.command.as_deref(),
            Some("cmake -S . -B build")
        );
        let tool = &found["tool/out"];
        assert_eq!(tool.review.len(), 1);
        assert_eq!(
            tool.restoration.command.as_deref(),
            Some("cmake -S . -B out")
        );
        let lost = &found["lost/build"];
        assert_eq!(lost.issues[0].kind, IssueKind::NoManifest);
        assert_eq!(lost.restoration.command, None);
        assert_eq!(found["copy/build"].restoration.command, None);
        assert_eq!(
            found["copy/build"].review,
            ["It was moved or copied after the build."]
        );
    }

    #[test]
    fn a_directory_that_holds_the_source_is_never_found() {
        let sample = Sample::new(&[
            ("in-source/CMakeLists.txt", ""),
            ("nested/src/CMakeLists.txt", ""),
            ("moved/src/CMakeLists.txt", ""),
            ("linked/code/CMakeLists.txt", ""),
            ("no-line/CMakeCache.txt", "CMAKE_BUILD_TYPE:STRING=Debug\n"),
            ("no-line/CMakeFiles/", ""),
        ]);
        configured(&sample, "in-source", "in-source", "in-source");
        configured(&sample, "nested", "nested", "nested/src");
        configured(&sample, "moved", "before", "before/src");
        symlink(sample.path().join("linked"), sample.path().join("alias")).unwrap();
        configured(&sample, "linked", "elsewhere", "alias/code");
        assert_eq!(sample.recognise(DETECTORS).len(), 0);
    }

    #[test]
    fn a_meson_build_directory_is_recognised_unless_it_holds_the_source() {
        let sample = Sample::new(&[("app/meson.build", ""), ("own/src/meson.build", "")]);
        for (directory, source) in [("app/build", "app"), ("own", "own/src")] {
            let file = sample.path().join(source).join("meson.build");
            let files = format!("[\"{}\"]", file.display());
            sample.add(&format!("{directory}/meson-private/"), "");
            sample.add(
                &format!("{directory}/meson-info/intro-buildsystem_files.json"),
                &files,
            );
        }
        let found = sample.recognise(DETECTORS);
        assert_eq!(found.keys().collect::<Vec<_>>(), ["app/build"]);
        let build = &found["app/build"];
        assert_eq!(build.review.len(), 1);
        assert_eq!(
            build.restoration.command.as_deref(),
            Some("meson setup build")
        );
    }
}
