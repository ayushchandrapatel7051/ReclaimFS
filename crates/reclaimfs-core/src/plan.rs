//! What the user wants to remove, as data.
//!
//! A plan is made from a finished scan and what was found in it. Making one changes nothing. The crate
//! `reclaimfs-cleanup` carries plans out: it repeats every check, and it can refuse an item but never
//! add one.

mod copies;
mod protected;
mod recheck;

use std::collections::HashSet;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::detect::{Analysis, AnalysisOptions, Finding, Reclaimable, Restoration, Risk};
use crate::duplicates::Duplicates;
use crate::scan::Scan;
use crate::tree::{Kind, NodeId, NodeRef};

pub use protected::protection_of_place;
pub use recheck::{Recheck, RecheckError};

/// Something that the user picked in a result.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[serde(tag = "type", content = "id", rename_all = "camelCase")]
pub enum Choice {
    /// Something that a detector recognised, by its directory.
    Finding(NodeId),
    /// One of several files with the same content. The others of its group stay, unless they are picked
    /// too.
    Copy(NodeId),
}

impl Choice {
    fn id(self) -> NodeId {
        match self {
            Self::Finding(id) | Self::Copy(id) => id,
        }
    }
}

/// What would be removed, and what would not. Only [`propose`] makes one, so nothing that is protected
/// can get into it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    root: PathBuf,
    items: Vec<PlanItem>,
    left_out: Vec<LeftOut>,
    reclaimable: Reclaimable,
}

/// One thing that would be removed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub struct PlanItem {
    /// The whole path. Text made from it is for display only.
    #[serde(serialize_with = "crate::lossy::serialize")]
    #[cfg_attr(feature = "typescript", ts(type = "string"))]
    pub path: PathBuf,
    /// What it is.
    pub subject: Subject,
    /// Disk space in use.
    pub allocated_bytes: u64,
    /// What the filesystem gets back if only this is removed for good.
    pub reclaimable: Reclaimable,
    /// What removing it could cost. Never [`Risk::Protected`].
    pub risk: Risk,
    /// Why the risk is not low, as sentences.
    pub reasons: Vec<String>,
    /// How it is known what it is, as sentences.
    pub evidence: Vec<String>,
    /// What brings it back once it is gone for good.
    pub restoration: Restoration,
    /// What the scan saw in it. If something else is there now, all of the above may be wrong. `None` if
    /// it could not read everything.
    #[serde(skip)]
    #[cfg_attr(feature = "typescript", ts(skip))]
    pub contents: Option<Contents>,
}

/// How much is in an item, to notice that it has changed since the scan. Neither number depends on when
/// the filesystem writes something out, as the disk space does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Contents {
    /// Files, folders and everything else, the item included.
    pub entries: u64,
    /// The lengths of all files. One with several names counts once.
    pub length_bytes: u64,
}

impl Contents {
    fn of(node: NodeRef<'_>) -> Self {
        let mut contents = Self::default();
        let mut seen = HashSet::new();
        for node in std::iter::once(node).chain(node.descendants()) {
            contents.entries += 1;
            if node.kind() != Kind::File {
                continue;
            }
            let length_bytes = match node.linked_file() {
                Some(file) if !seen.insert(file.number) => 0,
                Some(file) => file.length_bytes,
                None => node.apparent_bytes(),
            };
            contents.length_bytes = contents.length_bytes.saturating_add(length_bytes);
        }
        contents
    }
}

/// What an item of a plan is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Subject {
    /// Something that a detector recognised.
    Finding {
        /// The detector, for example `node-modules`.
        detector: String,
        /// For people, for example `npm packages`.
        title: String,
    },
    /// A file whose content another file has too.
    Copy {
        /// A file with the same content that stays. The two are compared once more before the removal.
        #[serde(serialize_with = "crate::lossy::serialize")]
        #[cfg_attr(feature = "typescript", ts(type = "string"))]
        stays: PathBuf,
    },
}

impl Subject {
    /// What it is in a few words, for lists.
    #[must_use]
    pub fn title(&self) -> &str {
        match self {
            Self::Finding { title, .. } => title,
            Self::Copy { .. } => "Duplicate file",
        }
    }
}

/// Something that was picked but stays, and why.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct LeftOut {
    /// The whole path, for display only.
    #[serde(serialize_with = "crate::lossy::serialize")]
    #[cfg_attr(feature = "typescript", ts(type = "string"))]
    pub path: PathBuf,
    /// Disk space in use.
    pub allocated_bytes: u64,
    /// Why it stays, as sentences. There is at least one.
    pub reasons: Vec<String>,
}

impl Plan {
    /// The directory that was scanned.
    #[must_use]
    pub fn root(&self) -> &std::path::Path {
        &self.root
    }

    /// What would be removed. No item lies in another one.
    #[must_use]
    pub fn items(&self) -> &[PlanItem] {
        &self.items
    }

    /// What was picked but stays.
    #[must_use]
    pub fn left_out(&self) -> &[LeftOut] {
        &self.left_out
    }

    /// What the filesystem gets back once all items are removed for good.
    #[must_use]
    pub fn reclaimable(&self) -> Reclaimable {
        self.reclaimable
    }
}

/// Everything of low risk, to pick it as a group.
#[must_use]
pub fn low_risk(analysis: &Analysis) -> Vec<Choice> {
    let low = analysis.findings.iter();
    low.filter(|finding| finding.risk == Risk::Low)
        .map(|finding| Choice::Finding(finding.id))
        .collect()
}

/// Makes a plan of what the user picked. What is protected, unknown or no longer there gets into
/// [`Plan::left_out`] with the reason.
///
/// `analysis` and `duplicates` have to be of this `scan`. This may ask Git about the repositories around
/// the copies, so it can take a moment.
#[must_use]
pub fn propose(
    scan: &Scan,
    analysis: &Analysis,
    duplicates: Option<&Duplicates>,
    choices: &[Choice],
    options: &AnalysisOptions,
) -> Plan {
    let mut plan = Plan {
        root: scan.tree.root().path(),
        items: Vec::new(),
        left_out: Vec::new(),
        reclaimable: Reclaimable::Exact(0),
    };
    let mut seen = HashSet::new();
    let mut findings = Vec::new();
    let mut picked_copies = Vec::new();
    for &choice in choices {
        let Some(node) = scan.tree.get(choice.id()).filter(|_| seen.insert(choice)) else {
            continue;
        };
        let answer = match choice {
            Choice::Finding(id) => analysis
                .findings
                .iter()
                .find(|finding| finding.id == id)
                .ok_or_else(|| {
                    vec!["It was not recognised as something that can be removed.".into()]
                })
                .and_then(|finding| of_finding(finding, node, options)),
            Choice::Copy(id) => {
                picked_copies.push(id);
                continue;
            }
        };
        match answer {
            Ok(item) => findings.push((node.id(), item)),
            Err(reasons) => plan.left_out.push(LeftOut {
                path: node.path(),
                allocated_bytes: node.allocated_bytes(),
                reasons,
            }),
        }
    }
    let chosen = keep_outermost(&mut plan, findings);

    let context = copies::Context {
        scan,
        analysis,
        options,
        going: &plan.items,
    };
    let copies = copies::propose(&context, duplicates, &picked_copies);
    plan.reclaimable = reclaimable_of(scan, chosen, &copies);
    plan.items.extend(copies.items);
    plan.left_out.extend(copies.left_out);
    plan
}

/// Puts the findings into the plan that lie in no other one of them, and returns their ids.
fn keep_outermost(plan: &mut Plan, findings: Vec<(NodeId, PlanItem)>) -> Vec<NodeId> {
    let all: Vec<_> = findings
        .iter()
        .map(|(_, item)| (item.path.clone(), item.subject.title().to_owned()))
        .collect();
    let mut chosen = Vec::new();
    for (id, item) in findings {
        let outer = all
            .iter()
            .find(|(path, _)| *path != item.path && item.path.starts_with(path));
        if let Some((_, title)) = outer {
            let reason = format!("It lies in {title}, which you picked as well, and goes with it.");
            plan.left_out.push(LeftOut {
                path: item.path,
                allocated_bytes: item.allocated_bytes,
                reasons: vec![reason],
            });
        } else {
            chosen.push(id);
            plan.items.push(item);
        }
    }
    chosen
}

/// What comes back for the findings and the copies together.
fn reclaimable_of(scan: &Scan, findings: Vec<NodeId>, copies: &copies::Copies) -> Reclaimable {
    let of_copies = Reclaimable::total(copies.reclaimable.iter().copied());
    if findings.is_empty() {
        return of_copies;
    }
    let of_findings = crate::detect::reclaimable(scan, findings);
    let of_copies = if scan.can_share_blocks() {
        // Next to an upper limit, what is certain about copies says nothing about the sum. Their size does.
        let sizes = copies.items.iter().map(|item| item.allocated_bytes);
        Reclaimable::Exact(sizes.fold(0, u64::saturating_add)).at_most()
    } else {
        of_copies
    };
    Reclaimable::total([of_findings, of_copies])
}

/// The item for a finding, or why it stays.
fn of_finding(
    finding: &Finding,
    node: NodeRef<'_>,
    options: &AnalysisOptions,
) -> Result<PlanItem, Vec<String>> {
    if finding.risk == Risk::Protected {
        return Err(finding.reasons.clone());
    }
    if let Some(reason) = protection_of_place(&finding.path, &options.places) {
        return Err(vec![reason]);
    }
    Ok(PlanItem {
        path: finding.path.clone(),
        subject: Subject::Finding {
            detector: finding.detector.to_owned(),
            title: finding.title.to_owned(),
        },
        allocated_bytes: finding.allocated_bytes,
        reclaimable: finding.reclaimable,
        risk: finding.risk,
        reasons: finding.reasons.clone(),
        evidence: finding.evidence.clone(),
        restoration: finding.restoration.clone(),
        contents: finding.complete.then(|| Contents::of(node)),
    })
}

#[cfg(test)]
mod tests;
