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
            "It holds .env, which can hold secrets."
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
