//! The `scan` command, and how every command that scans does it: leaves out what the settings say,
//! shows that the scan is running, stops on Ctrl-C, remembers the finished scan and reports what
//! could not be read.

use std::io::{self, BufWriter, IsTerminal, StdoutLock, Write};
use std::num::NonZeroUsize;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::{SystemTime, UNIX_EPOCH};

use clap::Args;
use reclaimfs_core::scan::{self, CancelToken, Progress, Scan, ScanError, ScanOptions, ScanReport};
use reclaimfs_core::settings::{Settings, SettingsError, SettingsFile};
use signal_hook::SigId;
use signal_hook::consts::SIGINT;

use crate::format::iec;
use crate::summary::{self, Rest};
use crate::{CliError, EXIT_CODES, snapshots};

/// Exit code of a scan that finished but could not read everything.
const INCOMPLETE: u8 = 3;
/// Exit code of a cancelled scan, the one shells report for Ctrl-C.
pub(crate) const CANCELLED: u8 = 130;
/// Returns to the start of the line and erases it.
const ERASE_LINE: &str = "\r\x1b[K";

/// Where the result is written.
pub(crate) type Stdout = BufWriter<StdoutLock<'static>>;

/// What to scan and how.
#[derive(Debug, Args)]
pub(crate) struct Target {
    /// The directory to measure
    pub(crate) path: PathBuf,
    /// Threads that read directories, 1 to 256 [default: chosen by the disk type]
    #[arg(long, value_name = "N", value_parser = clap::value_parser!(u16).range(1..=256))]
    threads: Option<u16>,
    /// Do not remember this scan for later comparisons
    #[arg(long)]
    pub(crate) no_snapshot: bool,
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
    let nothing_more = |_: &Scan, _: &Settings, _: &CancelToken| Ok(Some(()));
    let print = |out: &mut Stdout, scan: &Scan, report: &ScanReport, ()| {
        if args.json {
            serde_json::to_writer_pretty(&mut *out, report)?;
            writeln!(out)
        } else {
            let rest = (args.top > 0).then(|| rest(scan, report.largest.len()));
            summary::write(out, report, rest)
        }
    };
    let say_change = !args.json;
    run_and_print(
        &args.target,
        args.top,
        args.json,
        say_change,
        nothing_more,
        print,
    )
}

/// Scans the target, without what the settings leave out, and lets `print` write the result to
/// stdout. `print` gets a report with the `largest` biggest entries, and what `examine` made of the
/// scan. `examine` returns `None` if it was cancelled. Unless the output is JSON, a line after it
/// says that something was left out. What could not be read goes to stderr and decides the exit
/// code.
///
/// The finished scan is remembered for later comparisons, after the output, so that nobody waits
/// for it. With `say_change` a last line then says how the size differs from the scan before.
pub(crate) fn run_and_print<T>(
    target: &Target,
    largest: usize,
    json: bool,
    say_change: bool,
    examine: impl FnOnce(&Scan, &Settings, &CancelToken) -> Result<Option<T>, CliError>,
    print: impl FnOnce(&mut Stdout, &Scan, &ScanReport, T) -> io::Result<()>,
) -> Result<ExitCode, CliError> {
    // Before anything else: the user relies on what is in the file.
    let (settings, settings_file) = load_settings()?;
    let (interrupted, _) = listen_for_ctrl_c().map_err(CliError::Signal)?;
    let cancel = CancelToken::from(interrupted);

    let Some(scan) = scan_target(target, &settings, &cancel)? else {
        return Ok(cancelled());
    };
    let taken_at = now();
    let Some(examined) = examine(&scan, &settings, &cancel)? else {
        return Ok(cancelled());
    };
    let report = scan.report(largest);
    let mut out = BufWriter::new(io::stdout().lock());
    let written = print(&mut out, &scan, &report, examined)
        .and_then(|()| match &settings_file {
            Some(file) if !json => summary::write_left_out(&mut out, report.excluded_count, file),
            _ => Ok(()),
        })
        .and_then(|()| out.flush());
    // Also if the output could not be written: the scan is finished all the same.
    let remembered = (settings.saves_snapshots() && !target.no_snapshot)
        .then(|| snapshots::remember(&scan, taken_at))
        .flatten();
    let written = written.and_then(|()| {
        let line = remembered
            .filter(|_| say_change)
            .and_then(|(store, id)| snapshots::change_line(&store, id));
        match line {
            Some(line) => writeln!(out, "{line}").and_then(|()| out.flush()),
            None => Ok(()),
        }
    });
    match written {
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

/// Makes the first Ctrl-C set the flag, and the second one end the process at once, until the
/// returned action is unregistered.
pub(crate) fn listen_for_ctrl_c() -> io::Result<(Arc<AtomicBool>, SigId)> {
    let interrupted = Arc::new(AtomicBool::new(false));
    // The order matters: the first Ctrl-C finds the flag unset and only sets it. A second one finds
    // it set and ends the process.
    let ends_at_once =
        signal_hook::flag::register_conditional_default(SIGINT, Arc::clone(&interrupted))?;
    signal_hook::flag::register(SIGINT, Arc::clone(&interrupted))?;
    Ok((interrupted, ends_at_once))
}

/// Scans the target, without what the settings leave out, and shows how far it is. `None` if it was
/// cancelled.
pub(crate) fn scan_target(
    target: &Target,
    settings: &Settings,
    cancel: &CancelToken,
) -> Result<Option<Scan>, ScanError> {
    let options = ScanOptions {
        threads: target.threads.and_then(|n| NonZeroUsize::new(n.into())),
        ..settings.scan_options()
    };
    let result = scan::scan(&target.path, &options, cancel, |progress| {
        show_status(&progress_line(&progress));
    });
    show_status("");

    // Ctrl-C can arrive after the scanner last looked at the token.
    match result {
        Err(ScanError::Cancelled) => Ok(None),
        _ if cancel.is_cancelled() => Ok(None),
        result => result.map(Some),
    }
}

/// The settings of the user, and the file that they come from. Without a home directory there are
/// none.
pub(crate) fn load_settings() -> Result<(Settings, Option<PathBuf>), SettingsError> {
    match SettingsFile::of_current_user() {
        Ok(file) => Ok((file.load()?, Some(file.path().to_path_buf()))),
        Err(SettingsError::NoHome) => Ok((Settings::default(), None)),
        Err(error) => Err(error),
    }
}

/// The present, in Unix seconds.
pub(crate) fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs().cast_signed())
}

/// Runs `work` and shows `message` meanwhile, if stderr is a terminal.
pub(crate) fn with_status<T>(message: &str, work: impl FnOnce() -> T) -> T {
    show_status(message);
    let result = work();
    show_status("");
    result
}

/// Puts `message` in place of the status line, if stderr is a terminal. An empty one removes it.
pub(crate) fn show_status(message: &str) {
    if io::stderr().is_terminal() {
        // A status line that cannot be written is no reason to stop.
        let _ = write!(io::stderr(), "{ERASE_LINE}{message}");
    }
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
