//! Recognises what developer tools have put on a disk: packages, build output, caches and tools.
//!
//! Everything here works on a finished [`Scan`]. A detector looks at names first, and opens a file only
//! when the names match. It says what a directory is. What removing the directory would free, and what
//! speaks against that, is worked out here for all of them in the same way.

mod android;
mod cache_tag;
mod categories;
mod cmake;
mod conda;
mod finding;
mod flutter;
mod git;
mod git_history;
mod go;
mod in_use;
mod java;
mod known_folders;
mod links;
mod managed;
mod measure;
mod node;
mod places;
mod projects;
mod python;
mod repositories;
mod risk;
mod rust;
mod sensitive;
mod strangers;
mod survey;
#[cfg(test)]
pub(crate) mod testing;
#[cfg(test)]
mod tests;
mod versions;
mod view;
mod web;

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use serde::Serialize;
use thiserror::Error;

pub use categories::{Category, CategoryTotal};
pub use finding::{Confidence, Ecosystem, Finding, Group, Issue, IssueKind, Restoration, Risk};
pub use in_use::programs_using;
pub use measure::{Reclaimable, reclaimable};
pub use places::Places;
pub use projects::{GitState, Project};
pub(crate) use repositories::RepositoryNow;
pub(crate) use sensitive::found_by_path;
pub(crate) use survey::repository_of;
pub use versions::{InstalledVersion, ToolVersions};

use crate::scan::{CancelToken, Scan};
use crate::tree::{Boundary, NodeId, NodeRef, ScanTree};

use finding::{Installed, Recognised};
use measure::Tally;
use repositories::Repositories;
use risk::Surroundings;
use survey::Survey;
use view::DirView;

/// Recognises one kind of directory that a developer tool creates.
trait Detector: Sync {
    /// Names the detector in the output for scripts, for example `node-modules`. It never changes.
    fn id(&self) -> &'static str;

    /// The names that make a directory worth a look. Only such directories get to [`Self::inspect`].
    fn clues(&self) -> &'static [Clue];

    /// Says what the directory is, or `None` if it is not what this detector looks for.
    ///
    /// A name is never enough: it takes a file that the tool writes, or a manifest next to it. A
    /// directory in which Git tracks something, and one inside an installed package, never gets here.
    fn inspect(&self, directory: DirView<'_>) -> Option<Recognised>;

    /// Whether it goes by a mark that anyone can put into a directory, and people do. Then the directory
    /// does not count if something in it is known better, or if it is where the user keeps things.
    fn is_weak(&self) -> bool {
        false
    }
}

/// A name that makes a directory worth a look.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Clue {
    /// The directory itself has this name.
    Named(&'static str),
    /// An entry directly in the directory has this name.
    Holds(&'static str),
    /// The directory around it has this name.
    Within(&'static str),
}

/// All detectors. If two recognise the same directory, the first one wins.
const DETECTORS: [&[&dyn Detector]; 12] = [
    node::DETECTORS,
    web::DETECTORS,
    python::DETECTORS,
    conda::DETECTORS,
    rust::DETECTORS,
    java::DETECTORS,
    go::DETECTORS,
    cmake::DETECTORS,
    flutter::DETECTORS,
    android::DETECTORS,
    git_history::DETECTORS,
    // Looks for a mark that many tools use, so it comes after those that know the tool.
    cache_tag::DETECTORS,
];

/// What the analysis has to know besides the scan.
#[derive(Debug, Clone, Default)]
pub struct AnalysisOptions {
    /// Where the user keeps things.
    pub places: Places,
    /// Directories in which nothing may be suggested for removal, because the user said so.
    pub keep: Vec<PathBuf>,
    /// The present, in Unix seconds, for everything that depends on an age.
    pub now: i64,
}

/// What developer tools have put into the scanned directory, and what all of it is for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Analysis {
    /// The projects, those that free the most first.
    pub projects: Vec<Project>,
    /// Everything that was recognised, in projects and outside of them. What frees the most comes
    /// first.
    pub findings: Vec<Finding>,
    /// The scanned directory by what it is used for. Every byte is in one category, so together they
    /// have the size of the scanned directory. The largest comes first, and what is left comes last.
    pub categories: Vec<CategoryTotal>,
    /// Tools and frameworks that are installed in more than one version.
    pub versions: Vec<ToolVersions>,
    /// What the filesystem gets back if all findings of low risk are removed together.
    pub low_risk: Reclaimable,
    /// What it gets back if those that need a look first are removed as well.
    pub reclaimable: Reclaimable,
    /// The outermost folders whose files belong to a program, which relies on every one of them. A
    /// search for duplicates leaves them out.
    #[serde(skip)]
    pub managed: Vec<NodeId>,
}

/// The analysis was stopped through its [`CancelToken`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
#[error("the analysis was cancelled")]
pub struct Cancelled;

/// A directory that was recognised, before anything is known about what is around it.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Draft {
    id: NodeId,
    detector: &'static str,
    recognised: Recognised,
}

/// Looks for projects, their dependencies and build output, for caches and for installed tools, and
/// sorts the space of the scanned directory by what it is used for.
///
/// It reads small files that describe projects, and asks the installed Git about repositories. It
/// changes nothing.
///
/// # Errors
///
/// Returns an error if it was cancelled.
pub fn analyse(
    scan: &Scan,
    options: &AnalysisOptions,
    cancel: &CancelToken,
) -> Result<Analysis, Cancelled> {
    let detectors = DETECTORS.concat();
    let survey = Survey::new(scan, &detectors);
    let places = &options.places;
    let mut repositories = Repositories::inspect(scan, &survey, places, cancel);
    let drafts = recognise(scan, &survey, &detectors, &repositories, places, cancel)?;
    repositories.settle(scan, &drafts);

    let mut around = surroundings(scan, &survey, &repositories, &drafts, options);
    let linked = links::into_drafts(scan, &drafts, places, cancel);
    for (around, linked) in around.iter_mut().zip(linked) {
        around.review.extend(linked);
    }
    let installed: Vec<(NodeId, Vec<Installed>)> = drafts
        .iter()
        .map(|draft| (draft.id, draft.recognised.installed.clone()))
        .collect();
    let mut findings: Vec<_> = drafts
        .into_iter()
        .zip(around)
        .map(|(draft, around)| describe(scan, draft, around, options.now))
        .collect();
    if cancel.is_cancelled() {
        return Err(Cancelled);
    }

    let mut projects = projects::find(scan, &survey, &repositories, &mut findings, options);
    let categories = categories::totals(scan, &survey, places, &projects, &findings);
    let versions = versions::compare(&installed);
    let managed = managed::folders(scan, &survey, places, &findings);
    if cancel.is_cancelled() {
        return Err(Cancelled);
    }

    let total = |highest: Risk| {
        let wanted = findings.iter().filter(|finding| finding.risk <= highest);
        total_of(&scan.tree, wanted)
    };
    let (low_risk, reclaimable) = (total(Risk::Low), total(Risk::Review));
    let certain = |amount: Reclaimable| std::cmp::Reverse(amount.bytes().unwrap_or(0));
    findings
        .sort_by(|a, b| (certain(a.reclaimable), &a.path).cmp(&(certain(b.reclaimable), &b.path)));
    projects
        .sort_by(|a, b| (certain(a.reclaimable), &a.path).cmp(&(certain(b.reclaimable), &b.path)));
    Ok(Analysis {
        projects,
        findings,
        categories,
        versions,
        low_risk,
        reclaimable,
        managed,
    })
}

/// Lets the detectors look at the candidates. What lies in something that was recognised belongs to
/// it, and what Git tracks was not made by a tool.
///
/// Packages and build output in a hidden directory usually belong to an installed program, such as the
/// extension of an editor. They count only in a repository, for example a second working tree, and
/// are never of low risk.
fn recognise(
    scan: &Scan,
    survey: &Survey,
    detectors: &[&dyn Detector],
    repositories: &Repositories,
    places: &Places,
    cancel: &CancelToken,
) -> Result<Vec<Draft>, Cancelled> {
    let mut drafts = Vec::new();
    let mut recognised_ids = HashSet::new();
    let mut around_recognised = HashSet::new();
    // Directories come before what is in them, so the outermost one is recognised first. The weak
    // detectors have to know what the others found.
    let is_weak = |&&(_, detector): &&(NodeId, usize)| detectors[detector].is_weak();
    let (weak, others): (Vec<_>, Vec<_>) = survey.candidates.iter().partition(is_weak);
    for (id, detector) in others.into_iter().chain(weak) {
        if cancel.is_cancelled() {
            return Err(Cancelled);
        }
        let node = scan.tree.node(id);
        let directory = DirView::new(node);
        let is_part = std::iter::once(node)
            .chain(node.ancestors())
            .any(|around| recognised_ids.contains(&around.id()));
        if is_part
            || node.boundary().is_some()
            || directory.is_in_package()
            || repositories.tracks(node)
        {
            continue;
        }
        let detector = detectors[detector];
        if detector.is_weak() && (around_recognised.contains(&id) || places.are_in(&node.path())) {
            continue;
        }
        let Some(mut recognised) = detector.inspect(directory) else {
            continue;
        };
        let is_of_project = matches!(recognised.group, Group::Dependencies | Group::BuildOutput);
        if is_of_project && directory.is_in_hidden() {
            if !repositories.is_around(node) {
                continue;
            }
            let reason = "It lies in a hidden folder, so a program may depend on it.";
            recognised.review.push(reason.into());
        }
        recognised_ids.insert(id);
        around_recognised.extend(node.ancestors().map(NodeRef::id));
        drafts.push(Draft {
            id,
            detector: detector.id(),
            recognised,
        });
    }
    Ok(drafts)
}

/// Finds out for every draft what speaks against removing it, apart from what the detector said.
fn surroundings(
    scan: &Scan,
    survey: &Survey,
    repositories: &Repositories,
    drafts: &[Draft],
    options: &AnalysisOptions,
) -> Vec<Surroundings> {
    let mut all: Vec<_> = drafts.iter().map(|_| Surroundings::default()).collect();
    let positions: HashMap<NodeId, usize> = (0..)
        .zip(drafts)
        .map(|(position, draft)| (draft.id, position))
        .collect();
    let paths: HashMap<PathBuf, usize> = (0..)
        .zip(drafts)
        .map(|(position, draft)| (scan.tree.node(draft.id).path(), position))
        .collect();
    // The draft that is this entry or holds it. Drafts never lie in each other.
    let holding = |node: NodeRef<'_>| {
        std::iter::once(node)
            .chain(node.ancestors())
            .find_map(|around| positions.get(&around.id()).copied())
    };
    let holding_path = |path: &std::path::Path| {
        path.ancestors()
            .find_map(|around| paths.get(around).copied())
    };

    for (draft, around) in drafts.iter().zip(&mut all) {
        let node = scan.tree.node(draft.id);
        if !node.is_owned() {
            let reason = "Some of it belongs to another user.";
            around.protected.push(reason.into());
        }
        if let Some(reason) = repositories.objection_around(node) {
            around.protected.push(reason);
        }
        if !node.is_complete() {
            around.review.push("Some of it could not be read.".into());
        }
        if !draft.recognised.owns_contents {
            around.review.extend(sensitive::look_for(node));
        }
        let path = node.path();
        if options.keep.iter().any(|keep| path.starts_with(keep)) {
            around
                .protected
                .push("You chose to keep what is in this folder.".into());
        }
    }
    for (root, reason) in repositories.objections_inside() {
        if let Some(position) = holding(scan.tree.node(root)) {
            all[position].protected.push(reason);
        }
    }
    for (item, doubt) in repositories.doubts_inside() {
        if let Some(position) = holding(scan.tree.node(*item)) {
            all[position].review.push(doubt.clone());
        }
    }
    for &id in &survey.boundaries {
        let node = scan.tree.node(id);
        if let Some(position) = holding(node) {
            let reason = match node.boundary() {
                Some(Boundary::Excluded) => "Something in it is left out of scans.",
                _ => "Another volume is mounted in it.",
            };
            all[position].protected.push(reason.into());
        }
    }
    for keep in &options.keep {
        // What is in a kept directory was found above.
        if let Some(position) = keep.parent().and_then(&holding_path) {
            all[position]
                .protected
                .push("It holds a folder that you chose to keep.".into());
        }
    }
    let mut told = HashSet::new();
    for in_use::InUse { path, program } in in_use::by_running_programs() {
        if let Some(position) = holding_path(&path)
            && told.insert((position, program.clone()))
        {
            all[position]
                .review
                .push(format!("A running program uses it: {program}."));
        }
    }
    all
}

fn describe(scan: &Scan, draft: Draft, around: Surroundings, now: i64) -> Finding {
    let node = scan.tree.node(draft.id);
    let mut tally = Tally::default();
    let allocated_bytes = tally.add(node);
    let (risk, reasons) = risk::assess(&draft.recognised, around);
    let recognised = draft.recognised;
    Finding {
        id: draft.id,
        path: node.path(),
        detector: draft.detector,
        title: recognised.title,
        group: recognised.group,
        ecosystem: recognised.ecosystem,
        project: None,
        allocated_bytes,
        complete: node.is_complete(),
        modified: newest_change(node, now),
        reclaimable: if recognised.shares_blocks && scan.can_share_blocks() {
            Reclaimable::Unknown
        } else {
            tally.freed(scan)
        },
        confidence: recognised.confidence,
        risk,
        reasons,
        evidence: recognised.evidence,
        issues: recognised.issues,
        restoration: recognised.restoration,
        cleanup: recognised.cleanup,
    }
}

/// When something in this directory last changed. A time in the future says nothing.
fn newest_change(directory: NodeRef<'_>, now: i64) -> i64 {
    std::iter::once(directory)
        .chain(directory.descendants())
        .map(NodeRef::modified)
        .filter(|&modified| modified <= now)
        .max()
        .unwrap_or_else(|| directory.modified())
}

/// What the filesystem gets back if all of these are removed together. Findings never lie in each
/// other.
fn total_of<'a>(tree: &ScanTree, findings: impl IntoIterator<Item = &'a Finding>) -> Reclaimable {
    let mut tally = Tally::default();
    let mut can_be_less = false;
    for finding in findings {
        tally.add(tree.node(finding.id));
        // Both are only said where the sizes are the most that can come back.
        can_be_less |= matches!(
            finding.reclaimable,
            Reclaimable::AtMost(_) | Reclaimable::Unknown
        );
    }
    let listed = tally.listed();
    if can_be_less {
        listed.at_most()
    } else {
        listed
    }
}
