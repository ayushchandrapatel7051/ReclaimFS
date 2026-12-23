//! The `compare` command: what has changed between two scans of a folder.

use std::io::{self, BufWriter, Write};
use std::path::Path;

use clap::Args;
use reclaimfs_core::snapshots::{self, Comparison, FileChanges, Growth, Snapshot, SnapshotId};
use reclaimfs_core::store::Store;
use reclaimfs_core::tree::Kind;

use crate::CliError;
use crate::format::{date, iec, printable, write_columns};
use crate::snapshots::open_store;
use crate::summary::{counted, grouped};

#[derive(Debug, Args)]
pub(crate) struct CompareArgs {
    /// A scan, by the id that `reclaimfs snapshots` lists
    #[arg(value_name = "A")]
    first: SnapshotId,
    /// Another scan of the same folder [default: the newest one]
    #[arg(value_name = "B")]
    second: Option<SnapshotId>,
    /// How many large files and logs to list in each section, 0 for only the numbers
    #[arg(long, value_name = "N", default_value_t = 10)]
    top: usize,
    /// Print JSON with exact byte counts instead of tables
    #[arg(long)]
    json: bool,
}

pub(crate) fn run(args: &CompareArgs) -> Result<(), CliError> {
    let store = open_store()?;
    let second = match args.second {
        Some(second) => second,
        None => newest(&store, args.first)?,
    };
    if second == args.first {
        return Err(CliError::SameScan(second));
    }
    let comparison = snapshots::compare(&store, args.first, second)?;

    let mut out = BufWriter::new(io::stdout().lock());
    if args.json {
        serde_json::to_writer_pretty(&mut out, &comparison).map_err(io::Error::from)?;
        writeln!(out)?;
    } else {
        write_text(&mut out, &comparison, args.top)?;
    }
    out.flush()?;
    Ok(())
}

/// The newest scan of the series of `id`, which has to be another one.
fn newest(store: &Store, id: SnapshotId) -> Result<SnapshotId, CliError> {
    let series = snapshots::series(store, id)?;
    match series.as_slice() {
        [newest, ..] if newest.id != id => Ok(newest.id),
        [_, before, ..] => Err(CliError::NewestScan(id, before.id)),
        _ => Err(CliError::OnlyScan(id)),
    }
}

/// Writes the totals and then a section for each kind of change that there is.
fn write_text(out: &mut impl Write, comparison: &Comparison, top: usize) -> io::Result<()> {
    let Comparison { before, after, .. } = comparison;
    let complete = before.unreadable_count == 0 && after.unreadable_count == 0;
    let folder = printable(after.root.as_os_str());
    let span = format!(
        "from {} to {} (scans {} and {})",
        date(before.taken_at),
        date(after.taken_at),
        before.id,
        after.id,
    );
    if is_unchanged(comparison) {
        let read = if complete {
            ""
        } else {
            " in what could be read"
        };
        return writeln!(out, "Nothing has changed in size{read} in {folder} {span}.");
    }

    writeln!(out, "{folder}, {span}")?;
    let size = |snapshot: &Snapshot| {
        let at_least = if snapshot.unreadable_count > 0 {
            "at least "
        } else {
            ""
        };
        format!("{at_least}{}", iec(snapshot.allocated_bytes))
    };
    writeln!(
        out,
        "From {} to {}: {} grown, {} shrunk.",
        size(before),
        size(after),
        iec(comparison.grown_bytes),
        iec(comparison.shrunk_bytes),
    )?;
    if !complete {
        writeln!(
            out,
            "Not all could be read, so some changes may only seem to be ones."
        )?;
    }

    write_growths(out, "What has grown", "GROWTH", &comparison.grown)?;
    write_growths(out, "What has shrunk", "SHRUNK", &comparison.shrunk)?;
    write_files(
        out,
        "New large files (not there or small before)",
        &comparison.new_files,
        top,
    )?;
    write_files(
        out,
        "Large files that are gone (deleted or small now)",
        &comparison.deleted_files,
        top,
    )?;

    if comparison.moved_count > 0 {
        let files = counted(comparison.moved_count as u64, "file", "files");
        writeln!(out, "\nMoved large files: {files}")?;
        let rows: Vec<_> = comparison
            .moved_files
            .iter()
            .take(top)
            .map(|file| {
                let from = printable(file.from.as_os_str());
                let to = printable(file.to.as_os_str());
                [iec(file.allocated_bytes), format!("{from} -> {to}")]
            })
            .collect();
        write_listed(out, ["SIZE", "FROM -> TO"], &rows, comparison.moved_count)?;
    }

    let logs = &comparison.growing_logs;
    if !logs.is_empty() {
        let files = counted(logs.len() as u64, "file", "files");
        writeln!(out, "\nGrowing log files: {files}")?;
        let rows: Vec<_> = logs
            .iter()
            .take(top)
            .map(|log| {
                let mut path = printable(log.path.as_os_str());
                let mut per_day = iec(log.bytes_per_day);
                if log.before_bytes.is_none() {
                    path.push_str(" (new or small before)");
                    per_day.insert_str(0, "at least ");
                }
                [per_day, iec(log.after_bytes), path]
            })
            .collect();
        write_listed(out, ["PER DAY", "NOW", "PATH"], &rows, logs.len())?;
    }
    Ok(())
}

fn is_unchanged(comparison: &Comparison) -> bool {
    comparison.grown_bytes == 0
        && comparison.shrunk_bytes == 0
        && comparison.new_files.count == 0
        && comparison.deleted_files.count == 0
        && comparison.moved_count == 0
        && comparison.growing_logs.is_empty()
}

fn write_growths(
    out: &mut impl Write,
    title: &str,
    column: &str,
    growths: &[Growth],
) -> io::Result<()> {
    if growths.is_empty() {
        return Ok(());
    }
    writeln!(out, "\n{title}")?;
    let rows: Vec<_> = growths
        .iter()
        .map(|growth| {
            let now = growth
                .after_bytes
                .map_or_else(|| "gone or small".to_owned(), iec);
            let mut path = path_of(&growth.path, growth.kind);
            let marks = [
                (growth.before_bytes.is_none(), "new or small before"),
                (growth.is_rest, "the rest of this folder"),
                (!growth.exact, "uncertain, not all could be read"),
            ];
            for (_, mark) in marks.iter().filter(|(applies, _)| *applies) {
                path = format!("{path} ({mark})");
            }
            [iec(growth.bytes), now, path]
        })
        .collect();
    write_columns(out, [column, "NOW", "PATH"], &rows)
}

/// A folder ends in `/`, as in the table of a scan.
fn path_of(path: &Path, kind: Kind) -> String {
    let mut text = printable(path.as_os_str());
    if kind == Kind::Directory && !text.ends_with('/') {
        text.push('/');
    }
    text
}

fn write_files(
    out: &mut impl Write,
    title: &str,
    changes: &FileChanges,
    top: usize,
) -> io::Result<()> {
    if changes.count == 0 {
        return Ok(());
    }
    let files = counted(changes.count as u64, "file", "files");
    writeln!(out, "\n{title}: {files}, {}", iec(changes.allocated_bytes))?;
    let rows: Vec<_> = changes
        .files
        .iter()
        .take(top)
        .map(|file| [iec(file.allocated_bytes), printable(file.path.as_os_str())])
        .collect();
    write_listed(out, ["SIZE", "PATH"], &rows, changes.count)
}

/// Writes the rows that are listed, and how many of `count` are not.
fn write_listed<const N: usize>(
    out: &mut impl Write,
    header: [&str; N],
    rows: &[[String; N]],
    count: usize,
) -> io::Result<()> {
    if rows.is_empty() {
        return Ok(());
    }
    write_columns(out, header, rows)?;
    let more = count.saturating_sub(rows.len());
    if more > 0 {
        writeln!(out, "and {} more", grouped(more as u64))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use reclaimfs_core::snapshots::{FileChange, LogGrowth, MovedFile};

    use super::*;

    const MIB: u64 = 1024 * 1024;

    fn snapshot(id: &str, unreadable_count: u32) -> Snapshot {
        Snapshot {
            id: id.parse().unwrap(),
            root: "/data".into(),
            taken_at: 0,
            allocated_bytes: 100 * MIB,
            file_count: 1,
            directory_count: 1,
            unreadable_count,
            volume: None,
            pinned: false,
        }
    }

    fn unchanged(unreadable_count: u32) -> Comparison {
        Comparison {
            before: snapshot("1", 0),
            after: snapshot("2", unreadable_count),
            grown_bytes: 0,
            shrunk_bytes: 0,
            grown: Vec::new(),
            shrunk: Vec::new(),
            new_files: FileChanges::default(),
            deleted_files: FileChanges::default(),
            moved_files: Vec::new(),
            moved_count: 0,
            growing_logs: Vec::new(),
        }
    }

    fn render(comparison: &Comparison, top: usize) -> String {
        let mut out = Vec::new();
        write_text(&mut out, comparison, top).unwrap();
        String::from_utf8(out).unwrap()
    }

    fn growth(path: &str, bytes: u64) -> Growth {
        Growth {
            path: path.into(),
            kind: Kind::Directory,
            bytes,
            before_bytes: Some(MIB),
            after_bytes: Some(MIB + bytes),
            is_rest: false,
            exact: true,
        }
    }

    #[test]
    fn nothing_changed_is_one_sentence() {
        let text = render(&unchanged(0), 10);
        assert_eq!(text.lines().count(), 1);
        assert!(
            text.starts_with("Nothing has changed in size in /data from "),
            "{text}"
        );
        assert!(render(&unchanged(1), 10).contains(" in what could be read in /data "));
    }

    #[test]
    fn every_kind_of_change_has_its_marks() {
        let mut changed = unchanged(1);
        changed.grown_bytes = 9 * MIB;
        changed.shrunk_bytes = 2 * MIB;
        changed.grown = vec![
            Growth {
                before_bytes: None,
                exact: false,
                ..growth("/data/a\nb", 5 * MIB)
            },
            Growth {
                is_rest: true,
                ..growth("/data", 4 * MIB)
            },
        ];
        changed.shrunk = vec![Growth {
            kind: Kind::File,
            after_bytes: None,
            ..growth("/data/old.bin", 2 * MIB)
        }];
        changed.new_files = FileChanges {
            count: 3,
            allocated_bytes: 60 * MIB,
            files: vec![FileChange {
                path: "/data/model.bin".into(),
                allocated_bytes: 30 * MIB,
                modified: 0,
            }],
        };
        changed.moved_count = 1;
        changed.moved_files = vec![MovedFile {
            from: "/data/a.iso".into(),
            to: "/data/iso/a.iso".into(),
            allocated_bytes: 20 * MIB,
        }];
        changed.growing_logs = vec![LogGrowth {
            path: "/data/app.log".into(),
            before_bytes: None,
            after_bytes: 17 * MIB,
            bytes_per_day: MIB,
        }];
        let text = render(&changed, 10);
        for expected in [
            "From 100.0 MiB to at least 100.0 MiB: 9.0 MiB grown, 2.0 MiB shrunk.\n",
            "Not all could be read",
            "/data/a\\nb/ (new or small before) (uncertain, not all could be read)\n",
            "/data/ (the rest of this folder)\n",
            "gone or small  /data/old.bin\n",
            "New large files (not there or small before): 3 files, 60.0 MiB\n",
            "/data/model.bin\nand 2 more\n",
            "/data/a.iso -> /data/iso/a.iso\n",
            "at least 1.0 MiB",
            "/data/app.log (new or small before)\n",
        ] {
            assert!(text.contains(expected), "{expected:?} is not in:\n{text}");
        }
        assert!(!text.contains("are gone"), "an empty section:\n{text}");

        let numbers = render(&changed, 0);
        assert!(numbers.contains(": 3 files, 60.0 MiB\n"), "{numbers}");
        assert!(
            !numbers.contains("model.bin") && !numbers.contains(" more"),
            "{numbers}"
        );
    }
}
