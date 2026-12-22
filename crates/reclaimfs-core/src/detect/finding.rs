//! What is known about something that a developer tool has put on the disk.

use std::path::PathBuf;

use serde::Serialize;

use super::measure::Reclaimable;
use crate::tree::NodeId;

/// A directory that a developer tool created and that can probably be removed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Finding {
    /// Identifies the directory in its scan.
    pub id: NodeId,
    /// The whole path, for display only.
    #[serde(serialize_with = "crate::lossy::serialize")]
    #[cfg_attr(feature = "typescript", ts(type = "string"))]
    pub path: PathBuf,
    /// The detector that recognised it, for example `node-modules`. Stays the same between versions.
    pub detector: &'static str,
    /// What it is, for example `npm packages`.
    pub title: &'static str,
    /// What it is for.
    pub group: Group,
    /// The language or tool that it belongs to.
    pub ecosystem: Ecosystem,
    /// The project that holds it. `None` for what all projects share, such as a package cache.
    pub project: Option<NodeId>,
    /// Disk space that this directory uses by itself. A file with several names counts once.
    pub allocated_bytes: u64,
    /// Whether everything in it could be read. If not, the size is a lower limit.
    pub complete: bool,
    /// When something in it last changed, in Unix seconds. This never makes it safe to remove.
    pub modified: i64,
    /// What the filesystem gets back if only this is removed.
    pub reclaimable: Reclaimable,
    /// How sure it is that the directory is what the title says.
    pub confidence: Confidence,
    /// What removing it could cost.
    pub risk: Risk,
    /// Why the risk is not low, as sentences. Empty if it is low.
    pub reasons: Vec<String>,
    /// The facts that it was recognised by, as sentences.
    pub evidence: Vec<String>,
    /// What does not look right.
    pub issues: Vec<Issue>,
    /// What brings it back.
    pub restoration: Restoration,
    /// The command with which its own tool removes it, if there is one. `ReclaimFS` only shows it.
    pub cleanup: Option<String>,
}

/// What a finding is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum Group {
    /// Packages that one project uses, such as `node_modules` or a virtual environment.
    Dependencies,
    /// What building one project left behind, such as `target` or `.next`.
    BuildOutput,
    /// Downloads and results that a tool keeps, so that it is faster the next time.
    Cache,
    /// An installed compiler, language or SDK.
    Toolchain,
    /// The data of a virtual device, such as an Android emulator.
    DeviceData,
    /// The history of a Git repository. It is listed, but never suggested for removal.
    History,
}

/// The language or tool that something belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum Ecosystem {
    /// JavaScript and TypeScript with Node.js, Bun or Deno.
    Node,
    /// Python, with pip, uv, Poetry or Conda.
    Python,
    /// Rust with Cargo.
    Rust,
    /// Java and Kotlin with Maven or Gradle.
    Java,
    /// Go.
    Go,
    /// C and C++ with `CMake`.
    Cpp,
    /// Dart and Flutter.
    Flutter,
    /// The Android SDK.
    Android,
    /// Git.
    Git,
    /// Another tool.
    Other,
}

/// How sure it is that a directory is what it looks like.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum Confidence {
    /// Files inside it that only its tool writes say so.
    Confirmed,
    /// Its name and what is around it say so.
    Inferred,
}

/// What removing something could cost.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum Risk {
    /// Time or bandwidth, nothing else.
    Low,
    /// Perhaps more. A person has to look at it first.
    Review,
    /// It is never suggested for removal.
    Protected,
}

/// Something about a finding or a project that does not look right.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Issue {
    /// What kind of problem it is.
    pub kind: IssueKind,
    /// What exactly was found, as a sentence.
    pub detail: String,
}

impl Issue {
    pub(super) fn new(kind: IssueKind, detail: impl Into<String>) -> Self {
        Self {
            kind,
            detail: detail.into(),
        }
    }
}

/// The kinds of problems that are looked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum IssueKind {
    /// It cannot work any more, for example because its Python interpreter is gone.
    Broken,
    /// Something that belongs in it is missing, as after an install that was stopped.
    Incomplete,
    /// Nothing says which packages belong in it.
    NoManifest,
    /// Nothing says which versions belong in it, so a new install can bring others.
    NoLockfile,
    /// Some of it came from this computer and cannot be downloaded again.
    LocalPackages,
    /// Nobody seems to have worked on the project for a long time.
    Abandoned,
}

impl IssueKind {
    /// Whether it can keep the same thing from being installed or built again.
    pub(super) fn prevents_restoring(self) -> bool {
        match self {
            Self::NoManifest | Self::NoLockfile | Self::LocalPackages => true,
            Self::Broken | Self::Incomplete | Self::Abandoned => false,
        }
    }
}

/// What brings a removed directory back.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Restoration {
    /// The command to run in the project, for example `npm ci`. `None` if its tool fills it again by
    /// itself, or if nothing brings it back.
    pub command: Option<String>,
    /// Whether that downloads something.
    pub downloads: bool,
}

/// What a detector says about a directory. What needs more than the directory itself, such as Git or
/// other names of the same files, is added to it later.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Recognised {
    /// See [`Finding::title`].
    pub(super) title: &'static str,
    pub(super) group: Group,
    pub(super) ecosystem: Ecosystem,
    pub(super) confidence: Confidence,
    pub(super) evidence: Vec<String>,
    pub(super) issues: Vec<Issue>,
    /// Further reasons to look at it before it is removed, as sentences. Any of them rules out a low
    /// risk. The issues that prevent restoring do so by themselves.
    pub(super) review: Vec<String>,
    pub(super) restoration: Restoration,
    pub(super) cleanup: Option<String>,
    /// Whether everything in it was put there by its tool, whatever it is called. True for package
    /// folders and caches, where a database or a key can be part of a package. If not, such files make
    /// it worth a look.
    pub(super) owns_contents: bool,
    /// Whether its tool copies files by sharing their blocks where the filesystem can do that. Then
    /// nobody can tell from the sizes what removing it frees.
    pub(super) shares_blocks: bool,
    /// Tools and frameworks in it whose version is known.
    pub(super) installed: Vec<Installed>,
}

/// A tool or framework in one version.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Installed {
    /// For example `Node.js` or `PyTorch`.
    pub(super) name: &'static str,
    pub(super) version: String,
}

impl Recognised {
    /// Something confirmed with nothing special about it.
    pub(super) fn new(title: &'static str, group: Group, ecosystem: Ecosystem) -> Self {
        Self {
            title,
            group,
            ecosystem,
            confidence: Confidence::Confirmed,
            evidence: Vec::new(),
            issues: Vec::new(),
            review: Vec::new(),
            restoration: Restoration::default(),
            cleanup: None,
            owns_contents: matches!(group, Group::Dependencies | Group::Cache | Group::Toolchain),
            shares_blocks: false,
            installed: Vec::new(),
        }
    }
}

/// Whether a name can be put into a command as it is, without quotes.
pub(super) fn is_plain_word(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('-')
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "._-+".contains(c))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_names_that_need_no_quotes_go_into_a_command() {
        for name in ["stable-x86_64", "1.90.0", "17.0.2+8", ".venv"] {
            assert!(is_plain_word(name), "{name}");
        }
        for name in ["", "-rf", "my env", "a;b", "$(a)", "a/b", "caf\u{e9}"] {
            assert!(!is_plain_word(name), "{name}");
        }
    }
}
