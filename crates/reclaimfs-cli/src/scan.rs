//! The `scan` command, and how every command that scans does it: shows that the scan is running,
//! stops on Ctrl-C and reports what could not be read.

use std::io::{self, BufWriter, IsTerminal, StdoutLock, Write};
use std::num::NonZeroUsize;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use clap::Args;
use reclaimfs_core::scan::{self, CancelToken, Progress, Scan, ScanError, ScanOptions, ScanReport};
use signal_hook::consts::SIGINT;

use crate::format::iec;
use crate::summary::{self, Rest};
use crate::{CliError, EXIT_CODES};

/// Exit code of a scan that finished but could not read everything.
const INCOMPLETE: u8 = 3;
/// Exit code of a cancelled scan, the one shells report for Ctrl-C.
const CANCELLED: u8 = 130;
/// Returns to the start of the line and erases it.
const ERASE_LINE: &str = "\r\x1b[K";

/// What to scan and how.
#[derive(Debug, Args)]
pub(crate) struct Target {
    /// The directory to measure
    path: PathBuf,
    /// Threads that read directories, 1 to 256 [default: chosen by the disk type]
    #[arg(long, value_name = "N", value_parser = clap::value_parser!(u16).range(1..=256))]
    threads: Option<u16>,
}

#[derive(Debug, Args)]
#[command(after_help = EXIT_CODES)]
pub(crate) struct ScanArgs {
    #[command(flatten)]
    target: Target,
    /// How many of the largest entries to list, 0 for only the total
    #[arg(long, value_name = "N", default_value_t = 10)]
    top: usize,
    /// Print JSON with exact byte counts instead of a table
    #[arg(long)]
    json: bool,
}

pub(crate) fn run(args: &ScanArgs) -> Result<ExitCode, CliError> {
    run_and_print(&args.target, args.top, |out, scan, report| {
        if args.json {
            serde_json::to_writer_pretty(&mut *out, report)?;
            writeln!(out)
        } else {
            let rest = (args.top > 0).then(|| rest(scan, report.largest.len()));
            summary::write(out, report, rest)
        }
    })
}

/// Scans the target and lets `print` write the result to stdout. `print` gets a report with the
/// `largest` biggest entries. What could not be read goes to stderr and decides the exit code.
pub(crate) fn run_and_print(
    target: &Target,
    largest: usize,
    print: impl FnOnce(&mut BufWriter<StdoutLock<'static>>, &Scan, &ScanReport) -> io::Result<()>,
) -> Result<ExitCode, CliError> {
    let interrupted = Arc::new(AtomicBool::new(false));
    // The order matters: the first Ctrl-C finds the flag unset and only sets it. A second one finds
    // it set and ends the process at once.
    signal_hook::flag::register_conditional_default(SIGINT, Arc::clone(&interrupted))
        .and_then(|_| signal_hook::flag::register(SIGINT, Arc::clone(&interrupted)))
        .map_err(CliError::Signal)?;
    let cancel = CancelToken::from(interrupted);

    let options = ScanOptions {
        threads: target.threads.and_then(|n| NonZeroUsize::new(n.into())),
        ..ScanOptions::default()
    };
    let show_progress = io::stderr().is_terminal();
    let result = scan::scan(&target.path, &options, &cancel, |progress| {
        if show_progress {
            // A progress line that cannot be written is no reason to stop the scan.
            let _ = write!(io::stderr(), "{ERASE_LINE}{}", progress_line(&progress));
        }
    });
    if show_progress {
        let _ = write!(io::stderr(), "{ERASE_LINE}");
    }

    // Ctrl-C can arrive after the scanner last looked at the token.
    let scan = match result {
        Err(ScanError::Cancelled) => return Ok(cancelled()),
        _ if cancel.is_cancelled() => return Ok(cancelled()),
        result => result?,
    };
    let report = scan.report(largest);
    let mut out = BufWriter::new(io::stdout().lock());
    match print(&mut out, &scan, &report).and_then(|()| out.flush()) {
        // The reader has seen enough. What could not be read still has to be said.
        Err(error) if error.kind() == io::ErrorKind::BrokenPipe => {}
        result => result?,
    }
    // Nothing useful is left to do when stderr is gone.
    let _ = summary::write_unreadable(&mut io::stderr().lock(), &report);
    Ok(if report.complete {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(INCOMPLETE)
    })
}

fn cancelled() -> ExitCode {
    let _ = writeln!(io::stderr(), "reclaimfs: the scan was cancelled");
    ExitCode::from(CANCELLED)
}

/// Sums up the entries after the `listed` largest ones. The total of the report cannot be used for
/// this, because it also holds the blocks of the scanned directory itself.
fn rest(scan: &Scan, listed: usize) -> Rest {
    let children = scan.tree.root().largest_children(usize::MAX);
    let cut_off = children.get(listed..).unwrap_or_default();
    Rest {
        count: cut_off.len(),
        allocated_bytes: cut_off.iter().map(|node| node.allocated_bytes()).sum(),
        complete: cut_off.iter().all(|node| node.is_complete()),
    }
}

/// Has no path in it: a long line would wrap, and then it could not be erased.
fn progress_line(progress: &Progress) -> String {
    let share = progress.fraction.map_or_else(String::new, |fraction| {
        // Rounded down, so that 100% means everything.
        format!("{:.0}%, ", (fraction.clamp(0.0, 1.0) * 100.0).floor())
    });
    format!(
        "Scanning: {share}{}, {}",
        summary::counted(progress.entries, "item", "items"),
        iec(progress.allocated_bytes),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn progress_shows_the_share_only_when_it_is_known() {
        let mut progress = Progress {
            entries: 123_456,
            allocated_bytes: 12 * 1024 * 1024 * 1024,
            current_directory: "/data".into(),
            fraction: None,
        };
        assert_eq!(
            progress_line(&progress),
            "Scanning: 123,456 items, 12.0 GiB"
        );
        progress.fraction = Some(0.419);
        assert_eq!(
            progress_line(&progress),
            "Scanning: 41%, 123,456 items, 12.0 GiB",
        );
    }
}
