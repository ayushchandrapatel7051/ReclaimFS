//! Symlinks that lead into a finding from outside of it. Removing it would break what holds them.
//!
//! uv with `link-mode = "symlink"` links environments into its cache, Conda with `always_softlink` into
//! its packages, pnpm links `node_modules` into its store, and `npm link`, GNU Stow and version managers
//! link into projects and tools. The scan knows which entries are symlinks, so this reads where they
//! lead. Links from outside of the scanned directory cannot be seen, only that a tool makes some.

mod settings;

use std::collections::HashMap;
use std::ffi::OsString;
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::thread;

use super::Draft;
use super::finding::Group;
use super::places::Places;
use crate::scan::{CancelToken, Scan, threads_for};
use crate::tree::{Kind, NodeRef};
use crate::volumes;

/// How many links one path may lead through. The kernel gives up after as many.
const MOST_HOPS: u32 = 40;

/// Filesystems on which even looking at a name can hang, or mount something.
const REMOTE: [&str; 8] = [
    "9p",
    "autofs",
    "ceph",
    "cifs",
    "fuse.sshfs",
    "nfs",
    "nfs4",
    "smb3",
];

/// For every draft, a sentence if links elsewhere lead into it.
pub(super) fn into_drafts(
    scan: &Scan,
    drafts: &[Draft],
    places: &Places,
    cancel: &CancelToken,
) -> Vec<Option<String>> {
    let mut found: Vec<Option<(u64, PathBuf)>> = drafts.iter().map(|_| None).collect();
    if drafts.is_empty() {
        return Vec::new();
    }
    let positions: HashMap<PathBuf, usize> = (0..)
        .zip(drafts)
        .map(|(position, draft)| (scan.tree.node(draft.id).path(), position))
        .collect();
    let links: Vec<_> = scan
        .tree
        .nodes()
        .filter(|node| node.kind() == Kind::Symlink && node.boundary().is_none())
        .map(NodeRef::id)
        .collect();
    let threads = threads_for(&scan.tree.first_directory().path());
    let root = if scan.tree.is_disk() {
        PathBuf::from("/")
    } else {
        scan.tree.root().path()
    };
    // A link that cannot be read is left out. It may have gone since the scan.
    let targets: HashMap<PathBuf, PathBuf> = in_parallel(&links, threads, |&id| {
        if cancel.is_cancelled() {
            return None;
        }
        let path = scan.tree.node(id).path();
        let target = fs::read_link(&path).ok()?;
        Some((path, target))
    })
    .into_iter()
    .collect();

    let mut remote: Vec<_> = volumes::mount_points().unwrap_or_default();
    remote.retain(|mount| REMOTE.contains(&mount.file_system.as_str()));
    let tree = Tree {
        root,
        links: targets,
        drafts: positions,
        remote: remote.into_iter().map(|mount| mount.target).collect(),
    };
    let links: Vec<_> = tree.links.iter().collect();
    let reached = in_parallel(&links, threads, |&(link, target)| {
        if cancel.is_cancelled() {
            return None;
        }
        let mut into = tree.drafts_on_the_way(link, target);
        let from = link.ancestors().find_map(|around| tree.drafts.get(around));
        into.retain(|&to| {
            from.is_none_or(|&from| {
                from != to && !is_restored_together(scan, drafts, places, from, to)
            })
        });
        (!into.is_empty()).then(|| (link.clone(), into))
    });
    for (link, into) in reached {
        for to in into {
            let (count, example) = found[to].get_or_insert_with(|| (0, link.clone()));
            *count += 1;
            // The order of the links depends on chance. The first by name does not.
            if link < *example {
                example.clone_from(&link);
            }
        }
    }
    found
        .into_iter()
        .zip(drafts)
        .map(|(found, draft)| {
            let Some((count, example)) = found else {
                return settings::say_that_links_are_made(draft.detector, places)
                    .map(str::to_owned);
            };
            let example = example.display();
            Some(if count == 1 {
                format!("A link elsewhere leads into it and would stop working: {example}.")
            } else {
                format!(
                    "{count} links elsewhere lead into it and would stop working, for example \
                     {example}."
                )
            })
        })
        .collect()
}

/// Whether a link from one finding into another is nothing to worry about.
///
/// A link breaks for good if what it leads to does not come back under the same name. Packages and
/// build output of one project do: a command puts them where they were, as `npm install` does for the
/// links of a workspace into `node_modules` and back. So both have to be such a thing, the one that is
/// linked to needs that command, and the folder around one of them has to hold the other. That folder
/// must not be the home directory or one around it, which says nothing about a project. Caches and
/// tools fill up under other names, or for other projects only, so links into them always count.
fn is_restored_together(
    scan: &Scan,
    drafts: &[Draft],
    places: &Places,
    from: usize,
    to: usize,
) -> bool {
    let is_of_project = |draft: &Draft| {
        matches!(
            draft.recognised.group,
            Group::Dependencies | Group::BuildOutput
        )
    };
    let (from, to) = (&drafts[from], &drafts[to]);
    if !is_of_project(from) || !is_of_project(to) || to.recognised.restoration.command.is_none() {
        return false;
    }
    let around = |draft: &Draft| {
        let path = scan.tree.node(draft.id).path();
        path.parent().map(Path::to_path_buf).unwrap_or(path)
    };
    let (from, to) = (around(from), around(to));
    let holds = |outer: &Path, inner: &Path| inner.starts_with(outer) && !places.is_too_wide(outer);
    holds(&from, &to) || holds(&to, &from)
}

/// What is needed to follow a link without asking the disk about anything inside the scan.
struct Tree {
    /// The scanned directory.
    root: PathBuf,
    /// Every symlink of the scan with its target.
    links: HashMap<PathBuf, PathBuf>,
    /// The directory of every draft, and its position.
    drafts: HashMap<PathBuf, usize>,
    /// Where remote filesystems are mounted.
    remote: Vec<PathBuf>,
}

/// One step of a path that is still to be taken.
enum Step {
    Root,
    Up,
    Name(OsString),
}

/// Puts the steps of a path on the stack, the first one on top.
fn push(steps: &mut Vec<Step>, path: &Path) {
    steps.extend(path.components().rev().filter_map(|part| match part {
        Component::RootDir => Some(Step::Root),
        Component::ParentDir => Some(Step::Up),
        Component::Normal(name) => Some(Step::Name(name.to_owned())),
        Component::CurDir | Component::Prefix(_) => None,
    }));
}

impl Tree {
    /// The drafts that the way from a link to its target goes into, each once.
    ///
    /// It follows the links on the way, as the kernel does, since `..` after a linked folder leads
    /// somewhere else than the text says. A draft that is only passed through counts too: without it
    /// the way is broken. So does a target that is not there.
    fn drafts_on_the_way(&self, link: &Path, target: &Path) -> Vec<usize> {
        let mut at = link.parent().unwrap_or(link).to_path_buf();
        let mut steps = Vec::new();
        push(&mut steps, target);
        let mut into = Vec::new();
        let mut hops = 0;
        while let Some(step) = steps.pop() {
            match step {
                Step::Root => at = PathBuf::from("/"),
                Step::Up => {
                    at.pop();
                }
                Step::Name(name) => {
                    at.push(name);
                    if let Some(&draft) = self.drafts.get(&at)
                        && !into.contains(&draft)
                    {
                        into.push(draft);
                    }
                    if let Some(next) = self.target_of(&at) {
                        hops += 1;
                        if hops > MOST_HOPS {
                            break;
                        }
                        at.pop();
                        push(&mut steps, &next);
                    }
                }
            }
        }
        into
    }

    /// Where the link at this path leads, if there is one.
    fn target_of(&self, path: &Path) -> Option<PathBuf> {
        if path.starts_with(&self.root) {
            return self.links.get(path).cloned();
        }
        // Outside of the scan only the disk knows. A home directory can be a link, for example.
        if self.remote.iter().any(|mount| path.starts_with(mount)) {
            return None;
        }
        fs::read_link(path).ok()
    }
}

/// Calls `work` for every item on several threads and gathers what it returns, in no particular order.
fn in_parallel<T: Sync, R: Send>(
    items: &[T],
    threads: usize,
    work: impl Fn(&T) -> Option<R> + Sync,
) -> Vec<R> {
    let size = items.len().div_ceil(threads.max(1)).max(1);
    let work = &work;
    let run = |part: &[T]| part.iter().filter_map(work).collect::<Vec<_>>();
    thread::scope(|scope| {
        let parts: Vec<_> = items
            .chunks(size)
            .map(|part| {
                let thread = thread::Builder::new().spawn_scoped(scope, move || run(part));
                (part, thread.ok())
            })
            .collect();
        parts
            .into_iter()
            .flat_map(|(part, thread)| {
                // Without its thread the part is done here. A link that is missed could cost work.
                thread
                    .and_then(|thread| thread.join().ok())
                    .unwrap_or_else(|| run(part))
            })
            .collect()
    })
}

#[cfg(test)]
#[path = "links/tests.rs"]
mod tests;
