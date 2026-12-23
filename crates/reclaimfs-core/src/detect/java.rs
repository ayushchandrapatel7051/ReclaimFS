//! Recognises what Maven and Gradle build and download, and installed JDKs.

use std::collections::HashSet;

use super::finding::{
    Confidence, Ecosystem, Group, Installed, Issue, IssueKind, Recognised, Restoration,
    is_plain_word,
};
use super::strangers::also_holds;
use super::view::DirView;
use super::{Clue, Detector};
use crate::tree::Kind;

mod foreign;

pub(super) const DETECTORS: &[&dyn Detector] = &[
    &MavenTarget,
    &GradleBuild,
    &GradleProjectCache,
    &GradleCache,
    &GradleDistribution,
    &MavenRepository,
    &Jdk,
];

const GRADLE_BUILD_FILES: [&str; 2] = ["build.gradle", "build.gradle.kts"];
const GRADLE_PROJECT_FILES: [&str; 4] = [
    "build.gradle",
    "build.gradle.kts",
    "settings.gradle",
    "settings.gradle.kts",
];

fn recognised(title: &'static str, group: Group) -> Recognised {
    Recognised::new(title, group, Ecosystem::Java)
}

/// What Maven builds in a project.
struct MavenTarget;

impl Detector for MavenTarget {
    fn id(&self) -> &'static str {
        "maven-target"
    }

    fn clues(&self) -> &'static [Clue] {
        &[Clue::Named("target")]
    }

    fn inspect(&self, directory: DirView<'_>) -> Option<Recognised> {
        let project = directory.parent()?;
        if !project.has_file("pom.xml") {
            return None;
        }
        let written = [
            "maven-status",
            "maven-archiver",
            "surefire-reports",
            "failsafe-reports",
        ]
        .into_iter()
        .find(|name| directory.directory(name).is_some());
        let mut found = recognised("Maven build output", Group::BuildOutput);
        let mark = if let Some(name) = written {
            format!("It holds {name}, which Maven writes.")
        } else {
            // Other tools write folders of these names as well.
            let name = ["classes", "test-classes"]
                .into_iter()
                .find(|name| directory.directory(name).is_some())?;
            found.confidence = Confidence::Inferred;
            format!("It holds {name}.")
        };
        found.evidence = vec![mark, "pom.xml is next to it.".into()];
        let is_module = project
            .parent()
            .is_some_and(|around| around.has_file("pom.xml"));
        let pom = project.read_text("pom.xml").unwrap_or_default();
        found.issues = changing_versions(project, "pom.xml", |pom| {
            pom_asks_for_changing(&without_own_version(pom, is_module))
        });
        found.restoration = Restoration {
            command: Some("mvn package".into()),
            downloads: true,
        };
        found.cleanup = Some("mvn clean".into());
        found
            .review
            .extend(also_holds(&foreign::in_maven(directory, &pom), "Maven"));
        Some(found)
    }
}

/// What Gradle builds in a project.
struct GradleBuild;

impl Detector for GradleBuild {
    fn id(&self) -> &'static str {
        "gradle-build"
    }

    fn clues(&self) -> &'static [Clue] {
        &[Clue::Named("build")]
    }

    fn inspect(&self, directory: DirView<'_>) -> Option<Recognised> {
        let project = directory.parent()?;
        let build_file = GRADLE_BUILD_FILES
            .into_iter()
            .find(|name| project.has_file(name))?;
        let mark = gradle_mark(directory)?;
        let mut found = recognised("Gradle build output", Group::BuildOutput);
        found.evidence = vec![
            format!("It holds {mark}, which Gradle writes."),
            format!("{build_file} is next to it."),
        ];
        found.issues = changing_versions(project, build_file, gradle_asks_for_changing);
        let gradle = gradle_command(project);
        found.restoration = Restoration {
            command: Some(format!("{gradle} build")),
            downloads: true,
        };
        found.cleanup = Some(format!("{gradle} clean"));
        found.review.extend(also_holds(
            &foreign::in_gradle_build(directory, &gradle_names(project)),
            "Gradle",
        ));
        Some(found)
    }
}

/// The names that the archives of a project start with: its folder, and what the settings call it.
fn gradle_names(project: DirView<'_>) -> Vec<String> {
    let settings = ["settings.gradle", "settings.gradle.kts"]
        .iter()
        .find_map(|name| project.read_text(name))
        .unwrap_or_default();
    let called = settings.lines().find_map(|line| {
        let value = line.trim().strip_prefix("rootProject.name")?;
        let value = value.trim().strip_prefix('=')?.trim();
        Some(value.trim_matches(['\'', '"']).to_owned())
    });
    let folder = Some(project.name().to_owned());
    [folder, called]
        .into_iter()
        .flatten()
        .filter(|name| !name.is_empty())
        .collect()
}

/// How Gradle is called in a project. In a build of several projects the wrapper lies further up.
fn gradle_command(project: DirView<'_>) -> String {
    let Some((root, _)) = project.nearest_with(&["gradlew"]) else {
        return "gradle".into();
    };
    let steps = std::iter::once(project)
        .chain(project.ancestors())
        .take_while(|directory| directory.node().id() != root.node().id())
        .count();
    match steps {
        0 => "./gradlew".into(),
        _ => format!("{}gradlew", "../".repeat(steps)),
    }
}

/// Something in a `build` directory that Gradle or its plugins write. A name that people use for
/// their own build logic, such as `scripts`, does not count.
fn gradle_mark(build: DirView<'_>) -> Option<&'static str> {
    let holds = |name: &str, is_wanted: &dyn Fn(&str) -> bool| {
        build
            .directory(name)
            .is_some_and(|inner| inner.directories().any(|entry| is_wanted(entry.name())))
    };
    let is_task = |name: &str| name.starts_with("compile") || name == "jar" || name == "war";
    if holds("tmp", &is_task) {
        Some("tmp with the files of a task")
    } else if holds("classes", &|name| {
        matches!(name, "java" | "kotlin" | "groovy" | "scala")
    }) {
        Some("classes by language")
    } else if holds("kotlin", &|name| name.starts_with("compile")) {
        Some("kotlin with the files of a task")
    } else if holds("reports", &|name| name == "problems") {
        Some("reports/problems")
    } else if build.directory("intermediates").is_some() {
        Some("intermediates")
    } else if build.directory("libs").is_some_and(|libs| {
        [".jar", ".war", ".aar", ".klib"]
            .iter()
            .any(|ending| has_file_ending(libs, ending))
    }) {
        Some("libs with an archive")
    } else {
        None
    }
}

fn has_file_ending(directory: DirView<'_>, ending: &str) -> bool {
    directory.node().children().any(|entry| {
        entry.kind() == Kind::File
            && entry
                .name()
                .to_str()
                .is_some_and(|name| name.ends_with(ending))
    })
}

/// An issue if the build file next to the output does not pin what it uses. Maven and Gradle have
/// no lockfile by default, and exact versions in the build file do the same.
fn changing_versions(
    project: DirView<'_>,
    build_file: &str,
    asks_for_changing: impl Fn(&str) -> bool,
) -> Vec<Issue> {
    let detail = match project.read_text(build_file) {
        Some(text) if !asks_for_changing(&text) => return Vec::new(),
        Some(_) => format!(
            "{build_file} asks for changing versions, so a new build can use other versions."
        ),
        None => format!("{build_file} could not be read, so its versions are not known."),
    };
    vec![Issue::new(IssueKind::NoLockfile, detail)]
}

/// Leaves out the version that the project gives itself, which is a snapshot while people work on it.
/// For the module of a larger build the version of its parent goes as well: both are built together.
fn without_own_version(pom: &str, is_module: bool) -> String {
    let without = |text: &str| match (text.find("<version>"), text.find("</version>")) {
        (Some(start), Some(end)) if start < end => [&text[..start], &text[end..]].concat(),
        _ => text.to_owned(),
    };
    // By convention these come after it.
    let end = ["<properties>", "<dependenc", "<build>", "<profiles>"]
        .iter()
        .filter_map(|tag| pom.find(tag))
        .min()
        .unwrap_or(pom.len());
    let (head, rest) = pom.split_at(end);
    let (parent, own) = head.split_once("</parent>").unwrap_or(("", head));
    let parent = if is_module {
        without(parent)
    } else {
        parent.to_owned()
    };
    [&parent, &without(own), rest].concat()
}

/// A plain text search that rather finds too much.
fn pom_asks_for_changing(pom: &str) -> bool {
    ["SNAPSHOT", ">LATEST<", ">RELEASE<"]
        .iter()
        .any(|word| pom.contains(word))
        || opens_range(pom, &['>'])
}

fn gradle_asks_for_changing(script: &str) -> bool {
    // The version that the project gives itself says nothing about what it needs.
    let is_own = |line: &str| {
        let value = line.trim_start().strip_prefix("version");
        value.is_some_and(|value| value.trim_start().starts_with(['=', '\'', '"']))
    };
    let script: Vec<_> = script.lines().filter(|line| !is_own(line)).collect();
    let script = script.join("\n");
    let words = [
        "SNAPSHOT",
        "latest.release",
        "latest.integration",
        "LATEST",
        ":RELEASE",
        "'RELEASE'",
        "\"RELEASE\"",
    ];
    // `1.+`, `2.5+` or `+` alone at the end of a version.
    let has_plus = script.match_indices('+').any(|(at, _)| {
        let before = script[..at].chars().next_back();
        let after = script[at + 1..].chars().next();
        before.is_some_and(|c| c.is_ascii_digit() || ".:'\"".contains(c))
            && after.is_some_and(|c| "'\"@:".contains(c))
    });
    words.iter().any(|word| script.contains(word))
        || has_plus
        || opens_range(&script, &[':', '\'', '"'])
}

/// Whether a version range such as `[1.0,2.0)` starts after one of these characters.
fn opens_range(text: &str, before: &[char]) -> bool {
    text.match_indices(['[', '(']).any(|(at, _)| {
        text[..at].ends_with(before)
            && text[at + 1..].starts_with(|c: char| c.is_ascii_digit() || c == ',')
    })
}

/// What Gradle keeps in a project to skip work that is done.
struct GradleProjectCache;

impl Detector for GradleProjectCache {
    fn id(&self) -> &'static str {
        "gradle-project-cache"
    }

    fn clues(&self) -> &'static [Clue] {
        &[Clue::Named(".gradle")]
    }

    fn inspect(&self, directory: DirView<'_>) -> Option<Recognised> {
        let project = directory.parent()?;
        let in_project = GRADLE_PROJECT_FILES
            .iter()
            .any(|name| project.has_file(name));
        // The home of Gradle has the same name and holds much more.
        let is_home = ["caches", "wrapper", "jdks", "daemon"]
            .iter()
            .any(|name| directory.directory(name).is_some());
        if !in_project || is_home {
            return None;
        }
        let is_written = |name: &str| {
            name == "buildOutputCleanup"
                || (name.contains('.')
                    && name.starts_with(|c: char| c.is_ascii_digit())
                    && name.split(['.', '-']).nth(1).is_some_and(|part| {
                        !part.is_empty() && part.chars().all(|c| c.is_ascii_digit())
                    }))
        };
        let mark = directory
            .directories()
            .map(DirView::name)
            .filter(|name| is_written(name))
            .min()?;
        let mut found = recognised("Gradle project cache", Group::Cache);
        found.evidence = vec![
            format!("It holds {mark}, which Gradle writes."),
            "A Gradle build or settings file is next to it.".into(),
        ];
        found
            .review
            .extend(also_holds(&foreign::in_project_cache(directory), "Gradle"));
        Some(found)
    }
}

/// Whether this can be the directory in which Gradle keeps what all projects share.
fn is_gradle_home(directory: DirView<'_>) -> bool {
    directory.name() == ".gradle"
        || ["wrapper", "daemon", "native"]
            .iter()
            .any(|name| directory.directory(name).is_some())
}

/// The downloads and results that Gradle shares between projects.
struct GradleCache;

impl Detector for GradleCache {
    fn id(&self) -> &'static str {
        "gradle-cache"
    }

    fn clues(&self) -> &'static [Clue] {
        &[Clue::Named("caches")]
    }

    fn inspect(&self, directory: DirView<'_>) -> Option<Recognised> {
        if !is_gradle_home(directory.parent()?) {
            return None;
        }
        let mark = directory
            .directories()
            .map(DirView::name)
            .filter(|name| *name == "modules-2" || name.starts_with("jars-"))
            .max()?;
        let mut found = recognised("Gradle cache", Group::Cache);
        found.evidence = vec![format!("It holds {mark}, which Gradle writes.")];
        found.restoration.downloads = true;
        found
            .review
            .extend(also_holds(&foreign::in_shared_cache(directory), "Gradle"));
        Some(found)
    }
}

/// One version of Gradle that a wrapper downloaded.
struct GradleDistribution;

impl Detector for GradleDistribution {
    fn id(&self) -> &'static str {
        "gradle-distribution"
    }

    fn clues(&self) -> &'static [Clue] {
        &[Clue::Within("dists")]
    }

    fn inspect(&self, directory: DirView<'_>) -> Option<Recognised> {
        let dists = directory.parent()?;
        if dists.name() != "dists" || dists.parent()?.name() != "wrapper" {
            return None;
        }
        let name = directory.name().strip_prefix("gradle-")?;
        let version = name
            .strip_suffix("-bin")
            .or_else(|| name.strip_suffix("-all"))?;
        // The wrapper puts each download into a directory named by a hash of its address.
        let mut complete = false;
        let mut started = false;
        for download in directory.directories() {
            complete |= has_file_ending(download, ".ok");
            started |= has_file_ending(download, ".lck") || has_file_ending(download, ".part");
        }
        if !complete && !started {
            return None;
        }
        let mut found = recognised("Gradle", Group::Toolchain);
        found.evidence = vec!["It holds a download of the Gradle wrapper.".into()];
        if !complete {
            let detail = "The download was not finished.";
            found.issues = vec![Issue::new(IssueKind::Incomplete, detail)];
        }
        found.restoration.downloads = true;
        found.installed = vec![Installed {
            name: "Gradle",
            version: version.into(),
        }];
        Some(found)
    }
}

/// The local repository of Maven.
struct MavenRepository;

impl Detector for MavenRepository {
    fn id(&self) -> &'static str {
        "maven-repository"
    }

    fn clues(&self) -> &'static [Clue] {
        &[Clue::Named("repository")]
    }

    fn inspect(&self, directory: DirView<'_>) -> Option<Recognised> {
        if directory.parent()?.name() != ".m2" {
            return None;
        }
        let mut is_repository = false;
        // The directories of the artifacts that Maven installed from this computer.
        let mut local = HashSet::new();
        for entry in directory.node().descendants() {
            let Some(name) = entry.name().to_str() else {
                continue;
            };
            if entry.kind() != Kind::File {
                continue;
            }
            let is_local = name == "maven-metadata-local.xml";
            is_repository |= is_local
                || name == "_remote.repositories"
                || entry.name().as_encoded_bytes().ends_with(b".pom");
            if is_local && let Some(mut artifact) = entry.parent() {
                // A snapshot has such a file for the version as well.
                if artifact.name().as_encoded_bytes().ends_with(b"-SNAPSHOT") {
                    artifact = artifact.parent().unwrap_or(artifact);
                }
                local.insert(artifact.id());
            }
        }
        if !is_repository {
            return None;
        }
        let mut found = recognised("Maven packages", Group::Cache);
        found.evidence = vec!["It lies in .m2 and holds files that Maven writes.".into()];
        found.review = vec![
            "It can hold artifacts that were installed locally and exist nowhere else.".into(),
        ];
        let detail = match local.len() {
            0 => None,
            1 => Some("1 artifact in it was installed from this computer.".into()),
            count => Some(format!(
                "{count} artifacts in it were installed from this computer."
            )),
        };
        found.issues = detail
            .map(|detail: String| Issue::new(IssueKind::LocalPackages, detail))
            .into_iter()
            .collect();
        found.restoration.downloads = true;
        Some(found)
    }
}

/// A JDK that SDKMAN, `IntelliJ` or Gradle downloaded.
struct Jdk;

impl Detector for Jdk {
    fn id(&self) -> &'static str {
        "jdk"
    }

    fn clues(&self) -> &'static [Clue] {
        &[Clue::Holds("release")]
    }

    fn inspect(&self, directory: DirView<'_>) -> Option<Recognised> {
        let parent = directory.parent()?;
        let is_sdkman = parent.name() == "java" && parent.parent()?.name() == "candidates";
        // Gradle unpacks into `jdks`, or into a directory of its own in there.
        let is_gradle = std::iter::successors(Some(parent), |above| above.parent())
            .take(2)
            .any(|above| above.name() == "jdks" && above.parent().is_some_and(is_gradle_home));
        if !is_sdkman && !is_gradle && parent.name() != ".jdks" {
            return None;
        }
        if !directory.directory("bin")?.has_file("java") {
            return None;
        }
        let release = directory.read_text("release")?;
        let version = release
            .lines()
            .find_map(|line| line.strip_prefix("JAVA_VERSION="))?
            .trim()
            .trim_matches('"');
        if version.is_empty() {
            return None;
        }
        let mut found = recognised("Java development kit", Group::Toolchain);
        found.evidence = vec!["It holds bin/java and a release file with a Java version.".into()];
        found.restoration.downloads = true;
        let name = directory.name();
        if is_sdkman && is_plain_word(name) {
            found.cleanup = Some(format!("sdk uninstall java {name}"));
            found.restoration.command = Some(format!("sdk install java {name}"));
        }
        found.installed = vec![Installed {
            name: "Java",
            version: version.into(),
        }];
        Some(found)
    }
}

#[cfg(test)]
mod tests {
    use super::super::testing::Sample;
    use super::*;

    const POM: &str = "<project><version>1.0</version></project>";

    fn found(files: &[(&str, &str)]) -> std::collections::BTreeMap<String, Recognised> {
        Sample::new(files).recognise(DETECTORS)
    }

    fn kinds(found: &Recognised) -> Vec<IssueKind> {
        found.issues.iter().map(|issue| issue.kind).collect()
    }

    #[test]
    fn maven_output_is_recognised_by_what_maven_writes() {
        let found = found(&[
            ("web-app/pom.xml", POM),
            ("web-app/target/maven-status/a.lst", ""),
            ("lib/pom.xml", POM),
            ("lib/target/classes/a.properties", ""),
            ("notes/pom.xml", POM),
            ("notes/target/goals.txt", ""),
            ("loose/target/maven-status/a.lst", ""),
        ]);
        assert_eq!(found.len(), 2);
        let app = &found["web-app/target"];
        assert_eq!(app.confidence, Confidence::Confirmed);
        assert_eq!(app.issues, []);
        assert_eq!(app.cleanup.as_deref(), Some("mvn clean"));
        assert_eq!(found["lib/target"].confidence, Confidence::Inferred);
    }

    #[test]
    fn gradle_output_is_recognised_by_what_gradle_writes() {
        for mark in [
            "tmp/compileJava/a",
            "tmp/jar/MANIFEST.MF",
            "classes/java/main/A.class",
            "libs/cli-tool-1.0.jar",
            "reports/problems/problems-report.html",
            "kotlin/compileKotlin/a",
            "intermediates/a",
        ] {
            let path = format!("cli-tool/build/{mark}");
            let found = found(&[("cli-tool/build.gradle.kts", ""), (&path, "")]);
            let build = &found["cli-tool/build"];
            assert_eq!(build.cleanup.as_deref(), Some("gradle clean"), "{mark}");
            assert_eq!(build.issues, [], "{mark}");
        }
    }

    #[test]
    fn a_build_directory_with_build_logic_is_left_alone() {
        let found = found(&[
            ("app/build.gradle", ""),
            ("app/build/scripts/release.gradle", ""),
            ("app/build/icon.png", ""),
            ("app/build/libs/readme.txt", ""),
            // Gradle wrote it, but no build file says whose it is.
            ("loose/build/classes/java/main/A.class", ""),
        ]);
        assert_eq!(found.len(), 0, "{found:?}");
    }

    #[test]
    fn the_wrapper_is_used_if_there_is_one() {
        let found = found(&[
            ("app/build.gradle", ""),
            ("app/gradlew", ""),
            ("app/build/tmp/jar/MANIFEST.MF", ""),
            ("app/core/api/build.gradle", ""),
            ("app/core/api/build/tmp/jar/MANIFEST.MF", ""),
        ]);
        let api = &found["app/core/api/build"];
        assert_eq!(api.cleanup.as_deref(), Some("../../gradlew clean"));
        let build = &found["app/build"];
        assert_eq!(build.cleanup.as_deref(), Some("./gradlew clean"));
        assert_eq!(
            build.restoration.command.as_deref(),
            Some("./gradlew build")
        );
    }

    #[test]
    fn changing_versions_are_told_from_fixed_ones() {
        for script in [
            "implementation 'a:b:1.+'",
            "implementation 'a:b:2.5+'",
            "implementation \"a:b:+\"",
            "version: '+'",
            "implementation 'a:b:latest.release'",
            "implementation 'a:b:1.0-SNAPSHOT'",
            "implementation 'a:b:[1.0,2.0)'",
            "implementation 'a:b:RELEASE'",
            "implementation group: 'a',\n  version: '1.0-SNAPSHOT'",
        ] {
            assert!(gradle_asks_for_changing(script), "{script}");
        }
        for script in [
            "implementation 'a:b:1.2.3'",
            "implementation 'a:b:5.3.1.RELEASE'",
            "println 'a' + name",
            "count += 1; def all = files[0]",
            "group = 'demo'\nversion = '1.0-SNAPSHOT'\n",
            "  version '1.0-SNAPSHOT'",
        ] {
            assert!(!gradle_asks_for_changing(script), "{script}");
        }
        for version in ["1.0-SNAPSHOT", "LATEST", "RELEASE", "[1.0,)", "(,2.0]"] {
            let pom = format!("<version>{version}</version>");
            assert!(pom_asks_for_changing(&pom), "{version}");
        }
        for text in [POM, "<version>5.3.1.RELEASE</version><name>a (b)</name>"] {
            assert!(!pom_asks_for_changing(text), "{text}");
        }
    }

    #[test]
    fn the_version_of_the_project_itself_does_not_count() {
        let own = "<project><version>2-SNAPSHOT</version><dependencies></dependencies>";
        let needed = "<dependencies><version>2-SNAPSHOT</version></dependencies>";
        let parent = "<parent><version>2-SNAPSHOT</version></parent>";
        for (pom, is_module, expected) in [
            (own.to_owned(), false, false),
            (format!("{own}{needed}"), false, true),
            (needed.to_owned(), false, true),
            (format!("{parent}{own}"), false, true),
            (format!("{parent}{own}"), true, false),
            (format!("{parent}{needed}"), true, true),
        ] {
            let rest = without_own_version(&pom, is_module);
            assert_eq!(pom_asks_for_changing(&rest), expected, "{pom} {is_module}");
        }
    }

    #[test]
    fn a_changing_version_in_the_build_file_is_an_issue() {
        let found = found(&[
            ("lib/pom.xml", "<dependency><version>2.0-SNAPSHOT</version>"),
            ("lib/target/maven-archiver/pom.properties", ""),
            ("app/build.gradle", "implementation 'a:b:1.+'"),
            ("app/build/tmp/jar/MANIFEST.MF", ""),
        ]);
        assert_eq!(kinds(&found["lib/target"]), [IssueKind::NoLockfile]);
        assert_eq!(kinds(&found["app/build"]), [IssueKind::NoLockfile]);
    }

    #[test]
    fn the_caches_of_gradle_are_recognised() {
        let found = found(&[
            ("app/settings.gradle", ""),
            ("app/.gradle/8.5/fileHashes/a.bin", ""),
            ("old/build.gradle", ""),
            ("old/.gradle/buildOutputCleanup/cache.properties", ""),
            ("home/user/.gradle/caches/modules-2/a", ""),
            ("home/user/.gradle/caches/jars-9/a", ""),
            // Near misses.
            ("notes/.gradle/8.5/a", ""),
            ("new/build.gradle", ""),
            ("new/.gradle/my.notes", ""),
            ("tool/caches/modules-2/a", ""),
            ("other/.gradle/caches/readme", ""),
        ]);
        let paths: Vec<_> = found.keys().map(String::as_str).collect();
        assert_eq!(
            paths,
            ["app/.gradle", "home/user/.gradle/caches", "old/.gradle"]
        );
        assert_eq!(found["app/.gradle"].group, Group::Cache);
        assert_eq!(found["home/user/.gradle/caches"].title, "Gradle cache");
    }

    #[test]
    fn each_downloaded_gradle_is_a_tool() {
        let found = found(&[
            (
                ".gradle/wrapper/dists/gradle-8.5-bin/abc/gradle-8.5-bin.zip.ok",
                "",
            ),
            (
                ".gradle/wrapper/dists/gradle-7.6-all/def/gradle-7.6-all.zip.part",
                "",
            ),
            (".gradle/wrapper/dists/gradle-6.0-bin/readme", ""),
            (".m2/wrapper/dists/apache-maven-3.9.6-bin/abc/a.ok", ""),
        ]);
        assert_eq!(found.len(), 2);
        let complete = &found[".gradle/wrapper/dists/gradle-8.5-bin"];
        assert_eq!(complete.group, Group::Toolchain);
        assert_eq!(complete.installed[0].version, "8.5");
        let partial = &found[".gradle/wrapper/dists/gradle-7.6-all"];
        assert_eq!(kinds(partial), [IssueKind::Incomplete]);
    }

    #[test]
    fn the_maven_repository_always_needs_a_look() {
        let found = found(&[
            ("a/.m2/repository/org/lib/1.0/lib-1.0.pom", ""),
            ("b/.m2/repository/demo/app/maven-metadata-local.xml", ""),
            (
                "b/.m2/repository/demo/app/1-SNAPSHOT/maven-metadata-local.xml",
                "",
            ),
            ("b/.m2/repository/demo/api/maven-metadata-local.xml", ""),
            ("c/.m2/repository/notes.txt", ""),
            ("d/repository/org/lib/1.0/lib-1.0.pom", ""),
        ]);
        assert_eq!(found.len(), 2);
        let downloaded = &found["a/.m2/repository"];
        assert_eq!(downloaded.issues, []);
        assert_eq!(downloaded.review.len(), 1);
        let installed = &found["b/.m2/repository"];
        assert_eq!(kinds(installed), [IssueKind::LocalPackages]);
        assert_eq!(
            installed.issues[0].detail,
            "2 artifacts in it were installed from this computer."
        );
    }

    #[test]
    fn jdks_are_recognised_where_tools_put_them() {
        let release = "IMPLEMENTOR=\"x\"\nJAVA_VERSION=\"17.0.2\"\n";
        let mut files = Vec::new();
        let jdks = [
            ".sdkman/candidates/java/17.0.2-tem",
            ".jdks/temurin-17",
            ".gradle/jdks/temurin-17",
            ".gradle/jdks/vendor-17-linux/jdk-17",
            // Somewhere else.
            "tools/jdk-17",
        ];
        for jdk in jdks {
            files.push((format!("{jdk}/release"), release));
            files.push((format!("{jdk}/bin/java"), ""));
        }
        // No Java.
        files.push((".jdks/broken/release".into(), release));
        files.push((".jdks/other/release".into(), "NAME=x\n"));
        files.push((".jdks/other/bin/java".into(), ""));
        let files: Vec<_> = files.iter().map(|(p, c)| (p.as_str(), *c)).collect();
        let found = found(&files);
        let mut expected = jdks[..4].to_vec();
        expected.sort_unstable();
        assert_eq!(found.keys().collect::<Vec<_>>(), expected);
        let sdkman = &found[jdks[0]];
        assert_eq!(sdkman.installed[0].version, "17.0.2");
        assert_eq!(
            sdkman.cleanup.as_deref(),
            Some("sdk uninstall java 17.0.2-tem")
        );
        assert_eq!(found[jdks[1]].cleanup, None);
    }
}
