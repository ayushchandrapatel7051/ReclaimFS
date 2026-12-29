//! What `clean`, `restore` and `purge` share: the preview, the code that the user types to approve it,
//! the run and its report.
//!
//! Nothing runs unless a person at a terminal types the code of what was shown. There is no option and
//! no variable that stands in for that.

use std::io::{self, BufRead, BufWriter, IsTerminal, Write};
use std::process::ExitCode;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread;
use std::time::Duration;

use clap::Args;
use reclaimfs_cleanup::{
    ApprovalError, Approved, Cleaner, CleanupError, CleanupPreview, Preview, PreviewItem,
    RunProgress, RunReport,
};
use reclaimfs_core::detect::{Reclaimable, Restoration};
use reclaimfs_core::scan::CancelToken;
use reclaimfs_core::store::journal::{Action, ItemState};
use signal_hook::SigId;
use signal_hook::consts::{SIGHUP, SIGINT, SIGTERM};

use crate::CliError;
use crate::format::{iec, printable};
use crate::projects::{amount, risk};
use crate::scan::{self, CANCELLED, Stdout};
use crate::summary::counted;

/// Something that was picked was left out, skipped or failed.
const SKIPPED: u8 = 4;
/// Nothing was changed, because it may not be done like this.
pub(crate) const REFUSED: u8 = 5;

pub(crate) const EXIT_CODES: &str = "\
Exit codes:
  0  Everything that was picked is done, or --dry-run has shown it
  1  The command failed
  2  The arguments are not valid
  4  Something that was picked was left out, skipped or failed
  5  Refused, nothing was changed: no terminal, running as root, another cleanup is running,
     or the preview was too old
  130  Not approved, or stopped with Ctrl-C";

/// How often a wait looks for Ctrl-C.
const PAUSE: Duration = Duration::from_millis(50);

/// How far to go.
#[derive(Debug, Args)]
pub(crate) struct Approval {
    /// Only show the preview. Leaves the selected files alone and needs no terminal
    #[arg(long)]
    pub(crate) dry_run: bool,
    /// With --dry-run: print the preview as JSON
    #[arg(long, requires = "dry_run")]
    json: bool,
}

impl Approval {
    /// Whether this would have to ask, and cannot.
    pub(crate) fn needs_missing_terminal(&self) -> bool {
        !(self.dry_run || io::stdin().is_terminal() && io::stdout().is_terminal())
    }
}

/// Ctrl-C, and whether it may still end the process.
pub(crate) struct Interrupt {
    flag: Arc<AtomicBool>,
    ends_at_once: SigId,
}

impl Interrupt {
    pub(crate) fn listen() -> Result<Self, CliError> {
        let (flag, ends_at_once) = scan::listen_for_ctrl_c().map_err(CliError::Signal)?;
        Ok(Self { flag, ends_at_once })
    }

    pub(crate) fn token(&self) -> CancelToken {
        CancelToken::from(Arc::clone(&self.flag))
    }

    /// From here on no signal ends the process in the middle of a step: it only stops before the next
    /// item (S12). That includes a terminal that is closed.
    fn only_stop_between_items(&self) -> Result<(), CliError> {
        signal_hook::low_level::unregister(self.ends_at_once);
        for signal in [SIGINT, SIGTERM, SIGHUP] {
            signal_hook::flag::register(signal, Arc::clone(&self.flag))
                .map_err(CliError::Signal)?;
        }
        Ok(())
    }
}

pub(crate) fn no_terminal() -> ExitCode {
    // Nothing useful is left to do when stderr is gone.
    let _ = writeln!(
        io::stderr(),
        "reclaimfs: this asks before it changes anything, so it needs a terminal. --dry-run shows \
         what would be done without one."
    );
    ExitCode::from(REFUSED)
}

/// Before anything was approved.
pub(crate) fn cancelled() -> ExitCode {
    let _ = writeln!(io::stderr(), "Nothing was changed.");
    ExitCode::from(CANCELLED)
}

/// Shows the preview, asks, runs and reports. `after_preview` adds lines below the preview.
pub(crate) fn offer(
    cleaner: &Cleaner,
    preview: Preview,
    approval: &Approval,
    interrupt: &Interrupt,
    after_preview: impl FnOnce(&mut Stdout) -> io::Result<()>,
) -> Result<ExitCode, CliError> {
    let shown = preview.describe();
    let mut out = BufWriter::new(io::stdout().lock());
    if approval.json {
        serde_json::to_writer_pretty(&mut out, &shown).map_err(io::Error::from)?;
        writeln!(out)?;
        out.flush()?;
        return Ok(ExitCode::SUCCESS);
    }
    // If this cannot be written, nobody has seen it, and nothing is asked.
    write_preview(&mut out, &shown)?;
    after_preview(&mut out)?;
    out.flush()?;
    if approval.dry_run {
        return Ok(ExitCode::SUCCESS);
    }
    let left_out = !shown.left_out.is_empty();
    if shown.items.is_empty() {
        writeln!(out, "Nothing was changed.")?;
        out.flush()?;
        return Ok(if left_out {
            ExitCode::from(SKIPPED)
        } else {
            ExitCode::SUCCESS
        });
    }

    write!(out, "\n{} ", question(&shown))?;
    out.flush()?;
    // Not held while waiting, so that the run can report.
    drop(out);
    let Some(typed) = read_line(|| io::stdin().lock(), &interrupt.token()) else {
        // The prompt is still waiting on its line.
        let _ = writeln!(io::stdout());
        return Ok(cancelled());
    };
    let approved = match preview.approve(&typed) {
        Ok(approved) => approved,
        Err(error @ ApprovalError::Expired) => {
            let _ = writeln!(io::stderr(), "reclaimfs: {error}. Nothing was changed.");
            return Ok(ExitCode::from(REFUSED));
        }
        Err(_) => return Ok(cancelled()),
    };

    let report = run(cleaner, approved, interrupt)?;
    let done = report
        .items
        .iter()
        .all(|item| item.state == ItemState::Done);
    // What is done is done, whether anybody can still read it or not.
    let mut out = BufWriter::new(io::stdout().lock());
    let _ = write_report(&mut out, &report, &shown).and_then(|()| out.flush());
    Ok(if interrupt.token().is_cancelled() {
        ExitCode::from(CANCELLED)
    } else if done && !left_out && report.stopped.is_none() {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(SKIPPED)
    })
}

/// The line that the user types. `None` at the end of the input, and if Ctrl-C was pressed.
fn read_line<R: BufRead>(
    open: impl FnOnce() -> R + Send + 'static,
    cancel: &CancelToken,
) -> Option<String> {
    let (sender, receiver) = mpsc::channel();
    // A read cannot be interrupted, so it gets a thread that is left behind on Ctrl-C.
    thread::spawn(move || {
        let mut line = String::new();
        // The stdin lock must be acquired on the thread that reads the line.
        let read = open().read_line(&mut line).map(|_| line);
        let _ = sender.send(read);
    });
    loop {
        if cancel.is_cancelled() {
            return None;
        }
        match receiver.recv_timeout(PAUSE) {
            // Only a whole line counts. Ctrl-D leaves it without an end.
            Ok(Ok(line)) => return line.strip_suffix('\n').map(|line| line.trim().to_owned()),
            Ok(Err(_)) | Err(RecvTimeoutError::Disconnected) => return None,
            Err(RecvTimeoutError::Timeout) => {}
        }
    }
}

fn run(
    cleaner: &Cleaner,
    approved: Approved,
    interrupt: &Interrupt,
) -> Result<RunReport, CliError> {
    interrupt.only_stop_between_items()?;
    let cancel = interrupt.token();
    // A Ctrl-C that came with the code means that nothing should start.
    if cancel.is_cancelled() {
        return Err(CleanupError::Cancelled.into());
    }
    let over = AtomicBool::new(false);
    scan::show_status("Checking everything again…");
    let report = thread::scope(|scope| {
        // Said at once, not only when the current step is over.
        scope.spawn(|| {
            while !over.load(Ordering::Relaxed) {
                if cancel.is_cancelled() {
                    scan::show_status("");
                    let _ = writeln!(io::stderr(), "Stopping after this item…");
                    return;
                }
                thread::sleep(PAUSE);
            }
        });
        let _ends_it = SetOnDrop(&over);
        cleaner.run(approved, &cancel, |progress| {
            scan::show_status(&progress_line(&progress));
        })
    });
    scan::show_status("");
    Ok(report?)
}

/// Also sets it if the run panics. The scope waits for its thread, so the process would hang otherwise.
struct SetOnDrop<'a>(&'a AtomicBool);

impl Drop for SetOnDrop<'_> {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

/// Has no path in it, like the line of the scan.
fn progress_line(progress: &RunProgress) -> String {
    if progress.done == progress.total {
        String::new()
    } else {
        format!("Working on {} of {}", progress.done + 1, progress.total)
    }
}

/// `3 folders`, `1 file`, or `4 items` if there are both. Only a duplicate is a file.
fn how_many(files: impl Iterator<Item = bool>) -> String {
    let (mut all, mut of_them_files) = (0_u64, 0_u64);
    for is_file in files {
        all += 1;
        of_them_files += u64::from(is_file);
    }
    if of_them_files == 0 {
        counted(all, "folder", "folders")
    } else if of_them_files == all {
        counted(all, "file", "files")
    } else {
        counted(all, "item", "items")
    }
}

fn count_of(preview: &CleanupPreview) -> String {
    how_many(preview.items.iter().map(|item| item.stays.is_some()))
}

fn question(preview: &CleanupPreview) -> String {
    let code = &preview.code;
    let count = count_of(preview);
    match preview.action {
        Action::Trash => format!("Type {code} to move {count} to the trash:"),
        Action::Restore => format!("Type {code} to put {count} back:"),
        Action::Purge => {
            format!("This cannot be undone. Type {code} to remove {count} for good:")
        }
    }
}

/// Every item with all that is known about it, then what stays, then the numbers. All items are listed,
/// because the user approves all of them.
fn write_preview(out: &mut impl Write, preview: &CleanupPreview) -> io::Result<()> {
    let action = preview.action;
    if preview.items.is_empty() {
        writeln!(
            out,
            "{}",
            match action {
                Action::Trash => "There is nothing to move to the trash.",
                Action::Restore => "There is nothing to put back.",
                Action::Purge => "There is nothing to remove.",
            }
        )?;
    } else {
        let what_happens = match action {
            Action::Trash => "to move to the trash",
            Action::Restore => "to put back",
            Action::Purge => "to remove for good",
        };
        writeln!(out, "{} {what_happens}:", count_of(preview))?;
        for item in &preview.items {
            writeln!(out)?;
            write_item(out, action, item)?;
        }
    }
    if !preview.left_out.is_empty() {
        writeln!(out, "\nLeft out, these stay:")?;
        for left in &preview.left_out {
            writeln!(
                out,
                "\n{}  ({})",
                printable(left.path.as_os_str()),
                iec(left.allocated_bytes)
            )?;
            for reason in &left.reasons {
                writeln!(out, "  {}", printable(reason.as_ref()))?;
            }
        }
    }
    if preview.items.is_empty() {
        return writeln!(out);
    }
    writeln!(out)?;
    match action {
        Action::Trash => {
            writeln!(
                out,
                "Freed now: {}. Moving to the trash frees nothing.",
                amount(preview.freed_now)
            )?;
            writeln!(
                out,
                "Freed after emptying the trash: {}",
                amount(preview.freed_after_emptying)
            )?;
            write_up_to(out, preview.freed_after_emptying)?;
            writeln!(
                out,
                "Only your own programs can be checked for whether they use one of these."
            )
        }
        Action::Purge => {
            writeln!(out, "Freed now: {}", amount(preview.freed_now))?;
            write_up_to(out, preview.freed_now)
        }
        Action::Restore => writeln!(out, "Putting things back frees nothing."),
    }
}

/// Why there is only an upper limit.
fn write_up_to(out: &mut impl Write, amount: Reclaimable) -> io::Result<()> {
    if !matches!(amount, Reclaimable::AtMost(_)) {
        return Ok(());
    }
    writeln!(
        out,
        "This filesystem can compress files and let them share disk space, so less may come back."
    )
}

fn write_item(out: &mut impl Write, action: Action, item: &PreviewItem) -> io::Result<()> {
    let text = |text: &str| printable(text.as_ref());
    match item.item {
        Some(id) => writeln!(out, "{}  {}", id.0, printable(item.path.as_os_str()))?,
        None => writeln!(out, "{}", printable(item.path.as_os_str()))?,
    }
    let frees = match (action, item.reclaimable) {
        (Action::Restore, _) => String::new(),
        (_, Reclaimable::Unknown) => ", how much it frees is unknown".to_owned(),
        (_, frees) => format!(", frees {}", amount(frees)),
    };
    writeln!(
        out,
        "  {}, {} on disk{frees}",
        text(&item.what),
        iec(item.allocated_bytes)
    )?;
    // Only what is about to leave its place was judged.
    if action == Action::Trash {
        writeln!(out, "  Risk: {}", risk(item.risk))?;
    }
    for reason in &item.reasons {
        writeln!(out, "  Look first: {}", text(reason))?;
    }
    for evidence in &item.evidence {
        writeln!(out, "  Known by: {}", text(evidence))?;
    }
    if let Some(stays) = &item.stays {
        writeln!(
            out,
            "  The copy that stays: {}",
            printable(stays.as_os_str())
        )?;
    } else if action != Action::Restore {
        writeln!(
            out,
            "  To get it back: {}",
            bring_back(&item.restoration, action)
        )?;
    }
    if let Some(goes_to) = &item.goes_to {
        writeln!(out, "  Goes to: {}", printable(goes_to.as_os_str()))?;
    }
    Ok(())
}

/// What brings an item back once it is gone for good.
fn bring_back(restoration: &Restoration, action: Action) -> String {
    let downloads = restoration.downloads;
    match &restoration.command {
        Some(command) => format!(
            "run {}{}",
            printable(command.as_ref()),
            if downloads { " (downloads)" } else { "" }
        ),
        None if downloads => "its tool downloads it again when it needs it".to_owned(),
        // The journal does not keep this, so say nothing about it.
        None if action == Action::Purge => "no command is kept for this".to_owned(),
        None => "no command is known for this".to_owned(),
    }
}

fn write_report(
    out: &mut impl Write,
    report: &RunReport,
    preview: &CleanupPreview,
) -> io::Result<()> {
    let action = report.action;
    let is_file = |path| {
        let mut shown = preview.items.iter();
        shown.any(|item| item.path == path && item.stays.is_some())
    };
    let done: Vec<_> = report
        .items
        .iter()
        .filter(|item| item.state == ItemState::Done)
        .collect();
    let count = how_many(done.iter().map(|item| is_file(item.path.clone())));
    if done.is_empty() {
        writeln!(
            out,
            "{}",
            match action {
                Action::Trash => "Nothing was moved to the trash.",
                Action::Restore => "Nothing was put back.",
                Action::Purge => "Nothing was removed completely.",
            }
        )?;
    } else {
        match action {
            Action::Trash => writeln!(out, "Moved {count} to the trash:")?,
            Action::Restore => writeln!(out, "Put {count} back:")?,
            Action::Purge => writeln!(out, "Removed {count} for good:")?,
        }
        for item in &done {
            // The number of a move is what `restore` and `purge` take.
            if action == Action::Trash {
                writeln!(
                    out,
                    "  {}  {}",
                    item.item.0,
                    printable(item.path.as_os_str())
                )?;
            } else {
                writeln!(out, "  {}", printable(item.path.as_os_str()))?;
            }
        }
    }
    for item in &report.items {
        let label = match item.state {
            ItemState::Done => continue,
            ItemState::Skipped => "Skipped",
            ItemState::Failed => "Failed",
            ItemState::Lost => "Lost",
            ItemState::Approved | ItemState::Started => "Not finished",
        };
        writeln!(out, "{label}: {}", printable(item.path.as_os_str()))?;
        if let Some(detail) = &item.detail {
            writeln!(out, "  {}", printable(detail.as_ref()))?;
        }
    }
    if let Some(stopped) = &report.stopped {
        writeln!(out, "It stopped early. {}", printable(stopped.as_ref()))?;
    }
    match action {
        Action::Trash if !done.is_empty() => writeln!(
            out,
            "Nothing is free yet. reclaimfs history lists what is in the trash, reclaimfs restore ID \
             puts it back, and reclaimfs purge ID removes it for good."
        ),
        Action::Purge => write_freed(out, report),
        _ => Ok(()),
    }
}

/// What a purge should have freed, and what the filesystem says.
fn write_freed(out: &mut impl Write, report: &RunReport) -> io::Result<()> {
    let measured = report
        .measured_bytes
        .map_or_else(|| "unknown".to_owned(), iec);
    writeln!(
        out,
        "Expected to be freed: {}. Free space has grown by: {measured}.",
        amount(report.expected)
    )?;
    let expected = report.expected.certain_bytes();
    if let (Some(expected), Some(measured)) = (expected, report.measured_bytes)
        && measured < expected
    {
        writeln!(
            out,
            "Less can come back if a file is still open, or a snapshot or another copy shares its space."
        )?;
    }
    Ok(())
}

#[cfg(test)]
mod tests;
