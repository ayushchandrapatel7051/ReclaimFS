//! The `snapshots` command, and how a finished scan is remembered for it.

use std::ffi::OsStr;
use std::fs;
use std::io::{self, BufWriter, Write};
use std::os::unix::fs::PermissionsExt;
use std::path::{self, Path, PathBuf};
use std::process::ExitCode;

use clap::{Args, Subcommand};
use reclaimfs_core::scan::Scan;
use reclaimfs_core::snapshots::{self, Snapshot, SnapshotError, SnapshotId};
use reclaimfs_core::store::{Store, StoreError};
use serde_json::{Value, json};

use crate::format::{date, iec, printable, write_columns};
use crate::{CliError, report, with_causes};

#[derive(Debug, Args)]
#[command(args_conflicts_with_subcommands = true)]
pub(crate) struct SnapshotsArgs {
    #[command(subcommand)]
    action: Option<Action>,
    /// List only the scans of this folder, which may be gone by now
    #[arg(long, value_name = "PATH")]
    folder: Option<PathBuf>,
    /// Print JSON with exact byte counts instead of a table
    #[arg(long)]
    json: bool,
}

#[derive(Debug, Subcommand)]
enum Action {
    /// Keep scans until you remove them. Others are thinned out as they get older
    Pin {
        #[arg(value_name = "ID", required = true)]
        ids: Vec<SnapshotId>,
    },
    /// Let pinned scans be thinned out again
    Unpin {
        #[arg(value_name = "ID", required = true)]
        ids: Vec<SnapshotId>,
    },
    /// Forget scans. No file is touched, only the record of the scan is removed
    Remove {
        #[arg(value_name = "ID", required = true)]
        ids: Vec<SnapshotId>,
    },
}

pub(crate) fn open_store() -> Result<Store, StoreError> {
    let path = Store::path_of_current_user()?;
    let store = Store::open(&path)?;
    warn_if_shared(&path);
    Ok(store)
}

/// A duplicate search and a snapshot can open the same database in one command.
pub(crate) fn warn_if_shared(path: &Path) {
    static WARNED: std::sync::Once = std::sync::Once::new();
    if fs::symlink_metadata(path)
        .is_ok_and(|file| file.is_file() && file.permissions().mode() & 0o044 != 0)
    {
        WARNED.call_once(|| {
            let _ = writeln!(
                io::stderr(),
                "reclaimfs: the permissions of {} may let other accounts read your history. Check who can read this file and reach its folder.",
                printable(path.as_os_str()),
            );
        });
    }
}

/// Saves what a scan found. A failure is said on stderr and changes nothing else.
pub(crate) fn remember(scan: &Scan, taken_at: i64) -> Option<(Store, SnapshotId)> {
    let saved = open_store().and_then(|mut store| {
        let id = snapshots::save(&mut store, scan, taken_at)?;
        Ok((store, id))
    });
    saved
        .inspect_err(|error| {
            let problem = with_causes(error);
            // Nothing useful is left to do when stderr is gone.
            let _ = writeln!(
                io::stderr(),
                "reclaimfs: this scan was not remembered: {}",
                printable(OsStr::new(&problem)),
            );
        })
        .ok()
}

/// How the size differs between two scans of a series.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct SizeChange {
    bytes: i64,
    /// Whether both sizes are exact. If not, both are lower limits and this is only close.
    exact: bool,
}

/// `None` if nothing honest can be said: when not as much could be read both times, the difference
/// can be far from the truth.
fn size_change(before: &Snapshot, after: &Snapshot) -> Option<SizeChange> {
    (before.unreadable_count == after.unreadable_count).then(|| SizeChange {
        bytes: after
            .allocated_bytes
            .cast_signed()
            .saturating_sub(before.allocated_bytes.cast_signed()),
        exact: after.unreadable_count == 0,
    })
}

/// How the folder has changed since the scan before this one. `None` if there is no such scan.
pub(crate) fn change_line(store: &Store, id: SnapshotId) -> Option<String> {
    // The scan is saved by now. Reading the one before is not worth a complaint.
    let series = snapshots::series(store, id).ok()?;
    let at = series.iter().position(|snapshot| snapshot.id == id)?;
    sentence(series.get(at + 1)?, &series[at])
}

fn sentence(before: &Snapshot, after: &Snapshot) -> Option<String> {
    let change = size_change(before, after)?;
    let when = date(before.taken_at).replacen(' ', " at ", 1);
    let size = iec(change.bytes.unsigned_abs());
    let (difference, what) = match change.bytes.signum() {
        1 => (format!("{size} more than"), "grown"),
        -1 => (format!("{size} less than"), "changed"),
        _ => ("the same size as".to_owned(), "changed"),
    };
    let difference = if change.exact {
        capitalized(&difference)
    } else {
        format!("About {difference}")
    };
    Some(format!(
        "{difference} on {when}. To see what has {what}: reclaimfs compare {} {}",
        before.id, after.id,
    ))
}

fn capitalized(text: &str) -> String {
    let mut characters = text.chars();
    let first = characters.next().map(|first| first.to_ascii_uppercase());
    first.into_iter().chain(characters).collect()
}

pub(crate) fn run(args: &SnapshotsArgs) -> Result<ExitCode, CliError> {
    let mut store = open_store()?;
    match &args.action {
        None => {
            list(&store, args)?;
            Ok(ExitCode::SUCCESS)
        }
        Some(Action::Pin { ids }) => change(ids, |id| {
            snapshots::set_pinned(&mut store, id, true)?;
            Ok(format!("Pinned scan {id}. It stays until you remove it."))
        }),
        Some(Action::Unpin { ids }) => change(ids, |id| {
            snapshots::set_pinned(&mut store, id, false)?;
            Ok(format!("Unpinned scan {id}. It can be thinned out again."))
        }),
        Some(Action::Remove { ids }) => change(ids, |id| {
            snapshots::remove(&mut store, id)?;
            Ok(format!(
                "Removed the record of scan {id}. No file was deleted."
            ))
        }),
    }
}

/// Does the same to every scan that is named. An unknown id does not stop the others, but the exit
/// code says that not everything was done.
fn change(
    ids: &[SnapshotId],
    mut to: impl FnMut(SnapshotId) -> Result<String, SnapshotError>,
) -> Result<ExitCode, CliError> {
    let mut done = Vec::new();
    let mut code = ExitCode::SUCCESS;
    for &id in ids {
        match to(id) {
            Ok(line) => done.push(line),
            Err(error @ SnapshotError::Unknown(_)) => {
                report(&error.into());
                code = ExitCode::FAILURE;
            }
            Err(error) => return Err(error.into()),
        }
    }
    // Written at the end, so that a closed pipe does not leave some of them undone.
    let mut out = io::stdout().lock();
    for line in done {
        writeln!(out, "{line}")?;
    }
    Ok(code)
}

/// An earlier scan and how it differs from the one before it in its series.
#[derive(Debug)]
struct Listed {
    snapshot: Snapshot,
    /// The one before. `None` for the first of its series.
    previous_id: Option<SnapshotId>,
    /// `None` without one before, or if the difference would say nothing.
    change: Option<SizeChange>,
}

impl Listed {
    fn new(snapshot: Snapshot, previous: Option<&Snapshot>) -> Self {
        Self {
            previous_id: previous.map(|previous| previous.id),
            change: previous.and_then(|previous| size_change(previous, &snapshot)),
            snapshot,
        }
    }

    /// The fields of the core, and how it differs from the one before.
    fn json(&self) -> serde_json::Result<Value> {
        let mut value = serde_json::to_value(&self.snapshot)?;
        if let Some(object) = value.as_object_mut() {
            object.insert("previousId".to_owned(), json!(self.previous_id));
            let bytes = self.change.map(|change| change.bytes);
            object.insert("changeBytes".to_owned(), json!(bytes));
            let exact = self.change.map(|change| change.exact);
            object.insert("changeExact".to_owned(), json!(exact));
        }
        Ok(value)
    }

    fn row(&self) -> [String; 6] {
        let snapshot = &self.snapshot;
        let at_least = if snapshot.unreadable_count > 0 {
            "at least "
        } else {
            ""
        };
        let change = match (self.previous_id, self.change) {
            (None, _) => String::new(),
            (Some(_), None) => "unknown".to_owned(),
            (Some(_), Some(SizeChange { bytes, exact })) => {
                let about = if exact { "" } else { "about " };
                let sign = match bytes.signum() {
                    1 => "+",
                    -1 => "-",
                    _ => "",
                };
                format!("{about}{sign}{}", iec(bytes.unsigned_abs()))
            }
        };
        [
            snapshot.id.to_string(),
            date(snapshot.taken_at),
            format!("{at_least}{}", iec(snapshot.allocated_bytes)),
            change,
            if snapshot.pinned { "yes" } else { "" }.to_owned(),
            printable(snapshot.root.as_os_str()),
        ]
    }
}

fn list(store: &Store, args: &SnapshotsArgs) -> Result<(), CliError> {
    let folder = args.folder.as_deref().map(resolved).transpose()?;
    let found = snapshots::list(store, folder.as_deref())?;

    // Newest first, as in the list: the one before is the next of the same series.
    let mut previous: Vec<(SnapshotId, Snapshot)> = Vec::new();
    let mut listed = Vec::with_capacity(found.len());
    for snapshot in found {
        if !previous.iter().any(|(id, _)| *id == snapshot.id) {
            let series = snapshots::series(store, snapshot.id)?;
            previous.extend(series.windows(2).map(|pair| (pair[0].id, pair[1].clone())));
        }
        let before = previous.iter().find(|(id, _)| *id == snapshot.id);
        listed.push(Listed::new(snapshot, before.map(|(_, before)| before)));
    }

    let mut out = BufWriter::new(io::stdout().lock());
    if args.json {
        let values = listed
            .iter()
            .map(Listed::json)
            .collect::<serde_json::Result<Vec<_>>>()
            .map_err(io::Error::from)?;
        serde_json::to_writer_pretty(&mut out, &values).map_err(io::Error::from)?;
        writeln!(out)?;
    } else if !listed.is_empty() {
        let rows: Vec<_> = listed.iter().map(Listed::row).collect();
        write_columns(
            &mut out,
            ["ID", "WHEN", "SIZE", "CHANGE", "PINNED", "FOLDER"],
            &rows,
        )?;
    } else if let Some(folder) = folder
        && !snapshots::list(store, None)?.is_empty()
    {
        writeln!(
            out,
            "There is no earlier scan of {}. reclaimfs snapshots lists all of them.",
            printable(folder.as_os_str()),
        )?;
    } else {
        writeln!(
            out,
            "There is no earlier scan yet. reclaimfs scan <PATH> saves one."
        )?;
    }
    out.flush()?;
    Ok(())
}

/// The folder as a scan names it: absolute and without symlinks. Of a folder that is gone, the part
/// that is still there is resolved.
fn resolved(folder: &Path) -> io::Result<PathBuf> {
    let folder = path::absolute(folder)?;
    let resolved = folder.ancestors().find_map(|ancestor| {
        let mut there = fs::canonicalize(ancestor).ok()?;
        there.extend(folder.strip_prefix(ancestor).ok()?);
        Some(there)
    });
    Ok(resolved.unwrap_or(folder))
}

#[cfg(test)]
mod tests {
    use super::*;

    const GIB: u64 = 1024 * 1024 * 1024;

    fn snapshot(id: &str, allocated_bytes: u64, unreadable_count: u32) -> Snapshot {
        Snapshot {
            id: id.parse().unwrap(),
            root: "/data".into(),
            taken_at: 0,
            allocated_bytes,
            file_count: 0,
            directory_count: 1,
            unreadable_count,
            volume: None,
            pinned: false,
        }
    }

    #[test]
    fn the_change_is_only_as_sure_as_what_could_be_read() {
        // Size and unreadable folders before and after, and how the sentence starts and ends.
        let cases = [
            (
                (GIB, 0),
                (3 * GIB, 0),
                Some(("2.0 GiB more than on ", "grown")),
            ),
            (
                (3 * GIB, 0),
                (GIB, 0),
                Some(("2.0 GiB less than on ", "changed")),
            ),
            (
                (GIB, 0),
                (GIB, 0),
                Some(("The same size as on ", "changed")),
            ),
            (
                (GIB, 2),
                (3 * GIB, 2),
                Some(("About 2.0 GiB more than on ", "grown")),
            ),
            (
                (GIB, 2),
                (GIB, 2),
                Some(("About the same size as on ", "changed")),
            ),
            ((GIB, 0), (3 * GIB, 1), None),
            ((GIB, 1), (3 * GIB, 0), None),
        ];
        for (before, after, expected) in cases {
            let line = sentence(
                &snapshot("41", before.0, before.1),
                &snapshot("42", after.0, after.1),
            );
            let Some((start, what)) = expected else {
                assert_eq!(line, None, "{before:?} {after:?}");
                continue;
            };
            let line = line.unwrap();
            let end = format!(". To see what has {what}: reclaimfs compare 41 42");
            assert!(line.starts_with(start) && line.ends_with(&end), "{line}");
            assert!(line.contains(" at "), "{line}");
        }
    }

    #[test]
    fn a_list_row_says_what_is_a_lower_limit_or_unknown() {
        let row = |size: u64, unreadable, previous: Option<&Snapshot>| {
            let [_, _, size, change, ..] =
                Listed::new(snapshot("2", size, unreadable), previous).row();
            (size, change)
        };
        let complete = snapshot("1", 2 * GIB, 0);
        let partial = snapshot("1", 2 * GIB, 3);
        let text = |size: &str, change: &str| (size.to_owned(), change.to_owned());
        assert_eq!(row(GIB, 0, None), text("1.0 GiB", ""));
        assert_eq!(row(GIB, 0, Some(&complete)), text("1.0 GiB", "-1.0 GiB"));
        assert_eq!(row(2 * GIB, 0, Some(&complete)), text("2.0 GiB", "0 B"));
        assert_eq!(
            row(3 * GIB, 3, Some(&partial)),
            text("at least 3.0 GiB", "about +1.0 GiB"),
        );
        assert_eq!(
            row(3 * GIB, 1, Some(&complete)),
            text("at least 3.0 GiB", "unknown"),
        );
    }
}
