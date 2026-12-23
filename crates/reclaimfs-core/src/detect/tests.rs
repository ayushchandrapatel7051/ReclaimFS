//! The analysis as a whole, with samples that need no other detector than the one for Cargo.

use super::testing::Sample;
use super::*;

/// The present in these tests, in Unix seconds. All samples are older.
const NOW: i64 = i64::MAX;

fn options() -> AnalysisOptions {
    AnalysisOptions {
        now: NOW,
        ..AnalysisOptions::default()
    }
}

/// A Cargo project with build output.
fn cargo_project(sample: &Sample, path: &str) {
    sample.add(&format!("{path}/Cargo.toml"), "[package]\n");
    sample.add(&format!("{path}/Cargo.lock"), "version = 4\n");
    sample.add(&format!("{path}/target/.rustc_info.json"), "{}");
    sample.add(&format!("{path}/target/debug/tool"), &"x".repeat(50_000));
}

/// The findings by path in the sample.
fn findings(sample: &Sample, analysis: &Analysis) -> Vec<(String, Risk, Vec<String>)> {
    let mut found: Vec<_> = analysis
        .findings
        .iter()
        .map(|finding| {
            let path = finding.path.strip_prefix(sample.path()).unwrap();
            let path = path.to_str().unwrap().to_owned();
            (path, finding.risk, finding.reasons.clone())
        })
        .collect();
    found.sort();
    found
}

#[test]
fn every_detector_has_a_sample_in_the_test_of_all_detectors() {
    let samples = include_str!("../../tests/detectors/samples.rs");
    let without: Vec<_> = DETECTORS
        .concat()
        .iter()
        .map(|detector| detector.id())
        .filter(|id| !samples.contains(&format!("detector: \"{id}\"")))
        .collect();
    // That test makes its repositories with Git itself.
    assert_eq!(without, ["git-history"]);
}

#[test]
fn a_finding_says_what_it_uses_and_what_removing_it_frees() {
    let sample = Sample::new(&[("notes.txt", "")]);
    cargo_project(&sample, "cli-tool");
    let scan = sample.scan();
    let analysis = analyse(&scan, &options(), &CancelToken::default()).unwrap();
    let [finding] = &analysis.findings[..] else {
        panic!("{:?}", analysis.findings);
    };
    let node = scan.tree.node(finding.id);
    assert_eq!(finding.path, sample.path().join("cli-tool/target"));
    assert_eq!(finding.allocated_bytes, node.allocated_bytes());
    let all = Reclaimable::Exact(node.allocated_bytes());
    assert_eq!(finding.reclaimable, all);
    assert_eq!((analysis.low_risk, analysis.reclaimable), (all, all));
    assert_eq!(
        (finding.risk, finding.detector),
        (Risk::Low, "cargo-target")
    );
    assert!(finding.complete && finding.modified >= node.modified());
}

#[test]
fn what_the_user_keeps_is_protected_and_not_counted() {
    let sample = Sample::new(&[]);
    for project in ["api", "cli-tool", "kept/game"] {
        cargo_project(&sample, project);
    }
    let options = AnalysisOptions {
        keep: vec![
            sample.path().join("kept"),
            sample.path().join("cli-tool/target/debug"),
        ],
        ..options()
    };
    let analysis = sample.analyse(&options);
    let found = findings(&sample, &analysis);
    let risks: Vec<_> = found
        .iter()
        .map(|(path, risk, _)| (path.as_str(), *risk))
        .collect();
    assert_eq!(
        risks,
        [
            ("api/target", Risk::Low),
            ("cli-tool/target", Risk::Protected),
            ("kept/game/target", Risk::Protected),
        ]
    );
    assert_eq!(found[1].2, ["It holds a folder that you chose to keep."]);
    assert_eq!(found[2].2, ["You chose to keep what is in this folder."]);
    let api = analysis
        .findings
        .iter()
        .find(|finding| finding.risk == Risk::Low);
    assert_eq!(analysis.reclaimable, api.unwrap().reclaimable);
}

#[test]
fn what_was_not_measured_or_does_not_belong_there_needs_care() {
    let sample = Sample::new(&[]);
    for project in ["api", "cli-tool"] {
        cargo_project(&sample, project);
    }
    sample.add("api/target/debug/users.sqlite", "");
    sample.add("api/target/debug/.env", "");
    sample.add("api/target/debug/.env.example", "");
    let scan = crate::scan::scan(
        sample.path(),
        &crate::scan::ScanOptions {
            excluded: vec![sample.path().join("cli-tool/target/debug")],
            ..Default::default()
        },
        &CancelToken::default(),
        |_| {},
    )
    .unwrap();
    let analysis = analyse(&scan, &options(), &CancelToken::default()).unwrap();
    let found = findings(&sample, &analysis);
    assert_eq!(
        found[0].2,
        [
            "It holds users.sqlite, which looks like a database.",
            "It holds .env, which can hold secrets.",
            "It also holds debug/.env and 2 more, which Cargo did not put there."
        ]
    );
    assert_eq!(found[0].1, Risk::Review);
    assert_eq!(found[1].2, ["Something in it is left out of scans."]);
    assert_eq!(found[1].1, Risk::Protected);
}

#[test]
fn a_hidden_folder_counts_only_in_a_repository_and_packages_are_never_searched() {
    let sample = Sample::new(&[]);
    cargo_project(&sample, ".editor/extensions/lint");
    cargo_project(&sample, "web-app/node_modules/native");
    cargo_project(&sample, "web-app/.worktrees/fix");
    let fix = sample.path().join("web-app/.worktrees/fix");
    for arguments in [
        &["init", "-q", "--separate-git-dir", "../../../store"][..],
        &["add", "Cargo.toml", "Cargo.lock"],
        &["commit", "-q", "-m", "start"],
    ] {
        let status = std::process::Command::new("git")
            .current_dir(&fix)
            .args(["-c", "user.name=Test", "-c", "user.email=test@example.com"])
            .args(["-c", "commit.gpgsign=false"])
            .args(arguments)
            .status()
            .unwrap();
        assert!(status.success(), "{arguments:?}");
    }
    let found = findings(&sample, &sample.analyse(&options()));
    let [(path, risk, reasons)] = &found[..] else {
        panic!("{found:?}");
    };
    assert_eq!(path, "web-app/.worktrees/fix/target");
    assert_eq!(*risk, Risk::Review);
    assert_eq!(reasons.len(), 1, "{reasons:?}");
}

#[test]
fn a_change_in_the_future_says_nothing_about_the_age() {
    let sample = Sample::new(&[("cache/a", "")]);
    let scan = sample.scan();
    let root = scan.tree.root();
    assert_eq!(newest_change(root, 5), root.modified());
    assert!(newest_change(root, NOW) >= root.modified());
}

#[test]
fn a_cancelled_analysis_has_no_result() {
    let sample = Sample::new(&[]);
    cargo_project(&sample, "cli-tool");
    let cancel = CancelToken::default();
    cancel.cancel();
    assert_eq!(analyse(&sample.scan(), &options(), &cancel), Err(Cancelled));
}

// ---- Gaps that are still open. Each test says what should happen, and fails until it does. ----

/// Runs Git in a directory of the sample.
fn git(sample: &Sample, path: &str, arguments: &[&str]) {
    let status = std::process::Command::new("git")
        .current_dir(sample.path().join(path))
        .args(["-c", "user.name=Test", "-c", "user.email=test@example.com"])
        .args(["-c", "commit.gpgsign=false"])
        .args(arguments)
        .status()
        .unwrap();
    assert!(status.success(), "{arguments:?}");
}

/// Which of these files leave the only finding at `Low`, although no tool made them.
fn wrongly_low(files: &[(&str, &str)], start: impl Fn(&Sample)) -> Vec<String> {
    let risk = |more: Option<&(&str, &str)>| {
        let sample = Sample::new(&[]);
        start(&sample);
        if let Some((path, contents)) = more {
            sample.add(path, contents);
        }
        let found = findings(&sample, &sample.analyse(&options()));
        assert_eq!(found.len(), 1, "{found:?}");
        found[0].1
    };
    assert_eq!(risk(None), Risk::Low);
    files
        .iter()
        .filter(|file| risk(Some(file)) == Risk::Low)
        .map(|(path, _)| (*path).to_owned())
        .collect()
}

#[test]
fn what_a_person_put_into_build_output_rules_out_low() {
    let low = wrongly_low(
        &[
            ("cli-tool/target/results.csv", "1,2,3"),
            ("cli-tool/target/measurements/2020-01-01.json", "{}"),
            ("cli-tool/target/photos/photo.jpg", "a picture"),
        ],
        |sample| cargo_project(sample, "cli-tool"),
    );
    assert_eq!(low, [""; 0]);
}

#[test]
fn everything_on_the_protected_list_rules_out_low() {
    let low = wrongly_low(
        &[
            ("cli-tool/target/id_ed25519", "a key"),
            ("cli-tool/target/.netrc", "machine example.com"),
            ("cli-tool/target/vm/disk.qcow2", "a disk"),
            ("cli-tool/target/runs/model.safetensors", "a model"),
            ("cli-tool/target/STATE.DB", "SQLite format 3\0"),
            ("cli-tool/target/state", "SQLite format 3\0"),
        ],
        |sample| cargo_project(sample, "cli-tool"),
    );
    assert_eq!(low, [""; 0]);
}

#[test]
fn what_a_person_put_into_node_packages_rules_out_low() {
    let low = wrongly_low(
        &[
            // The mark of npm lists what it installed, and this is not in it.
            ("web-app/node_modules/my-tool/package.json", "{}"),
            ("web-app/node_modules/.env", "TOKEN=1"),
            ("web-app/node_modules/notes.txt", "mine"),
        ],
        |sample| {
            sample.add(
                "web-app/package.json",
                r#"{"name": "a", "dependencies": {"b": "1.0.0"}}"#,
            );
            let lock =
                r#"{"lockfileVersion": 3, "packages": {"node_modules/b": {"version": "1.0.0"}}}"#;
            sample.add("web-app/package-lock.json", lock);
            sample.add("web-app/node_modules/.package-lock.json", lock);
            sample.add("web-app/node_modules/b/package.json", "{}");
        },
    );
    assert_eq!(low, [""; 0]);
}

#[test]
fn what_a_person_put_into_python_packages_rules_out_low() {
    let low = wrongly_low(
        &[(
            "ml-lab/.venv/lib/python3.12/site-packages/my_code.py",
            "print(1)",
        )],
        |sample| {
            sample.add("ml-lab/pyproject.toml", "");
            sample.add("ml-lab/poetry.lock", "");
            sample.add("ml-lab/.venv/pyvenv.cfg", "home = /\nversion = 3.12.4\n");
            sample.add("ml-lab/.venv/bin/python", "a copy");
            let packages = "ml-lab/.venv/lib/python3.12/site-packages";
            sample.add(&format!("{packages}/a/__init__.py"), "");
            sample.add(
                &format!("{packages}/a-1.dist-info/RECORD"),
                "a/__init__.py,,\na-1.dist-info/RECORD,,\n",
            );
        },
    );
    assert_eq!(low, [""; 0]);
}

#[test]
fn a_bare_repository_protects_and_one_of_another_system_needs_a_look() {
    let sample = Sample::new(&[]);
    for project in ["api", "cli-tool"] {
        cargo_project(&sample, project);
    }
    sample.add("api/target/copy/.keep", "");
    git(&sample, "api/target/copy", &["init", "-q"]);
    git(&sample, "api/target/copy", &["add", "."]);
    git(&sample, "api/target/copy", &["commit", "-q", "-m", "one"]);
    git(
        &sample,
        "api/target",
        &["clone", "-q", "--bare", "copy", "backup.git"],
    );
    git(
        &sample,
        "api/target/backup.git",
        &["remote", "remove", "origin"],
    );
    sample.add("cli-tool/target/tool/.hg/requires", "");
    let found = findings(&sample, &sample.analyse(&options()));
    let [(_, api, protected), (_, cli, doubts)] = &found[..] else {
        panic!("{found:?}");
    };
    assert_eq!((*api, *cli), (Risk::Protected, Risk::Review));
    assert!(
        protected.contains(
            &"The repository in backup.git has commits that may be nowhere else.".to_owned()
        ),
        "{protected:?}"
    );
    let mercurial = "tool/.hg holds a Mercurial repository. ReclaimFS cannot tell whether its \
                     history is anywhere else.";
    assert!(doubts.iter().any(|it| it == mercurial), "{doubts:?}");
}

#[test]
fn commits_that_are_nowhere_else_rule_out_low() {
    let sample = Sample::new(&[]);
    cargo_project(&sample, "cli-tool");
    let inside = "cli-tool/target/fork";
    sample.add(&format!("{inside}/fix.rs"), "a week of work");
    // No remote, so this is the only place that has the commit.
    git(&sample, inside, &["init", "-q"]);
    git(&sample, inside, &["add", "."]);
    git(&sample, inside, &["commit", "-q", "-m", "fix"]);
    let found = findings(&sample, &sample.analyse(&options()));
    let [(_, risk, _)] = &found[..] else {
        panic!("{found:?}");
    };
    assert_ne!(*risk, Risk::Low);
}

#[test]
fn an_archive_or_xml_file_in_a_maven_target_needs_a_look() {
    let low = wrongly_low(
        &[
            ("api/target/backup.zip", "an archive"),
            ("api/target/export.tar.gz", "an archive"),
            ("api/target/results.xml", "<results/>"),
            ("api/target/api-backup.zip", "an archive"),
            ("api/target/lib/export.tar.gz", "an archive"),
            ("api/target/reports/run.sh", "a script"),
        ],
        |sample| {
            sample.add(
                "api/pom.xml",
                "<project><artifactId>api</artifactId></project>",
            );
            sample.add("api/target/classes/A.class", "code");
            sample.add("api/target/maven-status/a.lst", "");
        },
    );
    assert_eq!(low, [""; 0]);
}

#[test]
fn a_script_or_source_in_a_cmake_build_needs_a_look() {
    let low = wrongly_low(
        &[
            ("engine/build/run.sh", "./engine --seed 7"),
            ("engine/build/plot.py", "print(1)"),
            ("engine/build/experiment.cfg", "seed=7"),
            ("engine/build/try.cpp", "int main() {}"),
            ("engine/build/output.bin", "a result"),
            ("engine/build/train.log", "a result"),
            ("engine/build/results/notes.txt", "a result"),
            ("engine/build/bin/run.py", "print(1)"),
            ("engine/build/settings.in", "seed=7"),
        ],
        |sample| {
            let home = sample.path().join("engine").display().to_string();
            let cache = format!(
                "CMAKE_CACHEFILE_DIR:INTERNAL={home}/build\nCMAKE_HOME_DIRECTORY:INTERNAL={home}\n"
            );
            sample.add("engine/CMakeLists.txt", "project(engine)");
            sample.add("engine/CMakePresets.json", "{}");
            sample.add("engine/build/CMakeCache.txt", &cache);
            sample.add("engine/build/CMakeFiles/a.o", "");
        },
    );
    assert_eq!(low, [""; 0]);
}

/// A project with a build of Vite.
fn vite_project(sample: &Sample) {
    sample.add(
        "shop/package.json",
        r#"{"scripts": {"build": "vite build"}, "devDependencies": {"vite": "7.0.0"}}"#,
    );
    sample.add("shop/package-lock.json", r#"{"lockfileVersion": 3}"#);
    sample.add(
        "shop/dist/index.html",
        r#"<script type="module" src="/assets/index-Bx3k9_aQ.js"></script>"#,
    );
    sample.add("shop/dist/assets/index-Bx3k9_aQ.js", "");
}

#[test]
fn a_document_with_a_word_that_looks_like_a_hash_needs_a_look() {
    let low = wrongly_low(
        &[
            ("shop/dist/thesis-Chapter1.pdf", "a week of work"),
            ("shop/dist/notes-Version2.docx", "a week of work"),
            ("shop/dist/results-4f9a1c2b.csv", "1,2,3"),
            ("shop/dist/assets/report-Qx7mK2pd.pdf", "a week of work"),
            ("shop/dist/assets/thesis-Chapter1.png", "a picture"),
            ("shop/dist/assets/backup.zip", "an archive"),
        ],
        vite_project,
    );
    assert_eq!(low, [""; 0]);
}

#[test]
fn a_source_in_a_web_build_needs_a_look() {
    let low = wrongly_low(
        &[
            ("shop/dist/tool.ts", "const a = 1"),
            ("shop/dist/Page.tsx", "<p/>"),
            ("shop/dist/Page.vue", "<p/>"),
            ("shop/dist/assets/tool.mts", "const a = 1"),
            ("shop/dist/assets/Page.svelte", "<p/>"),
        ],
        vite_project,
    );
    assert_eq!(low, [""; 0]);
}

/// Dates everything in the sample to an hour ago, as if it was installed then.
#[expect(clippy::disallowed_methods, reason = "dates files that this test made")]
fn an_hour_passes(sample: &Sample, paths: &[&str]) {
    let hour_ago = std::time::SystemTime::now() - std::time::Duration::from_secs(3600);
    for path in paths {
        let file = std::fs::File::open(sample.path().join(path)).unwrap();
        file.set_modified(hour_ago).unwrap();
    }
}

#[test]
fn a_package_that_was_changed_before_the_last_install_needs_a_look() {
    let list =
        r#"{"lockfileVersion": 3, "packages": {"node_modules/b": {}, "node_modules/c": {}}}"#;
    let modules = "web-app/node_modules";
    let sample = Sample::new(&[]);
    sample.add(
        "web-app/package.json",
        r#"{"name": "a", "dependencies": {"b": "1.0.0", "c": "1.0.0"}}"#,
    );
    sample.add("web-app/package-lock.json", list);
    for file in ["b/package.json", "b/other.js", "b/index.js"] {
        sample.add(&format!("{modules}/{file}"), "{}");
    }
    // Installed two hours ago, and patched by hand after that.
    let installed = ["package.json", "other.js"].map(|file| format!("{modules}/b/{file}"));
    an_hour_passes(&sample, &installed.each_ref().map(String::as_str));
    // `npm install c` writes the list again, and leaves b alone.
    sample.add(&format!("{modules}/c/package.json"), "{}");
    sample.add(&format!("{modules}/.package-lock.json"), list);
    let found = findings(&sample, &sample.analyse(&options()));
    let [(_, risk, _)] = &found[..] else {
        panic!("{found:?}");
    };
    assert_ne!(*risk, Risk::Low);
}

#[test]
fn a_file_named_like_the_artifact_and_a_date_needs_a_look() {
    let low = wrongly_low(
        &[
            ("api/target/api-2024-06-01.sql", "a dump"),
            ("api/target/api-2024-06-notes.txt", "a week of work"),
            ("api/target/api-2-results.json", "{}"),
        ],
        |sample| {
            sample.add(
                "api/pom.xml",
                "<project><artifactId>api</artifactId></project>",
            );
            sample.add("api/target/classes/A.class", "code");
            sample.add("api/target/maven-status/a.lst", "");
        },
    );
    assert_eq!(low, [""; 0]);
}

#[test]
fn data_with_a_usual_name_in_a_web_build_needs_a_look() {
    let low = wrongly_low(
        &[
            ("shop/dist/scrape/index.json", "[1, 2, 3]"),
            ("shop/dist/scrape/project.json", "[1, 2, 3]"),
            ("shop/dist/cargo-manifest.json", "[1, 2, 3]"),
        ],
        vite_project,
    );
    assert_eq!(low, [""; 0]);
}

#[test]
fn raw_data_next_to_a_folder_in_a_cmake_build_needs_a_look() {
    let low = wrongly_low(
        &[
            ("engine/build/results.bin", "a result"),
            ("engine/build/notes.so.txt", "a week of work"),
        ],
        |sample| {
            let home = sample.path().join("engine").display().to_string();
            let cache = format!(
                "CMAKE_CACHEFILE_DIR:INTERNAL={home}/build\nCMAKE_HOME_DIRECTORY:INTERNAL={home}\n"
            );
            sample.add("engine/CMakeLists.txt", "project(engine)");
            sample.add("engine/CMakePresets.json", "{}");
            sample.add("engine/build/CMakeCache.txt", &cache);
            sample.add("engine/build/CMakeFiles/a.o", "");
            sample.add("engine/build/results/a.o", "");
        },
    );
    assert_eq!(low, [""; 0]);
}
