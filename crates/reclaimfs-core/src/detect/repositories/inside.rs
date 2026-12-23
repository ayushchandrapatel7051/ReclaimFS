//! The repositories inside what was recognised. Removing it takes their history with it.

use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;

use super::super::git::{self, OnlyHere};
use crate::scan::CancelToken;
use crate::tree::{Kind, NodeId, NodeRef};

/// How many repositories are asked at once.
const AT_ONCE: usize = 8;

/// A repository in an item, or the item itself.
#[derive(Debug)]
pub(super) struct Held {
    pub(super) item: NodeId,
    pub(super) item_path: PathBuf,
    pub(super) root: PathBuf,
}

/// What a walk through an item finds, apart from working trees of Git.
#[derive(Debug, Default)]
pub(super) struct Walked {
    /// Bare repositories of Git.
    pub(super) bare: Vec<PathBuf>,
    /// Sentences about repositories that nobody here can ask.
    pub(super) doubts: Vec<String>,
}

/// Looks through an item for bare repositories and for those of other systems. Names are enough.
pub(super) fn walk(item: NodeRef<'_>) -> Walked {
    let mut walked = Walked::default();
    let item_path = item.path();
    for node in std::iter::once(item).chain(item.descendants()) {
        if let Some(system) = other_system(node) {
            let at = node.path();
            walked.doubts.push(format!(
                "{} holds a {system} repository. ReclaimFS cannot tell whether its history is anywhere else.",
                place(&at, &item_path)
            ));
        } else if is_bare(node) {
            walked.bare.push(node.path());
        }
    }
    walked.doubts.sort();
    walked.doubts.dedup();
    walked
}

/// A directory with `HEAD`, `objects` and `refs`, that is not the `.git` of a working tree.
fn is_bare(node: NodeRef<'_>) -> bool {
    let has = |name: &str, kind: Kind| {
        node.child(OsStr::new(name))
            .is_some_and(|child| child.kind() == kind)
    };
    node.kind() == Kind::Directory
        && has("HEAD", Kind::File)
        && has("objects", Kind::Directory)
        && has("refs", Kind::Directory)
        // What is in a `.git` belongs to a working tree, which is asked.
        && !std::iter::once(node)
            .chain(node.ancestors())
            .any(|around| around.name() == ".git")
}

/// The version control system that this entry belongs to, if it is not Git.
fn other_system(node: NodeRef<'_>) -> Option<&'static str> {
    let name = node.name().as_bytes();
    let holds = |names: &[&str]| {
        names
            .iter()
            .any(|name| node.child(OsStr::new(name)).is_some())
    };
    match node.kind() {
        Kind::Directory => match name {
            b".hg" if holds(&["requires", "store"]) => Some("Mercurial"),
            b".svn" if holds(&["wc.db", "entries"]) => Some("Subversion"),
            b".jj" if holds(&["repo"]) => Some("Jujutsu"),
            b"_darcs" => Some("Darcs"),
            _ => None,
        },
        Kind::File => {
            let is_fossil =
                matches!(name, b".fslckout" | b"_FOSSIL_") || name.ends_with(b".fossil");
            is_fossil.then_some("Fossil")
        }
        _ => None,
    }
}

/// Names a repository or what holds one, for a sentence about an item.
fn place(path: &Path, item: &Path) -> String {
    match path.strip_prefix(item) {
        Ok(inside) if !inside.as_os_str().is_empty() => inside.display().to_string(),
        _ => "It".to_owned(),
    }
}

/// Asks all of them, and returns what speaks against removing their items.
pub(super) fn objections(held: &[Held], cancel: &CancelToken) -> Vec<(NodeId, String)> {
    let next = AtomicUsize::new(0);
    let work = || {
        let mut done = Vec::new();
        while let Some(it) = held.get(next.fetch_add(1, Ordering::Relaxed)) {
            let answer = git::only_here(&it.root, &it.item_path, cancel);
            let which = match place(&it.root, &it.item_path) {
                which if which == "It" => which,
                inside => format!("The repository in {inside}"),
            };
            match answer {
                Ok(found) => done.extend(
                    found
                        .iter()
                        .map(|&only| (it.item, it.root.clone(), sentence(&which, only))),
                ),
                Err(reason) => done.push((
                    it.item,
                    it.root.clone(),
                    format!("{which} may hold the only copy of commits, because Git could not be asked: {reason}."),
                )),
            }
        }
        done
    };
    let mut all: Vec<_> = thread::scope(|scope| {
        let workers: Vec<_> = (0..AT_ONCE.min(held.len()))
            .map(|_| scope.spawn(work))
            .collect();
        workers
            .into_iter()
            .flat_map(|worker| {
                worker.join().unwrap_or_else(|_| {
                    let reason = "A repository in it could not be checked.";
                    held.iter()
                        .map(|it| (it.item, it.root.clone(), reason.to_owned()))
                        .collect()
                })
            })
            .collect()
    });
    // The order must not depend on which thread was quicker.
    all.sort_by(|a, b| (&a.1, &a.2).cmp(&(&b.1, &b.2)));
    all.into_iter()
        .map(|(item, _, reason)| (item, reason))
        .collect()
}

fn sentence(which: &str, only: OnlyHere) -> String {
    match only {
        OnlyHere::Commits => format!("{which} has commits that may be nowhere else."),
        OnlyHere::Stashes => format!("{which} has stashed changes."),
        OnlyHere::WorkingTrees => {
            format!("{which} has other working trees outside of it, which need its history.")
        }
    }
}

#[cfg(test)]
mod tests {
    use std::process::Command;

    use super::super::super::testing::Sample;
    use super::*;

    #[test]
    fn repositories_that_nobody_can_ask_and_bare_ones_are_found_by_their_names() {
        let sample = Sample::new(&[
            ("target/backup.git/HEAD", ""),
            ("target/backup.git/objects/", ""),
            ("target/backup.git/refs/", ""),
            ("target/web-app/.git/HEAD", ""),
            ("target/web-app/.git/objects/", ""),
            ("target/web-app/.git/refs/", ""),
            ("target/web-app/.git/modules/engine/HEAD", ""),
            ("target/web-app/.git/modules/engine/objects/", ""),
            ("target/web-app/.git/modules/engine/refs/", ""),
            ("target/tool/.hg/store/", ""),
            ("target/old/.svn/wc.db", ""),
            ("target/new/.jj/repo/", ""),
            ("target/notes.fossil", ""),
            ("target/docs/.hg", "not a repository"),
            ("target/not-a-repository/HEAD", ""),
            ("target/not-a-repository/refs/", ""),
        ]);
        let scan = sample.scan();
        let item = scan.tree.find(&sample.path().join("target")).unwrap();
        let walked = walk(item);
        assert_eq!(walked.bare, [sample.path().join("target/backup.git")]);
        let said = |folder: &str, system: &str| {
            format!(
                "{folder} holds a {system} repository. ReclaimFS cannot tell whether its history is anywhere else."
            )
        };
        assert_eq!(
            walked.doubts,
            [
                said("new/.jj", "Jujutsu"),
                said("notes.fossil", "Fossil"),
                said("old/.svn", "Subversion"),
                said("tool/.hg", "Mercurial"),
            ]
        );
    }

    #[test]
    fn what_is_in_a_repository_inside_an_item_is_said() {
        let sample = Sample::new(&[("target/", "")]);
        let item = sample.path().join("target");
        let status = Command::new("git")
            .current_dir(&item)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .args(["init", "-q", "--bare", "backup.git"])
            .status()
            .unwrap();
        assert!(status.success());
        let scan = sample.scan();
        let id = scan.tree.find(&item).unwrap().id();
        let held = |root: &str| Held {
            item: id,
            item_path: item.clone(),
            root: item.join(root),
        };
        let cancel = CancelToken::default();
        assert_eq!(objections(&[held("backup.git")], &cancel), []);
        // What cannot be asked counts as holding something.
        let found = objections(&[held("gone")], &cancel);
        let [(_, reason)] = &found[..] else {
            panic!("{found:?}");
        };
        assert!(
            reason.starts_with("The repository in gone may hold the only copy of commits"),
            "{reason}"
        );
        assert_eq!(sentence("It", OnlyHere::Stashes), "It has stashed changes.");
    }
}
