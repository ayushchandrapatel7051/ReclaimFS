//! Single files of which others have the same content.
//!
//! A file goes only if another file with its content stays, and only if no program looks for it by
//! its path. A file is removed under all of its names or not at all.

use std::collections::{HashMap, HashSet};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Component, Path};

use rustix::fs::OFlags;

use super::recheck::GitNow;
use super::{Contents, LeftOut, PlanItem, Subject, protection_of_place};
use crate::detect::{Analysis, AnalysisOptions, Reclaimable, Restoration, Risk, found_by_path};
use crate::duplicates::Duplicates;
use crate::scan::Scan;
use crate::tree::{NodeId, NodeRef};

/// Files whose presence makes a folder the data of a database.
const DATABASE_MARKS: [&str; 3] = ["PG_VERSION", "ibdata1", "WiredTiger"];
/// What the repositories of restic and Kopia hold. All of one row has to be there.
const BACKUP_MARKS: [&[&str]; 2] = [
    &["config", "data", "index", "keys", "snapshots"],
    &["kopia.repository.f"],
];
/// How the `README` in a repository of Borg starts.
const BORG_README: &[u8] = b"This is a Borg";
/// Folders that the system empties by itself, at a restart or after some days.
const EMPTIED: [&str; 4] = ["/tmp", "/var/tmp", "/run", "/dev/shm"];
/// The numbers of the filesystems that are gone after a restart, from `linux/magic.h`: tmpfs and ramfs.
const IN_MEMORY: [i64; 2] = [0x0102_1994, 0x8584_58f6];
const SQLITE_HEADER: &[u8] = b"SQLite format 3\0";

/// What is needed to look at picked files.
pub(super) struct Context<'a> {
    pub(super) scan: &'a Scan,
    pub(super) analysis: &'a Analysis,
    pub(super) options: &'a AnalysisOptions,
    /// The findings that are in the plan. What lies in them goes with them.
    pub(super) going: &'a [PlanItem],
}

/// What becomes of the picked files.
#[derive(Default)]
pub(super) struct Copies {
    pub(super) items: Vec<PlanItem>,
    pub(super) left_out: Vec<LeftOut>,
    /// What the filesystem gets back, for each group.
    pub(super) reclaimable: Vec<Reclaimable>,
}

impl Copies {
    fn leave(&mut self, node: NodeRef<'_>, reasons: Vec<String>) {
        self.left_out.push(LeftOut {
            path: node.path(),
            allocated_bytes: node.allocated_bytes(),
            reasons,
        });
    }
}

/// Sorts the picked names into items and what stays.
pub(super) fn propose(
    context: &Context<'_>,
    duplicates: Option<&Duplicates>,
    picked: &[NodeId],
) -> Copies {
    let mut copies = Copies::default();
    let Some(duplicates) = duplicates else {
        for &id in picked {
            let reason = "Files were not compared, so it is not known whether another copy exists.";
            copies.leave(context.scan.tree.node(id), vec![reason.into()]);
        }
        return copies;
    };
    let groups: Vec<_> = duplicates.file_names().collect();
    let mut positions = HashMap::new();
    for (group, files) in groups.iter().enumerate() {
        for (file, names) in files.iter().enumerate() {
            positions.extend(names.iter().map(|&name| (name, (group, file))));
        }
    }
    // The picked files of each group, both in the order in which they were picked.
    let mut wanted: Vec<(usize, Vec<usize>)> = Vec::new();
    for &id in picked {
        let Some(&(group, file)) = positions.get(&id) else {
            let reason = "No other file is known to have the same content.";
            copies.leave(context.scan.tree.node(id), vec![reason.into()]);
            continue;
        };
        match wanted.iter_mut().find(|(known, _)| *known == group) {
            Some((_, files)) if files.contains(&file) => {}
            Some((_, files)) => files.push(file),
            None => wanted.push((group, vec![file])),
        }
    }

    let managed: HashSet<NodeId> = context.analysis.managed.iter().copied().collect();
    let git = GitNow::new(context.analysis, &context.options.places);
    for (group, files) in wanted {
        let names = |file: usize| -> Vec<NodeRef<'_>> {
            let ids = groups[group][file].iter();
            ids.map(|&id| context.scan.tree.node(id)).collect()
        };
        let removable: Vec<usize> = files
            .iter()
            .copied()
            .filter(|&file| {
                let names = names(file);
                match context.refusals(&names, &managed, &git) {
                    None => true,
                    Some(refusals) => {
                        for (node, reasons) in names.into_iter().zip(refusals) {
                            copies.leave(node, reasons);
                        }
                        false
                    }
                }
            })
            .collect();
        if removable.is_empty() {
            continue;
        }
        let others = (0..groups[group].len()).filter(|file| !files.contains(file));
        let others: Vec<_> = others.map(names).collect();
        let removed: Vec<_> = removable.iter().flat_map(|&file| names(file)).collect();
        match context.stays(&others, &removed) {
            Err(reason) => {
                for node in removed {
                    copies.leave(node, vec![reason.into()]);
                }
            }
            Ok(stays) => {
                for &file in &removable {
                    let alone = duplicates.freed_by(context.scan, group, &[file]);
                    add_items(&mut copies.items, &names(file), stays, alone);
                }
                let together = duplicates.freed_by(context.scan, group, &removable);
                copies.reclaimable.push(together);
            }
        }
    }
    copies
}

/// One item for each name of a file.
fn add_items(
    items: &mut Vec<PlanItem>,
    names: &[NodeRef<'_>],
    stays: NodeRef<'_>,
    reclaimable: Reclaimable,
) {
    let stays = stays.path();
    let evidence = format!(
        "{} has the same content. The two are compared once more before the move.",
        stays.display()
    );
    for (position, node) in names.iter().enumerate() {
        items.push(PlanItem {
            path: node.path(),
            subject: Subject::Copy {
                stays: stays.clone(),
            },
            // The space is there once, however many names lead to it.
            allocated_bytes: if position == 0 {
                node.allocated_bytes()
            } else {
                0
            },
            reclaimable: if names.len() == 1 {
                reclaimable
            } else {
                Reclaimable::Exact(0)
            },
            risk: Risk::Review,
            reasons: vec!["Only you know which copy you need.".into()],
            evidence: vec![evidence.clone()],
            restoration: Restoration::default(),
            contents: Some(Contents::of(*node)),
        });
    }
}

impl Context<'_> {
    /// The finding in the plan that this lies in.
    fn goes_with(&self, path: &Path) -> Option<&PlanItem> {
        self.going.iter().find(|item| path.starts_with(&item.path))
    }

    /// Why a file has to stay, for each of its names. `None` if nothing speaks against removing it.
    fn refusals(
        &self,
        names: &[NodeRef<'_>],
        managed: &HashSet<NodeId>,
        git: &GitNow,
    ) -> Option<Vec<Vec<String>>> {
        let paths: Vec<_> = names.iter().map(|node| node.path()).collect();
        // A file that goes with a folder needs no other reason.
        if let Some(outer) = paths.iter().find_map(|path| self.goes_with(path)) {
            let title = outer.subject.title();
            let reasons = paths.iter().map(|path| {
                vec![if path.starts_with(&outer.path) {
                    format!("It lies in {title}, which you picked as well, and goes with it.")
                } else {
                    format!(
                        "Another name of this file lies in {title}, which you picked as well, so \
                         removing this name would free nothing."
                    )
                }]
            });
            return Some(reasons.collect());
        }

        let mut reasons: Vec<Vec<String>> = names
            .iter()
            .zip(&paths)
            .map(|(&node, path)| {
                let mut reasons = against_name(node, managed);
                if self.options.keep.iter().any(|keep| path.starts_with(keep)) {
                    reasons.push("You chose to keep what is in this folder.".into());
                }
                reasons.extend(protection_of_place(path, &self.options.places));
                reasons.extend(git.objections(path, true, &[]));
                reasons
            })
            .collect();
        let first = names.first()?;
        let linked = first.linked_file().map_or(1, |file| file.names);
        let of_file = if linked > names.len() as u64 {
            Some(
                "It has a name outside of the scanned folder, so removing it here would free \
                 nothing."
                    .to_owned(),
            )
        } else {
            against_contents(*first)
        };
        for own in &mut reasons {
            own.extend(of_file.clone());
        }

        let refused = reasons.iter().position(|own| !own.is_empty())?;
        let other = format!(
            "Its other name {} has to stay, so removing this one would free nothing.",
            paths[refused].display()
        );
        for own in reasons.iter_mut().filter(|own| own.is_empty()) {
            own.push(other.clone());
        }
        Some(reasons)
    }

    /// The file that stays of those that were not picked: one on the same volume, then one in a
    /// folder to keep, then the first by path.
    fn stays<'a>(
        &self,
        others: &[Vec<NodeRef<'a>>],
        removed: &[NodeRef<'_>],
    ) -> Result<NodeRef<'a>, &'static str> {
        if others.is_empty() {
            return Err(
                "All files with this content were picked, so none of them is removed. \
                        Leave out the one that you want to keep.",
            );
        }
        let identity = |node: NodeRef<'_>| {
            let found = fs::symlink_metadata(node.path()).ok()?;
            Some((found.dev(), found.ino()))
        };
        let going: Vec<_> = removed.iter().filter_map(|&node| identity(node)).collect();
        let volume = going.first().map(|&(volume, _)| volume);
        let mut goes_too = false;
        let mut is_temporary = false;
        let is_lasting = removed.iter().any(|node| !is_short_lived(&node.path()));
        let best = others
            .iter()
            .flatten()
            .filter_map(|&node| {
                let path = node.path();
                if self.goes_with(&path).is_some() {
                    goes_too = true;
                    return None;
                }
                if is_in_trash(&path) || open_as_scanned(node).is_err() {
                    return None;
                }
                if is_lasting && is_short_lived(&path) {
                    is_temporary = true;
                    return None;
                }
                let found = identity(node)?;
                if going.contains(&found) {
                    return None;
                }
                let kept = self.options.keep.iter().any(|keep| path.starts_with(keep));
                Some(((Some(found.0) != volume, !kept, path), node))
            })
            .min_by(|(a, _), (b, _)| a.cmp(b));
        best.map(|(_, node)| node).ok_or(if goes_too {
            "The other files with this content go with what else you picked, or cannot be read. So \
             this one stays."
        } else if is_temporary {
            "The other files with this content are in memory or in a folder for temporary files, which \
             the system empties. So this one stays."
        } else {
            "The other files with this content can no longer be read, or are in the trash. So this \
             one stays."
        })
    }
}

/// What speaks against removing a file, going by its name and by where the scan found it.
pub(super) fn against_name(node: NodeRef<'_>, managed: &HashSet<NodeId>) -> Vec<String> {
    let mut reasons = Vec::new();
    if !node.is_owned() {
        reasons.push("It belongs to another user.".into());
    }
    let path = node.path();
    let name = path.file_name().unwrap_or_default();
    reasons.extend(found_by_path(name).map(str::to_owned));
    // The database or the backup can start above the scanned folder.
    if let Some(reason) = path.ancestors().skip(1).find_map(against_folder) {
        reasons.push(reason.into());
    }
    if node
        .ancestors()
        .any(|folder| managed.contains(&folder.id()))
    {
        reasons.push(
            "It lies in a folder that belongs to a program, which relies on every file in it."
                .into(),
        );
    }
    reasons
}

/// Whether the files in a folder only make sense together. A copy elsewhere replaces none of them.
fn against_folder(folder: &Path) -> Option<&'static str> {
    let holds = |name: &&str| fs::symlink_metadata(folder.join(name)).is_ok();
    if DATABASE_MARKS.iter().any(holds) {
        return Some("It lies in the folder of a database.");
    }
    let is_borg = || {
        let mut start = [0; BORG_README.len()];
        ["config", "data", "README"].iter().all(holds)
            && open_to_read(&folder.join("README"))
                .and_then(|mut file| file.read_exact(&mut start))
                .is_ok()
            && start == BORG_README
    };
    let is_backup = BACKUP_MARKS.iter().any(|marks| marks.iter().all(holds)) || is_borg();
    is_backup.then_some("It is part of a backup, which needs every one of its files.")
}

/// What speaks against removing a file, going by what is in it now.
pub(super) fn against_contents(node: NodeRef<'_>) -> Option<String> {
    let start = open_as_scanned(node).and_then(|file| {
        let mut start = Vec::new();
        file.take(SQLITE_HEADER.len() as u64)
            .read_to_end(&mut start)?;
        Ok(start)
    });
    match start {
        Ok(start) if start == SQLITE_HEADER => {
            Some("It is a database, which a program may expect at this place.".into())
        }
        Ok(_) => None,
        Err(_) => Some("It cannot be read as it was when the folder was scanned.".into()),
    }
}

/// Opens a file for reading, if it is still a file with the length and time that the scan saw.
fn open_as_scanned(node: NodeRef<'_>) -> io::Result<File> {
    let file = open_to_read(&node.path())?;
    let found = file.metadata()?;
    if found.is_file() && found.len() == node.apparent_bytes() && found.mtime() == node.modified() {
        Ok(file)
    } else {
        Err(io::Error::other("it has changed"))
    }
}

/// Neither follows a link nor waits for the other end of a pipe.
fn open_to_read(path: &Path) -> io::Result<File> {
    let flags = OFlags::NOFOLLOW | OFlags::NONBLOCK;
    OpenOptions::new()
        .read(true)
        .custom_flags(flags.bits().cast_signed())
        .open(path)
}

/// Whether the system removes it by itself some day. Such a copy is none that stays, unless the one that
/// goes is no better.
fn is_short_lived(path: &Path) -> bool {
    EMPTIED.iter().any(|folder| path.starts_with(folder))
        || rustix::fs::statfs(path).is_ok_and(|found| IN_MEMORY.contains(&found.f_type))
}

/// Whether it lies in a trash folder. What is there is on its way out and stays for nobody.
fn is_in_trash(path: &Path) -> bool {
    let mut before = None;
    path.components().any(|part| {
        let Component::Normal(name) = part else {
            return false;
        };
        let name = name.as_encoded_bytes();
        let found = name == b".Trash"
            || name.starts_with(b".Trash-")
            || before == Some(&b"Trash"[..]) && name == b"files";
        before = Some(name);
        found
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_the_system_empties_by_itself_is_known_by_its_place_or_its_filesystem() {
        for path in [
            "/tmp/a/photo.jpg",
            "/var/tmp/photo.jpg",
            "/dev/shm/x",
            "/run/user/0/x",
        ] {
            assert!(is_short_lived(Path::new(path)), "{path}");
        }
        for path in [
            "/data/tmp/photo.jpg",
            "/tmpfiles/photo.jpg",
            env!("CARGO_MANIFEST_DIR"),
        ] {
            assert!(!is_short_lived(Path::new(path)), "{path}");
        }
        // Mounted on every system that runs systemd, and in memory.
        let in_memory = Path::new("/sys/fs/cgroup/../../../dev/shm");
        if rustix::fs::statfs("/dev/shm").is_ok_and(|found| found.f_type == 0x0102_1994) {
            assert!(!EMPTIED.iter().any(|folder| in_memory.starts_with(folder)));
            assert!(is_short_lived(in_memory));
        }
    }
}
