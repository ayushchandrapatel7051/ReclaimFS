//! The `large` command: scans a directory and lists its largest files, wherever they are.

use std::io::{self, Write};
use std::process::ExitCode;

use clap::Args;
use reclaimfs_core::explore::{LargeFiles, large_files};
use reclaimfs_core::scan::{CancelToken, Scan, ScanReport};
use reclaimfs_core::settings::Settings;
use serde_json::json;

use crate::format::{iec, printable};
use crate::scan::{self, Stdout, Target};
use crate::summary::counted;
use crate::{CliError, EXIT_CODES, size};

#[derive(Debug, Args)]
#[command(after_help = EXIT_CODES)]
pub(crate) struct LargeArgs {
    #[command(flatten)]
    target: Target,
    /// List only files that use at least SIZE of disk space, such as 500M or 2G
    ///
    /// SIZE is a whole number of bytes, or a number with a unit. K, M, G, T and KiB, MiB, GiB, TiB
    /// are powers of 1024. KB, MB, GB, TB are powers of 1000.
    #[arg(
        long,
        value_name = "SIZE",
        default_value = "100M",
        value_parser = size::parse,
        // So that `-1M` is refused as a size and not taken for an unknown option.
        allow_hyphen_values = true
    )]
    min_size: u64,
    /// How many of the largest files to list, 0 for only the total
    #[arg(long, value_name = "N", default_value_t = 20)]
    top: usize,
    /// Print JSON with exact byte counts instead of a table
    #[arg(long)]
    json: bool,
}

pub(crate) fn run(args: &LargeArgs) -> Result<ExitCode, CliError> {
    let nothing_more = |_: &Scan, _: &Settings, _: &CancelToken| Ok(Some(()));
    let print = |out: &mut Stdout, scan: &Scan, report: &ScanReport, ()| {
        let found = large_files(scan, args.min_size, args.top);
        if args.json {
            write_json(out, report, args.min_size, &found)
        } else {
            write_table(out, report, args.min_size, args.top, &found)
        }
    };
    scan::run_and_print(&args.target, 0, args.json, false, nothing_more, print)
}

/// The identifiers of the core are left out: they mean nothing outside this process.
fn write_json(
    out: &mut impl Write,
    report: &ScanReport,
    min_bytes: u64,
    found: &LargeFiles,
) -> io::Result<()> {
    let files: Vec<_> = found
        .files
        .iter()
        .map(|file| {
            json!({
                "path": file.path.to_string_lossy(),
                "allocatedBytes": file.allocated_bytes,
                "apparentBytes": file.apparent_bytes,
                "modified": file.modified,
                "hardLinked": file.hard_linked,
            })
        })
        .collect();
    let value = json!({
        "root": report.root.to_string_lossy(),
        "minBytes": min_bytes,
        "complete": report.complete,
        "unreadableCount": report.unreadable_count,
        "excludedCount": report.excluded_count,
        "count": found.count,
        "allocatedBytes": found.allocated_bytes,
        "files": files,
    });
    serde_json::to_writer_pretty(&mut *out, &value)?;
    writeln!(out)
}

/// Writes the listed files, if any, and the line with the total. An incomplete scan can have missed
/// files, so its numbers are lower limits.
fn write_table(
    out: &mut impl Write,
    report: &ScanReport,
    min_bytes: u64,
    top: usize,
    found: &LargeFiles,
) -> io::Result<()> {
    let minimum = iec(min_bytes);
    if found.count == 0 {
        let searched = if report.complete {
            "No file"
        } else {
            "No file that could be read"
        };
        return writeln!(out, "{searched} uses {minimum} or more.");
    }

    let at_least = if report.complete { "" } else { "at least " };
    if !found.files.is_empty() {
        let rows: Vec<_> = found
            .files
            .iter()
            .map(|file| (iec(file.allocated_bytes), file))
            .collect();
        let width = rows.iter().map(|(size, _)| size.len()).fold(4, usize::max);
        writeln!(out, "{:>width$}  PATH", "SIZE")?;
        for (size, file) in rows {
            let mark = if file.hard_linked {
                " (hard-linked)"
            } else {
                ""
            };
            let path = printable(file.path.as_os_str());
            writeln!(out, "{size:>width$}  {path}{mark}")?;
        }
    }
    let more = found.count.saturating_sub(found.files.len());
    if top > 0 && more > 0 {
        let files = counted(more as u64, "more file", "more files");
        writeln!(out, "and {at_least}{files}")?;
    }
    if !found.files.is_empty() {
        writeln!(out)?;
    }

    let start = if report.complete { "" } else { "At least " };
    writeln!(
        out,
        "{start}{} of {minimum} or more {} {at_least}{}",
        counted(found.count as u64, "file", "files"),
        if found.count == 1 { "uses" } else { "use" },
        iec(found.allocated_bytes),
    )?;
    if found.files.iter().any(|file| file.hard_linked) {
        writeln!(
            out,
            "Removing one name of a hard-linked file frees no space."
        )?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::ffi::OsString;
    use std::os::unix::ffi::OsStringExt;
    use std::path::PathBuf;

    use reclaimfs_core::explore::LargeFile;
    use reclaimfs_core::tree::NodeId;

    use super::*;

    const MIB: u64 = 1024 * 1024;

    fn file(path: impl Into<PathBuf>, allocated_bytes: u64) -> LargeFile {
        LargeFile {
            id: NodeId::ROOT,
            directory: NodeId::ROOT,
            path: path.into(),
            allocated_bytes,
            apparent_bytes: allocated_bytes,
            modified: 0,
            hard_linked: false,
        }
    }

    fn report(complete: bool) -> ScanReport {
        ScanReport {
            root: "/data".into(),
            allocated_bytes: 0,
            apparent_bytes: 0,
            file_count: 0,
            directory_count: 1,
            complete,
            unreadable_count: usize::from(!complete),
            unreadable: Vec::new(),
            excluded_count: 0,
            volume: None,
            vanished_count: 0,
            largest: Vec::new(),
            elapsed_ms: 0,
        }
    }

    fn render(complete: bool, top: usize, count: usize, files: Vec<LargeFile>) -> String {
        let found = LargeFiles {
            count,
            allocated_bytes: 900 * MIB,
            files,
        };
        let mut out = Vec::new();
        write_table(&mut out, &report(complete), 100 * MIB, top, &found).unwrap();
        String::from_utf8(out).unwrap()
    }

    fn two_files() -> Vec<LargeFile> {
        let mut linked = file("/data/web-app/cache.bin", 120 * MIB);
        linked.hard_linked = true;
        vec![file("/data/ml-lab/model.bin", 1536 * MIB), linked]
    }

    #[test]
    fn table_marks_hard_links_and_says_how_many_more_there_are() {
        let expected = "     SIZE  PATH
  1.5 GiB  /data/ml-lab/model.bin
120.0 MiB  /data/web-app/cache.bin (hard-linked)
and 1,235 more files

1,237 files of 100.0 MiB or more use 900.0 MiB
Removing one name of a hard-linked file frees no space.
";
        assert_eq!(render(true, 2, 1237, two_files()), expected);
    }

    #[test]
    fn an_incomplete_scan_gives_lower_limits() {
        let text = render(false, 2, 3, two_files());
        assert!(text.contains("\nand at least 1 more file\n"), "{text}");
        assert!(
            text.contains("\nAt least 3 files of 100.0 MiB or more use at least 900.0 MiB\n"),
            "{text}"
        );
        assert_eq!(
            render(false, 2, 0, Vec::new()),
            "No file that could be read uses 100.0 MiB or more.\n"
        );
    }

    #[test]
    fn no_match_is_one_sentence() {
        assert_eq!(
            render(true, 20, 0, Vec::new()),
            "No file uses 100.0 MiB or more.\n"
        );
    }

    #[test]
    fn top_0_prints_only_the_total() {
        assert_eq!(
            render(true, 0, 1, Vec::new()),
            "1 file of 100.0 MiB or more uses 900.0 MiB\n"
        );
    }

    #[test]
    fn paths_cannot_break_the_line_or_control_the_terminal() {
        let path = OsString::from_vec(b"/data/a\nb\x1b[2J\xff".to_vec());
        let text = render(true, 20, 1, vec![file(path, MIB)]);
        assert!(text.contains("  /data/a\\nb\\u{1b}[2J\u{fffd}\n"), "{text}");
    }
}
