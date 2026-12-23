//! Asks everything that speaks against removing something again, immediately before that happens.
//!
//! The preview may be minutes old. Whether the item itself is still the same is for the crate that removes
//! it to say. This is about what is around it: what the scan and the detectors say now, Git, the settings
//! of the user and running programs.

use std::collections::{HashMap, HashSet};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use thiserror::Error;

use super::copies::{against_contents, against_name};
use super::{Plan, PlanItem, Subject, protection_of_place};
use crate::detect::{
    self, Analysis, AnalysisOptions, Confidence, Places, RepositoryNow, Risk, programs_using,
    repository_of,
};
use crate::scan::{self, CancelToken, Scan, ScanError, ScanOptions};
use crate::tree::{Kind, NodeId, NodeRef};

/// How long an answer of Git is good for. Many items can lie in one repository.
const FRESH: Duration = Duration::from_secs(3);

/// What a new scan and analysis say about the items of a plan.
#[derive(Debug)]
pub struct Recheck {
    /// What is known about each item, by its path.
    items: HashMap<PathBuf, Known>,
    places: Places,
    keep: Vec<PathBuf>,
    git: GitNow,
}

/// What the new scan says about one item.
#[derive(Debug, Default)]
struct Known {
    /// What speaks against it. Empty if nothing does.
    objections: Vec<String>,
    /// The working trees in it.
    repositories: Vec<PathBuf>,
}

/// Why the checks could not be repeated. Then nothing may be removed.
#[derive(Debug, Error)]
#[non_exhaustive]
pub enum RecheckError {
    /// The folder could not be scanned again.
    #[error(transparent)]
    Scan(#[from] ScanError),
    /// It was cancelled.
    #[error("the check was cancelled")]
    Cancelled,
}

impl Recheck {
    /// Scans the folder of the plan again and looks for the items in it.
    ///
    /// # Errors
    ///
    /// Returns an error if the folder cannot be scanned, or if it was cancelled.
    pub fn new(
        plan: &Plan,
        scan: &ScanOptions,
        options: &AnalysisOptions,
        cancel: &CancelToken,
    ) -> Result<Self, RecheckError> {
        let scan = scan::scan(plan.root(), scan, cancel, |_| {})?;
        let analysis =
            detect::analyse(&scan, options, cancel).map_err(|_| RecheckError::Cancelled)?;
        let managed: HashSet<NodeId> = analysis.managed.iter().copied().collect();
        let items = plan.items().iter().map(|item| {
            let known = match &item.subject {
                Subject::Finding { detector, .. } => finding(&scan, &analysis, item, detector),
                Subject::Copy { .. } => copy(&scan, &managed, item),
            };
            (item.path.clone(), known)
        });
        Ok(Self {
            items: items.collect(),
            places: options.places.clone(),
            keep: options.keep.clone(),
            git: GitNow::new(&analysis, &options.places),
        })
    }

    /// Why this item may not be removed now, as sentences. Empty if nothing speaks against it.
    ///
    /// Git and the running programs are asked at this moment.
    #[must_use]
    pub fn objections(&self, item: &PlanItem) -> Vec<String> {
        let Some(known) = self.items.get(&item.path) else {
            return vec!["It is not part of the plan.".to_owned()];
        };
        let mut reasons = known.objections.clone();
        reasons.extend(protection_of_place(&item.path, &self.places));
        if self.keep.iter().any(|keep| item.path.starts_with(keep)) {
            reasons.push("You chose to keep what is in this folder.".to_owned());
        }
        match programs_using(&item.path) {
            None => reasons.push("It cannot be checked whether a program uses it.".to_owned()),
            Some(programs) => reasons.extend(
                programs
                    .iter()
                    .map(|program| format!("A running program uses it: {program}.")),
            ),
        }
        let is_file = matches!(item.subject, Subject::Copy { .. });
        reasons.extend(
            self.git
                .objections(&item.path, is_file, &known.repositories),
        );
        let mut told = HashSet::new();
        reasons.retain(|reason| told.insert(reason.clone()));
        reasons
    }
}

/// A finding has to be recognised as the same thing, with nothing new against it.
fn finding(scan: &Scan, analysis: &Analysis, item: &PlanItem, detector: &str) -> Known {
    let found = analysis
        .findings
        .iter()
        .find(|finding| finding.path == item.path && finding.detector == detector);
    let objections = match found {
        None => vec!["It is no longer what it was.".to_owned()],
        Some(finding) if finding.risk == Risk::Protected => finding.reasons.clone(),
        // What was not there in the preview, nobody has agreed to.
        Some(finding) => {
            let new: Vec<_> = finding
                .reasons
                .iter()
                .filter(|reason| !item.reasons.contains(reason))
                .cloned()
                .collect();
            if new.is_empty() && finding.risk > item.risk {
                finding.reasons.clone()
            } else {
                new
            }
        }
    };
    let repositories = scan
        .tree
        .find(&item.path)
        .into_iter()
        .flat_map(NodeRef::descendants)
        .filter_map(repository_of)
        .map(NodeRef::path)
        .collect();
    Known {
        objections,
        repositories,
    }
}

/// A copy has to be a file that could still be picked. Whether it has the content of the one that
/// stays is for the caller to compare.
fn copy(scan: &Scan, managed: &HashSet<NodeId>, item: &PlanItem) -> Known {
    let Some(node) = scan
        .tree
        .find(&item.path)
        .filter(|node| node.kind() == Kind::File)
    else {
        return Known {
            objections: vec!["It is no longer there.".to_owned()],
            ..Known::default()
        };
    };
    let mut objections = against_name(node, managed);
    objections.extend(against_contents(node));
    if let Some(file) = node.linked_file() {
        let found = scan
            .tree
            .nodes()
            .filter_map(NodeRef::linked_file)
            .filter(|other| other.number == file.number)
            .count();
        if file.names > found as u64 {
            objections.push("It has a name outside of the scanned folder now.".to_owned());
        }
    }
    Known {
        objections,
        ..Known::default()
    }
}

/// Asks Git about the repositories around and in an item, and remembers the answers for a moment.
#[derive(Debug)]
pub(super) struct GitNow {
    places: Places,
    /// What tools made. It is no change of the user.
    made_by_tools: HashSet<PathBuf>,
    answers: Mutex<HashMap<PathBuf, (Instant, Arc<RepositoryNow>)>>,
}

impl GitNow {
    pub(super) fn new(analysis: &Analysis, places: &Places) -> Self {
        let made = analysis
            .findings
            .iter()
            .filter(|finding| finding.confidence == Confidence::Confirmed);
        Self {
            places: places.clone(),
            made_by_tools: made.map(|finding| finding.path.clone()).collect(),
            answers: Mutex::default(),
        }
    }

    /// What Git has against removing `path`, which holds the working trees in `inside`.
    pub(super) fn objections(&self, path: &Path, is_file: bool, inside: &[PathBuf]) -> Vec<String> {
        // What cannot be looked at may be a repository, and Git then says that it cannot tell.
        let around = path.ancestors().skip(1).find(|folder| {
            let dot_git = folder.join(".git").symlink_metadata();
            !matches!(dot_git, Err(error) if error.kind() == io::ErrorKind::NotFound)
        });
        let around = around.and_then(|root| self.ask(root).objection_around(path, is_file));
        let inside = inside
            .iter()
            .filter_map(|root| self.ask(root).objection_inside());
        around.into_iter().chain(inside).collect()
    }

    fn ask(&self, root: &Path) -> Arc<RepositoryNow> {
        let mut answers = self.answers.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((asked, answer)) = answers.get(root)
            && asked.elapsed() < FRESH
        {
            return Arc::clone(answer);
        }
        // Its age counts from the question, not from the answer.
        let asked = Instant::now();
        let answer = Arc::new(RepositoryNow::ask(root, &self.places, &self.made_by_tools));
        answers.insert(root.to_path_buf(), (asked, Arc::clone(&answer)));
        answer
    }
}
