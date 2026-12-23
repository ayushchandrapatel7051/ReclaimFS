//! The analysis of a result: computed once, and cut to a size that can be sent to the UI.

use std::panic::{self, AssertUnwindSafe};
use std::path::PathBuf;
use std::sync::OnceLock;

use reclaimfs_core::detect::{Analysis, Cancelled};
use reclaimfs_core::scan::CancelToken;
use serde::Serialize;

use crate::error::{CommandError, ErrorCode};
use crate::scans::results::unknown_scan;

/// The most projects and findings in one answer.
const MAX_PROJECTS: usize = 1000;
const MAX_FINDINGS: usize = 2000;

/// What was recognised in a scan.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub(crate) struct AnalysisReport {
    /// Its lists have at most 1,000 projects and 2,000 findings, those that free the most.
    pub(crate) analysis: Analysis,
    /// How many projects there are.
    pub(crate) project_count: usize,
    /// How many findings there are.
    pub(crate) finding_count: usize,
}

impl AnalysisReport {
    /// The lists of an analysis start with what frees the most, so their ends are cut off.
    fn new(mut analysis: Analysis) -> Self {
        let (project_count, finding_count) = (analysis.projects.len(), analysis.findings.len());
        analysis.projects.truncate(MAX_PROJECTS);
        analysis.findings.truncate(MAX_FINDINGS);
        Self {
            analysis,
            project_count,
            finding_count,
        }
    }
}

/// One analysis of a result, which all who ask for it share.
#[derive(Debug)]
pub(super) struct Computation {
    /// The folders to keep that it is made with.
    keep: Vec<PathBuf>,
    cancel: CancelToken,
    outcome: OnceLock<Result<AnalysisReport, CommandError>>,
}

impl Computation {
    pub(super) fn new(keep: Vec<PathBuf>, cancel: CancelToken) -> Self {
        Self {
            keep,
            cancel,
            outcome: OnceLock::new(),
        }
    }

    pub(super) fn was_made_with(&self, keep: &[PathBuf]) -> bool {
        self.keep == keep
    }

    pub(super) fn is_cancelled(&self) -> bool {
        self.cancel.is_cancelled()
    }

    /// The first caller runs `compute`. The others wait for it and get the same.
    pub(super) fn answer(
        &self,
        compute: impl FnOnce(&[PathBuf], &CancelToken) -> Result<Analysis, Cancelled>,
    ) -> Result<AnalysisReport, CommandError> {
        let outcome = self.outcome.get_or_init(|| {
            // A panic leaves nothing behind that is used again: the outcome is only this error.
            let computed =
                panic::catch_unwind(AssertUnwindSafe(|| compute(&self.keep, &self.cancel)));
            match computed {
                Ok(Ok(analysis)) => Ok(AnalysisReport::new(analysis)),
                Ok(Err(Cancelled)) => Err(unknown_scan()),
                Err(_) => Err(CommandError::new(
                    ErrorCode::ScanFailed,
                    "the analysis stopped unexpectedly",
                )),
            }
        });
        outcome.clone()
    }
}

#[cfg(test)]
mod tests {
    use std::fs::{self, File};
    use std::io::Write;
    use std::sync::Arc;
    use std::sync::mpsc::{self, Receiver, Sender};
    use std::thread::{self, JoinHandle};

    use reclaimfs_core::detect::{
        Confidence, Ecosystem, Finding, Group, Project, Reclaimable, Restoration, Risk,
    };
    use reclaimfs_core::explore::{Sort, SortKey};
    use reclaimfs_core::tree::NodeId;
    use serde_json::json;

    use super::super::tests::{Fixture, TIMEOUT, scan_all, with_settings};
    use super::super::{ScanEvent, Scans};
    use super::*;

    fn empty() -> Analysis {
        Analysis {
            projects: Vec::new(),
            findings: Vec::new(),
            categories: Vec::new(),
            versions: Vec::new(),
            low_risk: Reclaimable::Exact(0),
            reclaimable: Reclaimable::Unknown,
            managed: Vec::new(),
        }
    }

    fn finding(allocated_bytes: u64) -> Finding {
        Finding {
            id: NodeId::ROOT,
            path: "/data/web-app/target".into(),
            detector: "cargo-target",
            title: "Rust build output",
            group: Group::BuildOutput,
            ecosystem: Ecosystem::Rust,
            project: None,
            allocated_bytes,
            complete: true,
            modified: 0,
            reclaimable: Reclaimable::Exact(allocated_bytes),
            confidence: Confidence::Confirmed,
            risk: Risk::Low,
            reasons: Vec::new(),
            evidence: Vec::new(),
            issues: Vec::new(),
            restoration: Restoration::default(),
            cleanup: None,
        }
    }

    fn project(allocated_bytes: u64) -> Project {
        Project {
            id: NodeId::ROOT,
            name: "web-app".into(),
            path: "/data/web-app".into(),
            ecosystems: Vec::new(),
            git: None,
            allocated_bytes,
            source_bytes: allocated_bytes,
            history_bytes: 0,
            dependency_bytes: 0,
            build_bytes: 0,
            complete: true,
            reclaimable: Reclaimable::Exact(0),
            last_change: None,
            last_commit: None,
            issues: Vec::new(),
            kept_by: None,
        }
    }

    /// Scans the folder and returns the root id and the scan id.
    fn scanned(scans: &Scans, fixture: &Fixture) -> (usize, u64) {
        let root = scans.add_root(fixture.0.clone()).id;
        (root, scan_again(scans, root))
    }

    fn scan_again(scans: &Scans, root: usize) -> u64 {
        match scan_all(scans, root).last() {
            Some(ScanEvent::Finished { scan_id, .. }) => *scan_id,
            other => panic!("expected a report, got {other:?}"),
        }
    }

    /// A Cargo project with build output.
    fn project_fixture(name: &str) -> Fixture {
        let fixture = Fixture::new(name);
        let project = fixture.0.join("web-app");
        fs::create_dir(project.join("target")).unwrap();
        for (file, contents) in [
            ("Cargo.toml", "[package]\nname = \"web-app\"\n"),
            ("Cargo.lock", "version = 4\n"),
            ("target/.rustc_info.json", "{}"),
        ] {
            File::create_new(project.join(file))
                .unwrap()
                .write_all(contents.as_bytes())
                .unwrap();
        }
        fixture
    }

    /// An analysis on another thread that does not finish before it is released.
    struct Running {
        release: Sender<Analysis>,
        /// Whether it was cancelled, as it saw when it was released.
        cancelled: Receiver<bool>,
        answer: JoinHandle<Result<AnalysisReport, CommandError>>,
    }

    impl Running {
        fn start(scans: &Scans, scan_id: u64) -> Self {
            let (entered, inside) = mpsc::channel();
            let (release, released) = mpsc::channel();
            let (saw, cancelled) = mpsc::channel();
            let scans = scans.clone();
            let answer = thread::spawn(move || {
                scans
                    .results()
                    .analysis(scan_id, Vec::new(), |_, _, cancel| {
                        entered.send(()).unwrap();
                        let analysis = released.recv_timeout(TIMEOUT).unwrap();
                        saw.send(cancel.is_cancelled()).unwrap();
                        Ok(analysis)
                    })
            });
            inside.recv_timeout(TIMEOUT).unwrap();
            Self {
                release,
                cancelled,
                answer,
            }
        }

        fn finish(self) -> (bool, Result<AnalysisReport, CommandError>) {
            self.release.send(empty()).unwrap();
            let cancelled = self.cancelled.recv_timeout(TIMEOUT).unwrap();
            (cancelled, self.answer.join().unwrap())
        }
    }

    #[test]
    fn all_who_ask_share_one_computation() {
        let fixture = Fixture::new("shared");
        let scans = Scans::default();
        let (_, id) = scanned(&scans, &fixture);
        let results = scans.results();
        let running = Running::start(&scans, id);
        let (_, computation) = results.computation(id, Vec::new()).unwrap();
        // The running call, the store and this test hold it.
        assert_eq!(Arc::strong_count(&computation), 3);
        let second = thread::spawn({
            let scans = scans.clone();
            move || {
                scans
                    .results()
                    .analysis(id, Vec::new(), |_, _, _| panic!("computed twice"))
            }
        });

        let (_, first) = running.finish();
        let second = second.join().unwrap();

        assert_eq!(first, Ok(AnalysisReport::new(empty())));
        assert_eq!(second, first);
    }

    #[test]
    fn a_change_of_the_kept_folders_does_not_wait_for_the_running_analysis() {
        let fixture = Fixture::new("outdated");
        let scans = Scans::default();
        let (_, id) = scanned(&scans, &fixture);
        let results = scans.results();
        let running = Running::start(&scans, id);
        let keep = vec![fixture.0.join("web-app")];
        let newer = Analysis {
            findings: vec![finding(1)],
            ..empty()
        };

        let second = results.analysis(id, keep.clone(), |_, _, _| Ok(newer.clone()));
        assert_eq!(second.unwrap().finding_count, 1);
        let (cancelled, first) = running.finish();
        assert!(!cancelled);
        assert_eq!(first.unwrap().finding_count, 0);

        // The newer one stays stored, although the older one finished later.
        let third = results.analysis(id, keep, |_, _, _| panic!("computed twice"));
        assert_eq!(third.unwrap().finding_count, 1);
    }

    #[test]
    fn a_new_scan_cancels_the_analysis_of_the_old_one() {
        let fixture = Fixture::new("superseded");
        let scans = Scans::default();
        let (root, first) = scanned(&scans, &fixture);
        let running = Running::start(&scans, first);

        let second = scan_again(&scans, root);
        let (cancelled, answer) = running.finish();

        assert!(cancelled);
        assert_eq!(answer.unwrap_err().code, ErrorCode::UnknownScan);
        assert_eq!(
            scans.analysis(first).unwrap_err().code,
            ErrorCode::UnknownScan
        );
        assert!(scans.analysis(second).is_ok());
    }

    #[test]
    fn a_panic_is_a_failure_and_the_next_call_computes_anew() {
        let fixture = Fixture::new("analysis-panic");
        let scans = Scans::default();
        let (_, id) = scanned(&scans, &fixture);
        let results = scans.results();

        let failed = results.analysis(id, Vec::new(), |_, _, _| {
            panic!("the analysis panics on purpose")
        });
        assert_eq!(failed.unwrap_err().code, ErrorCode::ScanFailed);

        let next = results.analysis(id, Vec::new(), |_, _, _| Ok(empty()));
        assert_eq!(next, Ok(AnalysisReport::new(empty())));
    }

    #[test]
    fn keeping_a_folder_changes_the_next_answer_and_stopping_changes_it_back() {
        let fixture = project_fixture("keep");
        let (scans, _settings) = with_settings("keep-settings");
        let (_, id) = scanned(&scans, &fixture);
        let risk = || scans.analysis(id).unwrap().analysis.findings[0].risk;
        let by_name = Sort {
            key: SortKey::Name,
            descending: false,
        };
        let page = scans
            .results()
            .children(id, NodeId::ROOT, by_name, None, 1, 1)
            .unwrap();
        assert_eq!(risk(), Risk::Low);

        let report = scans.keep_folder(id, page.items[0].id).unwrap();
        assert_eq!(report.keep, [fixture.0.join("web-app").to_str().unwrap()]);
        assert_eq!(risk(), Risk::Protected);

        scans
            .settings()
            .change(|file| file.stop_keeping(&report.keep[0]))
            .unwrap();
        assert_eq!(risk(), Risk::Low);
    }

    #[test]
    fn settings_that_are_not_valid_fail_the_analysis() {
        let fixture = Fixture::new("analysis-broken");
        let (scans, settings) = with_settings("analysis-broken-settings");
        let (_, id) = scanned(&scans, &fixture);
        fs::create_dir(settings.0.join("reclaimfs")).unwrap();
        let path = settings.0.join("reclaimfs/config.toml");
        File::create_new(&path)
            .unwrap()
            .write_all(b"keep = [\"web-app\"]\n")
            .unwrap();

        let error = scans.analysis(id).unwrap_err();

        assert_eq!(error.code, ErrorCode::SettingsUnreadable);
        let kept = scans.keep_folder(id, NodeId::ROOT).unwrap_err();
        assert_eq!(kept.code, ErrorCode::SettingsUnreadable);
        assert_eq!(fs::read_to_string(&path).unwrap(), "keep = [\"web-app\"]\n");
    }

    #[test]
    fn a_report_lists_at_most_1000_projects_and_2000_findings_and_counts_all() {
        let report = AnalysisReport::new(Analysis {
            projects: (0..1001).rev().map(project).collect(),
            findings: (0..2001).rev().map(finding).collect(),
            ..empty()
        });

        assert_eq!((report.project_count, report.finding_count), (1001, 2001));
        let analysis = report.analysis;
        assert_eq!(analysis.projects.len(), 1000);
        assert_eq!(analysis.findings.len(), 2000);
        // The smallest are the ones that are left out.
        assert_eq!(analysis.projects[999].allocated_bytes, 1);
        assert_eq!(analysis.findings[1999].allocated_bytes, 1);
    }

    #[test]
    fn an_analysis_serializes_to_the_documented_json() {
        assert_eq!(
            serde_json::to_value(AnalysisReport::new(empty())).unwrap(),
            json!({
                "analysis": {
                    "projects": [],
                    "findings": [],
                    "categories": [],
                    "versions": [],
                    "lowRisk": { "type": "exact", "bytes": 0 },
                    "reclaimable": { "type": "unknown" },
                },
                "projectCount": 0,
                "findingCount": 0,
            }),
        );
    }
}
