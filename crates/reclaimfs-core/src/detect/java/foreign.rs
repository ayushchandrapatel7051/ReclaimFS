//! What lies in the directories of Maven and Gradle although they did not put it there.
//!
//! Where a build copies from the project, such as classes and resources, the names are free and
//! nothing is looked into. Elsewhere, what a tool puts there is known by its kind.

use super::super::strangers::{
    Verdict, ending, foreign_below, is_numbered, is_one_of, is_version, text,
};
use super::super::view::DirView;
use crate::tree::{Kind, NodeRef};

/// Directories that only Maven and its plugins make in `target`.
const MAVEN_OWN: [&str; 16] = [
    "classes",
    "test-classes",
    "generated-sources",
    "generated-test-sources",
    "generated-resources",
    "generated-test-resources",
    "maven-status",
    "maven-archiver",
    "archive-tmp",
    "m2e-wtp",
    "kotlin-ic",
    "javadoc-bundle-options",
    "dependency-maven-plugin-markers",
    "native",
    "quarkus",
    "quarkus-app",
];
/// Directories of reports and generated documentation, in which only their kinds of files belong.
const REPORTS: [&str; 9] = [
    "site",
    "reports",
    "apidocs",
    "testapidocs",
    "generated-docs",
    "surefire-reports",
    "failsafe-reports",
    "test-results",
    "jacoco",
];
/// The files that Maven and common plugins write at the top of `target` under a name of their own.
const MAVEN_FILES: [&str; 24] = [
    "checkstyle-result.xml",
    "checkstyle-checker.xml",
    "checkstyle-suppressions.xml",
    "checkstyle.xml",
    "checkstyle-cachefile",
    "pmd.xml",
    "cpd.xml",
    "spotbugs.xml",
    "spotbugsXml.xml",
    "findbugs.xml",
    "findbugsXml.xml",
    "effective-pom.xml",
    "flattened-pom.xml",
    ".flattened-pom.xml",
    "bom.xml",
    "bom.json",
    "jacoco.exec",
    "jacoco-*.exec",
    "classpath.txt",
    ".plxarc",
    ".timestamp",
    "quarkus-artifact.properties",
    "quarkus-app-dependencies.txt",
    "site.xml",
];

/// What a directory below `target` holds.
#[derive(Debug, Clone, Copy)]
enum InMaven {
    Target,
    /// Copied or unpacked dependencies.
    Dependencies,
    Reports,
    Antrun,
}

/// What does not belong into the `target` of Maven. `pom` is the manifest of the project.
pub(super) fn in_maven(target: DirView<'_>, pom: &str) -> Vec<String> {
    let artifacts = artifacts(target, pom);
    foreign_below(target, InMaven::Target, |folder, entry| {
        let name = text(entry);
        let is_directory = entry.kind() == Kind::Directory;
        // A web application or an archive, unpacked.
        let is_unpacked = is_directory
            && ["WEB-INF", "META-INF"]
                .iter()
                .any(|mark| entry.child(mark.as_ref()).is_some());
        if is_unpacked {
            return Verdict::Own;
        }
        match folder {
            InMaven::Target if is_directory => match name {
                "lib" | "libs" | "dependency" => Verdict::Look(InMaven::Dependencies),
                "antrun" => Verdict::Look(InMaven::Antrun),
                _ if REPORTS.contains(&name) => Verdict::Look(InMaven::Reports),
                _ => own(MAVEN_OWN.contains(&name)),
            },
            InMaven::Target => own(is_one_of(entry, &MAVEN_FILES) || is_artifact(name, &artifacts)),
            InMaven::Dependencies if is_directory => Verdict::Look(InMaven::Dependencies),
            InMaven::Dependencies => own(is_one_of(
                entry,
                &["*.jar", "*.war", "*.aar", "*.pom", "*.so", "*.class"],
            )),
            InMaven::Reports if is_directory => report_directory(entry, InMaven::Reports),
            InMaven::Reports => own(is_report(name)),
            InMaven::Antrun if is_directory => Verdict::Look(InMaven::Antrun),
            InMaven::Antrun => own(is_one_of(entry, &["*.xml"])),
        }
    })
}

/// The names that an archive of the project can start with: its artifact, the name that the build
/// gives it, and what Maven noted about what it packed.
fn artifacts(target: DirView<'_>, pom: &str) -> Vec<String> {
    let without_parent = match (pom.find("<parent>"), pom.find("</parent>")) {
        (Some(start), Some(end)) if start < end => [&pom[..start], &pom[end..]].concat(),
        _ => pom.to_owned(),
    };
    let tag = |text: &str, tag: &str| {
        let after = text.split_once(&format!("<{tag}>"))?.1;
        let value = after.split_once(&format!("</{tag}>"))?.0.trim();
        (!value.is_empty() && !value.contains(['$', '<'])).then(|| value.to_owned())
    };
    let packed = target
        .directory("maven-archiver")
        .and_then(|archiver| archiver.read_text("pom.properties"))
        .and_then(|properties| {
            let line = properties
                .lines()
                .find_map(|line| line.strip_prefix("artifactId="))?;
            Some(line.trim().to_owned())
        });
    [
        tag(&without_parent, "artifactId"),
        tag(pom, "finalName"),
        packed,
    ]
    .into_iter()
    .flatten()
    .filter(|name| !name.is_empty())
    .collect()
}

/// Whether a file is what Maven packs under the name of the artifact, with a version or one of the
/// usual classifiers, or a checksum of that.
fn is_artifact(name: &str, artifacts: &[String]) -> bool {
    let mut name = name;
    while let Some(of) = [".asc", ".sha1", ".sha256", ".sha512", ".md5", ".original"]
        .iter()
        .find_map(|end| name.strip_suffix(end))
    {
        name = of;
    }
    let packed = [
        ".jar", ".war", ".ear", ".rar", ".zip", ".tar.gz", ".tar.bz2", ".pom", ".so",
    ]
    .iter()
    .find_map(|end| name.strip_suffix(end));
    let stem = packed.unwrap_or(name);
    let stem = stem.strip_prefix("original-").unwrap_or(stem);
    artifacts.iter().any(|artifact| {
        stem.strip_prefix(artifact.as_str()).is_some_and(|rest| {
            let has_version = rest
                .strip_prefix('-')
                .is_some_and(|rest| rest.starts_with(|c: char| c.is_ascii_digit()));
            if packed.is_none() {
                // A program that GraalVM built has no ending. It has the name of the artifact alone,
                // or the one that Quarkus gives it. After a version, anything can be an ending.
                return rest.is_empty()
                    || rest == "-runner"
                    || has_version && rest.ends_with("-runner");
            }
            rest.is_empty()
                || has_version
                || [
                    "-sources",
                    "-javadoc",
                    "-tests",
                    "-test-sources",
                    "-jar-with-dependencies",
                    "-shaded",
                    "-runner",
                    "-bin",
                    "-src",
                ]
                .contains(&rest)
        })
    })
}

/// Whether reports and generated documentation hold such a file.
fn is_report(name: &str) -> bool {
    let ending = ending(name);
    [
        "html",
        "htm",
        "css",
        "js",
        "png",
        "gif",
        "jpg",
        "svg",
        "woff",
        "woff2",
        "ttf",
        "eot",
        "map",
        "json",
        "xml",
        "txt",
        "properties",
        "dumpstream",
        "dump",
    ]
    .contains(&ending.as_str())
        || name.starts_with("jacoco") && ending == "csv"
        || name.ends_with("-index.zip")
        || ["element-list", "package-list", "LICENSE"].contains(&name)
}

fn report_directory<C: Copy>(entry: NodeRef<'_>, reports: C) -> Verdict<C> {
    // Javadoc puts the licenses of its scripts there.
    if text(entry) == "legal" {
        Verdict::Own
    } else {
        Verdict::Look(reports)
    }
}

/// What a directory below `build` holds.
#[derive(Debug, Clone, Copy)]
enum InGradle {
    Build,
    /// `scripts`, and `bin` of an installed application.
    Scripts,
    /// Libraries and compiled programs.
    Binaries,
    /// `install`, with one directory for each application.
    Install,
    Application,
    /// What Kotlin compiles for a browser or Node.js.
    Web,
    Distributions,
    /// `outputs` of an Android build.
    Outputs,
    Docs,
    Reports,
}

/// Directories that only Gradle and its plugins make in `build`.
const GRADLE_OWN: [&str; 33] = [
    "classes",
    "compileSync",
    "distTransforms",
    "generated",
    "generated-sources",
    "intermediates",
    "kotlin",
    "kotlinSessionData",
    "konan",
    "obj",
    "native",
    "publications",
    "processedResources",
    "resources",
    "tmp",
    "ksp",
    "kspCaches",
    "pluginDescriptors",
    "pluginUnderTestMetadata",
    "extracted-protos",
    "extracted-include-protos",
    "extracted-test-protos",
    "extracted-include-test-protos",
    "jmh",
    "jmh-generated-classes",
    "jmh-generated-sources",
    "jmh-generated-resources",
    "quarkus-app",
    "quarkus-build",
    ".transforms",
    "jib-cache",
    "version-catalog",
    "classpath",
];

/// What does not belong into the `build` of Gradle. `project` are the names that an archive of the
/// project can start with.
pub(super) fn in_gradle_build(build: DirView<'_>, project: &[String]) -> Vec<String> {
    foreign_below(build, InGradle::Build, |folder, entry| {
        let name = text(entry);
        let is_directory = entry.kind() == Kind::Directory;
        match folder {
            InGradle::Build if is_directory => in_gradle_top(entry),
            InGradle::Build => own(is_one_of(
                entry,
                &[
                    "*MainClassName",
                    "jib-image.digest",
                    "jib-image.id",
                    "jib-image.json",
                ],
            )),
            InGradle::Scripts => own(!is_directory && is_start_script(entry)),
            InGradle::Binaries if is_directory => own_or_look(
                name.ends_with(".framework") || name.ends_with(".dSYM"),
                InGradle::Binaries,
            ),
            InGradle::Binaries => own(!name.contains('.')
                || [
                    "jar", "war", "aar", "ear", "klib", "kexe", "so", "dylib", "dll", "a", "lib",
                    "exe", "pdb", "o", "obj", "h", "def",
                ]
                .contains(&ending(name).as_str())),
            InGradle::Install => {
                let is_application = ["bin", "lib"]
                    .iter()
                    .any(|mark| entry.child(mark.as_ref()).is_some());
                if is_application {
                    Verdict::Look(InGradle::Application)
                } else {
                    Verdict::Foreign
                }
            }
            InGradle::Application => match name {
                "bin" if is_directory => Verdict::Look(InGradle::Scripts),
                "lib" if is_directory => Verdict::Look(InGradle::Binaries),
                _ => own(is_one_of(entry, &["LICENSE*", "NOTICE*", "README*"])),
            },
            InGradle::Web if is_directory => Verdict::Look(InGradle::Web),
            InGradle::Web => own([
                "js", "mjs", "map", "html", "css", "wasm", "png", "jpg", "svg", "gif", "ico",
                "woff", "woff2", "ttf", "ts", "klib",
            ]
            .contains(&ending(name).as_str())),
            InGradle::Distributions => own(!is_directory && is_distribution(name, project)),
            InGradle::Outputs => own(is_directory
                && [
                    "apk",
                    "aar",
                    "bundle",
                    "logs",
                    "mapping",
                    "native-debug-symbols",
                    "unit_test_code_coverage",
                    "code_coverage",
                    "androidTest-results",
                    "sdk-dependencies",
                    "connected_android_test_additional_output",
                ]
                .contains(&name)),
            InGradle::Docs => own(is_directory
                && ["javadoc", "groovydoc", "scaladoc", "kdoc", "dokka"].contains(&name)),
            InGradle::Reports if is_directory => report_directory(entry, InGradle::Reports),
            InGradle::Reports => own(is_report(name)),
        }
    })
}

fn in_gradle_top(entry: NodeRef<'_>) -> Verdict<InGradle> {
    let name = text(entry);
    match name {
        "scripts" => Verdict::Look(InGradle::Scripts),
        "libs" | "lib" | "bin" | "exe" => Verdict::Look(InGradle::Binaries),
        "install" => Verdict::Look(InGradle::Install),
        "dist" => Verdict::Look(InGradle::Web),
        "distributions" => Verdict::Look(InGradle::Distributions),
        "outputs" => Verdict::Look(InGradle::Outputs),
        "docs" => Verdict::Look(InGradle::Docs),
        "reports" | "test-results" | "jacoco" | "snapshot" => Verdict::Look(InGradle::Reports),
        // Kotlin puts the packages of npm there.
        "js" | "wasm" => own(["packages", "node_modules", "packages_imported"]
            .iter()
            .any(|mark| entry.child(mark.as_ref()).is_some())),
        _ => own(GRADLE_OWN.contains(&name)
            || is_numbered(name, &["spotless"])
            || name == "spotless"),
    }
}

fn own_or_look<C>(is_own: bool, folder: C) -> Verdict<C> {
    if is_own {
        Verdict::Own
    } else {
        Verdict::Look(folder)
    }
}

/// The application plugin writes a script for Unix and one for Windows, of the same name.
fn is_start_script(entry: NodeRef<'_>) -> bool {
    let name = text(entry);
    let other = match name.strip_suffix(".bat") {
        Some(script) => script.to_owned(),
        None => format!("{name}.bat"),
    };
    entry
        .parent()
        .is_some_and(|folder| folder.child(other.as_ref()).is_some())
}

/// An archive with the name of the project.
fn is_distribution(name: &str, project: &[String]) -> bool {
    [
        ".zip", ".tar", ".tar.gz", ".tgz", ".tar.bz2", ".deb", ".rpm",
    ]
    .iter()
    .any(|end| name.ends_with(end))
        && project.iter().any(|project| {
            name.strip_prefix(project.as_str())
                .is_some_and(|rest| rest.starts_with(['-', '.', '_']))
        })
}

fn own<C>(is_own: bool) -> Verdict<C> {
    if is_own {
        Verdict::Own
    } else {
        Verdict::Foreign
    }
}

/// What does not belong into the `.gradle` of a project.
pub(super) fn in_project_cache(cache: DirView<'_>) -> Vec<String> {
    foreign_below(cache, (), |(), entry: NodeRef<'_>| {
        let is_version_directory = entry.kind() == Kind::Directory && is_version(text(entry));
        own(is_version_directory
            || is_one_of(
                entry,
                &[
                    "buildOutputCleanup/",
                    "vcs-1/",
                    "nb-cache/",
                    "kotlin/",
                    "configuration-cache/",
                    "noVersion/",
                    "dependencies-accessors/",
                    "checksums/",
                    "expanded/",
                    "loom-cache/",
                    "config.properties",
                    "gc.properties",
                    "file-system.probe",
                    "workspace-id.txt",
                ],
            ))
    })
}

/// What does not belong into the `caches` of the home of Gradle.
pub(super) fn in_shared_cache(caches: DirView<'_>) -> Vec<String> {
    foreign_below(caches, (), |(), entry: NodeRef<'_>| {
        let is_version_directory = entry.kind() == Kind::Directory && is_version(text(entry));
        let is_numbered_directory = entry.kind() == Kind::Directory
            && is_numbered(
                text(entry),
                &[
                    "modules",
                    "jars",
                    "transforms",
                    "build-cache",
                    "journal",
                    "artifacts",
                ],
            );
        own(is_version_directory
            || is_numbered_directory
            || is_one_of(
                entry,
                &[
                    "kotlin-dsl/",
                    "groovy-dsl/",
                    "notifications/",
                    "keyrings/",
                    "workerMain/",
                    "module-metadata/",
                    "fabric-loom/",
                    "forge_gradle/",
                    "*.lock",
                    "gc.properties",
                    "user-id.txt",
                    "CACHEDIR.TAG",
                ],
            ))
    })
}

#[cfg(test)]
mod tests {
    use super::super::super::testing::Sample;
    use super::*;

    fn said(files: &[&str], look: impl Fn(DirView<'_>) -> Vec<String>) -> Vec<String> {
        let sample = Sample::new(&[]);
        for path in files {
            sample.add(&format!("a/{path}"), "x");
        }
        let scan = sample.scan();
        look(DirView::new(scan.tree.root()).directory("a").unwrap())
    }

    const POM: &str = "<project><parent><artifactId>shop</artifactId></parent>\
        <artifactId>api</artifactId><build><finalName>server</finalName></build></project>";

    #[test]
    fn what_maven_writes_passes_and_the_rest_is_named() {
        let own = [
            "classes/results.csv",
            "site/jacoco/index.html",
            "site/jacoco/jacoco.xml",
            "api-1.0.jar",
            "api-1.0.jar.original",
            "api-1.0-sources.jar",
            "original-api-1.0.jar",
            "api-1.0.zip",
            "server.war",
            "server.war.sha1",
            // Programs from GraalVM, on its own and with Quarkus.
            "api",
            "api-1.0-SNAPSHOT-runner",
            "api-1.0/WEB-INF/web.xml",
            "lib/dep-2.0.jar",
            "surefire-reports/TEST-a.xml",
            "checkstyle-result.xml",
            "antrun/build-main.xml",
        ];
        assert_eq!(said(&own, |target| in_maven(target, POM)), [""; 0]);
        let added = [
            "results.csv",
            "results.xml",
            "backup.zip",
            "api-backup.tar.gz",
            "api-2024-06-01.sql",
            "api-2024-06-01.sql.md5",
            "api-2-runner.csv",
            "shop.zip",
            "other.jar",
            "lib/backup.zip",
            "reports/run.sh",
            "docker/notes",
            "runs/1",
        ];
        let named = [
            "api-2-runner.csv",
            "api-2024-06-01.sql",
            "api-2024-06-01.sql.md5",
            "api-backup.tar.gz",
            "backup.zip",
            "docker",
            "lib/backup.zip",
            "other.jar",
            "reports/run.sh",
            "results.csv",
            "results.xml",
            "runs",
            "shop.zip",
        ];
        assert_eq!(said(&added, |target| in_maven(target, POM)), named);
    }

    #[test]
    fn what_gradle_writes_passes_and_the_rest_is_named() {
        let project = ["shop".to_owned()];
        let gradle = |build: DirView<'_>| in_gradle_build(build, &project);
        let own = [
            "libs/shop.jar",
            "lib/main/debug/libshop.so",
            "bin/linux/shop.kexe",
            "scripts/shop",
            "scripts/shop.bat",
            "install/shop/bin/shop",
            "install/shop/bin/shop.bat",
            "install/shop/lib/shop.jar",
            "dist/js/productionExecutable/shop.js",
            "distributions/shop-1.0.zip",
            "distributions/shop.tar",
            "outputs/apk/debug/app.apk",
            "docs/javadoc/index.html",
            "reports/tests/test/index.html",
            "js/packages/shop/package.json",
            "resolvedMainClassName",
        ];
        assert_eq!(said(&own, gradle), [""; 0]);
        for added in [
            "answers.txt",
            "scripts/release",
            "scripts/release.gradle",
            "libs/backup.zip",
            "bin/run.sh",
            "dist/results.csv",
            "distributions/backup.zip",
            "docs/notes.md",
            "outputs/keys.txt",
            "reports/run.py",
            "js/fit.py",
            "sources/a.py",
            "install/notes/a",
        ] {
            assert_eq!(said(&[added], gradle).len(), 1, "{added}");
        }
    }

    #[test]
    fn the_caches_of_gradle_have_a_fixed_top_level() {
        let project = [
            "9.2.0/a",
            "8.0-rc-1/a",
            "buildOutputCleanup/a",
            "init.gradle",
        ];
        assert_eq!(said(&project, in_project_cache), ["init.gradle"]);
        let shared = ["9.2.0/a", "modules-2/a", "jars-9/a", "jars-old/a"];
        assert_eq!(said(&shared, in_shared_cache), ["jars-old"]);
    }
}
