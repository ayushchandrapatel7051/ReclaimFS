//! Recognises what Dart and Flutter build and download, and the Flutter SDK.

use super::finding::{Ecosystem, Group, Installed, Issue, IssueKind, Recognised, Restoration};
use super::strangers::{Verdict, also_holds, foreign_below, is_hex, is_one_of, strangers, text};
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
        found
            .review
            .extend(also_holds(&not_in_build(directory), "Flutter"));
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
        found.review.extend(not_in_dart_tool(directory));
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
        found
            .review
            .extend(also_holds(&not_in_pub_cache(directory), "pub"));
        Some(found)
    }
}

/// What does not belong into the top of `build`. A plugin for Android gets a directory of its own
/// there, which Gradle builds into.
fn not_in_build(build: DirView<'_>) -> Vec<String> {
    const OWN: [&str; 21] = [
        "app/",
        "web/",
        "linux/",
        "windows/",
        "macos/",
        "ios/",
        "flutter_assets/",
        "native_assets/",
        "unit_test_assets/",
        "test_cache/",
        "kotlin/",
        "native_hooks/",
        "hooks_runner/",
        "flutter_build/",
        "intermediates/",
        "host/",
        ".cxx/",
        ".last_build_id",
        ".filecache",
        "*.dill",
        "*.stamp",
    ];
    foreign_below(build, false, |is_report, entry| {
        if is_report {
            // Reports of the build for Android are pages and what they need.
            let kinds = ["*.html", "*.css", "*.js", "*.json", "*.xml", "*.txt"];
            return match entry.kind() {
                Kind::Directory => Verdict::Look(true),
                _ if is_one_of(entry, &kinds) => Verdict::Own,
                _ => Verdict::Foreign,
            };
        }
        if is_one_of(entry, &["reports/"]) {
            return Verdict::Look(true);
        }
        let is_directory = entry.kind() == Kind::Directory;
        let is_gradle_module = is_directory
            && ["intermediates", ".transforms"]
                .iter()
                .any(|name| entry.child(name.as_ref()).is_some());
        let name = text(entry);
        if is_one_of(entry, &OWN) || is_gradle_module || is_directory && is_hex(name, 32) {
            Verdict::Own
        } else {
            Verdict::Foreign
        }
    })
}

/// What does not belong into the top of `.dart_tool`. Packages put directories of their own there,
/// some of which hold the database of the app while it is developed, so those are named as well.
fn not_in_dart_tool(tool: DirView<'_>) -> Option<String> {
    const OWN: [&str; 16] = [
        "package_config.json",
        "package_config_subset",
        "package_graph.json",
        "version",
        "build/",
        "pub/",
        "flutter_build/",
        "flutter_gen/",
        "dartpad/",
        "hooks_runner/",
        "native_assets/",
        "chrome-device/",
        "extension_discovery/",
        "test/",
        "build_resolvers/",
        "widget_preview_scaffold/",
    ];
    strangers(tool, "Dart", |entry| is_one_of(entry, &OWN))
}

/// What does not belong into the pub cache. Old versions of pub kept `credentials.json` in it, which
/// is therefore named.
fn not_in_pub_cache(cache: DirView<'_>) -> Vec<String> {
    #[derive(Clone, Copy)]
    enum Part {
        Top,
        Hosted,
        Host,
    }
    foreign_below(cache, Part::Top, |part, entry| {
        let is_directory = entry.kind() == Kind::Directory;
        match part {
            Part::Top if is_one_of(entry, &["hosted/"]) => Verdict::Look(Part::Hosted),
            Part::Top
                if is_one_of(
                    entry,
                    &[
                        "hosted-hashes/",
                        "git/",
                        "global_packages/",
                        "bin/",
                        "log/",
                        "_temp/",
                        "temp/",
                        "active_roots/",
                        "README.md",
                    ],
                ) =>
            {
                Verdict::Own
            }
            Part::Hosted if is_directory => Verdict::Look(Part::Host),
            Part::Host if is_directory => Verdict::Own,
            Part::Top | Part::Hosted | Part::Host => Verdict::Foreign,
        }
    })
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

    #[test]
    fn what_flutter_dart_and_pub_do_not_write_is_named() {
        let sample = Sample::new(&[
            ("app/pubspec.yaml", ""),
            ("app/pubspec.lock", ""),
            ("app/build/.last_build_id", ""),
            ("app/build/app/outputs/a.apk", ""),
            ("app/build/camera/intermediates/a", ""),
            ("app/build/0123456789abcdef0123456789abcdef/a", ""),
            ("app/build/screens/1.png", ""),
            ("app/.dart_tool/package_config.json", "{}"),
            ("app/.dart_tool/sqflite_common_ffi/databases/app.db", ""),
            (".pub-cache/hosted/pub.dev/a-1.0.0/pubspec.yaml", ""),
            (".pub-cache/credentials.json", "{}"),
        ]);
        let found = sample.recognise(DETECTORS);
        for (path, said) in [
            ("app/build", "screens, which Flutter"),
            ("app/.dart_tool", "sqflite_common_ffi, which Dart"),
            (".pub-cache", "credentials.json, which pub"),
        ] {
            let expected = format!("It also holds {said} did not put there.");
            assert_eq!(found[path].review, [expected], "{path}");
        }
    }
}
