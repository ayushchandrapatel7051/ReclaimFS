//! Recognises what Dart and Flutter build and download, and the Flutter SDK.

use super::finding::{Ecosystem, Group, Installed, Issue, IssueKind, Recognised, Restoration};
use super::view::DirView;
use super::{Clue, Detector};
use crate::tree::Kind;

pub(super) const DETECTORS: &[&dyn Detector] = &[&Build, &DartTool, &PubCache, &Sdk];

fn recognised(title: &'static str, group: Group) -> Recognised {
    Recognised::new(title, group, Ecosystem::Flutter)
}

/// An issue if neither the project nor the workspace around it pins its packages.
fn missing_lockfile(project: DirView<'_>) -> Vec<Issue> {
    if project.nearest_with(&["pubspec.lock"]).is_some() {
        return Vec::new();
    }
    let detail = "There is no pubspec.lock, so a new build can use other versions.";
    vec![Issue::new(IssueKind::NoLockfile, detail)]
}

/// What the Flutter tool builds in a project.
struct Build;

impl Detector for Build {
    fn id(&self) -> &'static str {
        "flutter-build"
    }

    fn clues(&self) -> &'static [Clue] {
        &[Clue::Named("build")]
    }

    fn inspect(&self, directory: DirView<'_>) -> Option<Recognised> {
        let project = directory.parent()?;
        if !project.has_file("pubspec.yaml") {
            return None;
        }
        let mark = flutter_mark(directory)?;
        let mut found = recognised("Flutter build output", Group::BuildOutput);
        found.evidence = vec![
            format!("It holds {mark}, which the Flutter tool writes."),
            "pubspec.yaml is next to it.".into(),
        ];
        found.issues = missing_lockfile(project);
        // Which command built it depends on the platform.
        found.restoration = Restoration {
            command: Some("flutter build".into()),
            downloads: true,
        };
        found.cleanup = Some("flutter clean".into());
        Some(found)
    }
}

fn flutter_mark(build: DirView<'_>) -> Option<&'static str> {
    if let Some(name) = ["unit_test_assets", "test_cache"]
        .into_iter()
        .find(|name| build.directory(name).is_some())
    {
        return Some(name);
    }
    // Each platform has these at its own depth.
    build
        .node()
        .descendants()
        .find_map(|entry| match (entry.name().to_str()?, entry.kind()) {
            ("flutter_assets", Kind::Directory) => Some("flutter_assets"),
            (".last_build_id", Kind::File) => Some(".last_build_id"),
            _ => None,
        })
}

/// What Dart keeps in a project: where its packages are, and results of its tools.
struct DartTool;

impl Detector for DartTool {
    fn id(&self) -> &'static str {
        "dart-tool"
    }

    fn clues(&self) -> &'static [Clue] {
        &[Clue::Named(".dart_tool")]
    }

    fn inspect(&self, directory: DirView<'_>) -> Option<Recognised> {
        let project = directory.parent()?;
        if !project.has_file("pubspec.yaml") || !directory.has_file("package_config.json") {
            return None;
        }
        let mut found = recognised("Dart tool cache", Group::Cache);
        found.evidence = vec![
            "It holds package_config.json, which Dart writes.".into(),
            "pubspec.yaml is next to it.".into(),
        ];
        found.issues = missing_lockfile(project);
        Some(found)
    }
}

/// The packages that pub downloaded for all projects.
struct PubCache;

impl Detector for PubCache {
    fn id(&self) -> &'static str {
        "pub-cache"
    }

    fn clues(&self) -> &'static [Clue] {
        &[Clue::Named(".pub-cache")]
    }

    fn inspect(&self, directory: DirView<'_>) -> Option<Recognised> {
        directory.directory("hosted")?;
        let mut found = recognised("Pub packages", Group::Cache);
        found.evidence = vec!["It holds hosted, where pub puts downloaded packages.".into()];
        let has_tools = directory
            .directory("global_packages")
            .is_some_and(|tools| tools.directories().next().is_some());
        if has_tools {
            found.review = vec![
                "It holds tools that were activated for all projects, which do not come back by \
                 themselves."
                    .into(),
            ];
        }
        found.restoration.downloads = true;
        found.cleanup = Some("dart pub cache clean".into());
        Some(found)
    }
}

/// An installed Flutter SDK. It is a Git clone, so local changes in it protect it.
struct Sdk;

impl Detector for Sdk {
    fn id(&self) -> &'static str {
        "flutter-sdk"
    }

    fn clues(&self) -> &'static [Clue] {
        &[Clue::Holds("packages")]
    }

    fn inspect(&self, directory: DirView<'_>) -> Option<Recognised> {
        if !directory.directory("bin")?.has_file("flutter") {
            return None;
        }
        directory.directory("packages")?.directory("flutter")?;
        let mut found = recognised("Flutter SDK", Group::Toolchain);
        found.evidence = vec!["It holds bin/flutter and packages/flutter.".into()];
        found.restoration.downloads = true;
        found.installed = version(directory)
            .map(|version| Installed {
                name: "Flutter",
                version,
            })
            .into_iter()
            .collect();
        Some(found)
    }
}

/// Newer releases write it into their cache, older ones into a file at the top.
fn version(sdk: DirView<'_>) -> Option<String> {
    let written = sdk
        .directory("bin")
        .and_then(|bin| bin.directory("cache"))
        .and_then(|cache| cache.read_json("flutter.version.json"))
        .and_then(|json| Some(json.get("frameworkVersion")?.as_str()?.to_owned()));
    let version = written.or_else(|| Some(sdk.read_text("version")?.trim().to_owned()))?;
    (!version.is_empty()).then_some(version)
}

#[cfg(test)]
mod tests {
    use super::super::testing::Sample;
    use super::*;

    #[test]
    fn build_output_is_recognised_by_what_flutter_writes() {
        for mark in [
            "flutter_assets/a",
            "linux/x64/release/bundle/data/flutter_assets/a",
            "web/.last_build_id",
            "unit_test_assets/a",
            "test_cache/a",
        ] {
            let path = format!("web-app/build/{mark}");
            let sample = Sample::new(&[
                ("web-app/pubspec.yaml", ""),
                ("web-app/pubspec.lock", ""),
                (&path, ""),
            ]);
            let found = sample.recognise(DETECTORS);
            assert_eq!(found["web-app/build"].issues, [], "{mark}");
        }
    }

    #[test]
    fn a_missing_lockfile_is_an_issue() {
        let sample = Sample::new(&[
            ("web-app/pubspec.yaml", ""),
            ("web-app/build/flutter_assets/a", ""),
            ("web-app/.dart_tool/package_config.json", "{}"),
        ]);
        let found = sample.recognise(DETECTORS);
        assert_eq!(found.len(), 2);
        for finding in found.values() {
            assert_eq!(finding.issues[0].kind, IssueKind::NoLockfile);
        }
    }

    #[test]
    fn names_alone_are_not_enough() {
        let sample = Sample::new(&[
            ("web-app/pubspec.yaml", ""),
            ("web-app/build/notes.txt", ""),
            ("web-app/.dart_tool/notes.txt", ""),
            ("loose/build/flutter_assets/a", ""),
            ("loose/.dart_tool/package_config.json", "{}"),
            ("backup/.pub-cache/notes.txt", ""),
            ("tool/bin/flutter", ""),
            ("tool/packages/other/a", ""),
        ]);
        let found = sample.recognise(DETECTORS);
        assert_eq!(found.len(), 0, "{found:?}");
    }

    #[test]
    fn activated_tools_in_the_pub_cache_need_a_look() {
        let sample = Sample::new(&[
            ("a/.pub-cache/hosted/pub.dev/x/a", ""),
            ("b/.pub-cache/hosted/pub.dev/x/a", ""),
            ("b/.pub-cache/global_packages/cli_tool/a", ""),
        ]);
        let found = sample.recognise(DETECTORS);
        assert_eq!(found["a/.pub-cache"].review.len(), 0);
        assert_eq!(found["b/.pub-cache"].review.len(), 1);
    }

    #[test]
    fn the_sdk_is_a_tool_with_a_version() {
        let sample = Sample::new(&[
            ("new/bin/flutter", ""),
            ("new/packages/flutter/pubspec.yaml", ""),
            (
                "new/bin/cache/flutter.version.json",
                r#"{"frameworkVersion":"3.24.0"}"#,
            ),
            ("old/bin/flutter", ""),
            ("old/packages/flutter/pubspec.yaml", ""),
            ("old/version", "3.0.0\n"),
        ]);
        let found = sample.recognise(DETECTORS);
        assert_eq!(found["new"].group, Group::Toolchain);
        assert_eq!(found["new"].installed[0].version, "3.24.0");
        assert_eq!(found["old"].installed[0].version, "3.0.0");
    }
}
