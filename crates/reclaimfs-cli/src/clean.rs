//! The `clean` command: scans a folder, picks what to remove, and hands it to the approval.

use std::fs;
use std::io::{self, Write};
use std::path::{self, Path, PathBuf};
use std::process::ExitCode;

use clap::Args;
use reclaimfs_cleanup::Cleaner;
use reclaimfs_core::detect::{Analysis, AnalysisOptions, Places, analyse};
use reclaimfs_core::duplicates::{self, Duplicates, SMALLEST_LIMIT, SearchError, SearchOptions};
use reclaimfs_core::plan::{self, Choice};
use reclaimfs_core::scan::{CancelToken, Scan};
use reclaimfs_core::tree::{Kind, NodeRef};

use crate::approve::{self, Approval, Interrupt};
use crate::scan::{self, Target, now};
use crate::snapshots::{self, open_store};
use crate::{CliError, summary, with_causes};

#[derive(Debug, Args)]
#[command(after_help = approve::EXIT_CODES)]
pub(crate) struct CleanArgs {
    #[command(flatten)]
    target: Target,
    /// Remove only this: a folder that `reclaimfs projects` lists. Can be repeated
    #[arg(long = "item", value_name = "PATH")]
    items: Vec<PathBuf>,
    /// Remove this extra copy of a file. Another file with the same content stays. Can be repeated
    #[arg(long = "copy", value_name = "FILE")]
    copies: Vec<PathBuf>,
    #[command(flatten)]
    approval: Approval,
}

pub(crate) fn run(args: &CleanArgs) -> Result<ExitCode, CliError> {
    // Before the scan, so that nobody waits for a refusal.
    if args.approval.needs_missing_terminal() {
        return Ok(approve::no_terminal());
    }
    let cleaner = Cleaner::of_current_user()?;
    let (settings, settings_file) = scan::load_settings()?;
    let interrupt = Interrupt::listen()?;
    let cancel = interrupt.token();

    let Some(scan) = scan::scan_target(&args.target, &settings, &cancel)? else {
        return Ok(approve::cancelled());
    };
    let taken_at = now();
    let options = AnalysisOptions {
        places: Places::current(),
        keep: settings.kept_folders(),
        now: taken_at,
    };
    let analysis = scan::with_status("Looking for projects…", || {
        analyse(&scan, &options, &cancel)
    });
    let Ok(analysis) = analysis else {
        return Ok(approve::cancelled());
    };

    // The paths first: a wrong one must not cost a search for duplicates.
    let mut choices = if args.items.is_empty() && args.copies.is_empty() {
        plan::low_risk(&analysis)
    } else {
        findings(&scan, &analysis, &args.items)?
    };
    let copies = copies(&scan, &args.copies)?;
    let duplicates = match copies.iter().map(|copy| copy.apparent_bytes()).min() {
        None => None,
        Some(smallest) => {
            let Some(found) = search(&scan, &analysis, smallest, &cancel, args.approval.dry_run)?
            else {
                return Ok(approve::cancelled());
            };
            Some(found)
        }
    };
    choices.extend(copies.iter().map(|copy| Choice::Copy(copy.id())));
    let nothing_picked = choices.is_empty();

    let plan = plan::propose(&scan, &analysis, duplicates.as_ref(), &choices, &options);
    let preview = cleaner.preview(plan, &cancel)?;

    let report = scan.report(0);
    // Nothing useful is left to do when stderr is gone.
    let _ = summary::write_unreadable(&mut io::stderr().lock(), &report);
    let after_preview = |out: &mut scan::Stdout| {
        if nothing_picked {
            writeln!(
                out,
                "Nothing of low risk was found. reclaimfs projects lists what else there is, and \
                 --item takes one of those."
            )?;
        }
        if !report.complete {
            writeln!(
                out,
                "Not everything could be read, so there can be more than what is listed."
            )?;
        }
        if let Some(file) = &settings_file {
            summary::write_left_out(out, report.excluded_count, file)?;
        }
        out.flush()?;
        if !args.approval.dry_run && settings.saves_snapshots() && !args.target.no_snapshot {
            snapshots::remember(&scan, taken_at);
        }
        Ok(())
    };
    approve::offer(&cleaner, preview, &args.approval, &interrupt, after_preview)
}

/// The entry of the scan that a path typed by the user means. A symlink in the last part is not
/// followed: it is the link that was named, not what it leads to.
fn look_up<'a>(scan: &'a Scan, typed: &Path) -> Result<NodeRef<'a>, CliError> {
    let resolve = || -> io::Result<PathBuf> {
        let absolute = path::absolute(typed)?;
        match (absolute.parent(), absolute.file_name()) {
            (Some(parent), Some(name)) => Ok(fs::canonicalize(parent)?.join(name)),
            _ => fs::canonicalize(&absolute),
        }
    };
    let resolved = resolve().map_err(|error| CliError::Lookup(typed.to_owned(), error))?;
    scan.tree
        .find(&resolved)
        .ok_or_else(|| CliError::NotInScan {
            path: resolved,
            folder: scan.tree.root().path(),
        })
}

fn findings(scan: &Scan, analysis: &Analysis, typed: &[PathBuf]) -> Result<Vec<Choice>, CliError> {
    typed
        .iter()
        .map(|typed| {
            let node = look_up(scan, typed)?;
            if analysis
                .findings
                .iter()
                .any(|finding| finding.id == node.id())
            {
                Ok(Choice::Finding(node.id()))
            } else {
                Err(CliError::NotAFinding {
                    path: node.path(),
                    folder: scan.tree.root().path(),
                })
            }
        })
        .collect()
}

fn copies<'a>(scan: &'a Scan, typed: &[PathBuf]) -> Result<Vec<NodeRef<'a>>, CliError> {
    typed
        .iter()
        .map(|typed| {
            let node = look_up(scan, typed)?;
            if node.kind() != Kind::File {
                Err(CliError::NotAFile(node.path()))
            } else if node.apparent_bytes() < SMALLEST_LIMIT {
                Err(CliError::TooSmall(node.path()))
            } else {
                Ok(node)
            }
        })
        .collect()
}

/// Searches for duplicates of files of at least `min_bytes`. `None` if it was cancelled.
fn search(
    scan: &Scan,
    analysis: &Analysis,
    min_bytes: u64,
    cancel: &CancelToken,
    dry_run: bool,
) -> Result<Option<Duplicates>, CliError> {
    let options = SearchOptions {
        min_bytes,
        threads: None,
        now: now(),
    };
    let mut store = if dry_run {
        None
    } else {
        open_store()
            .inspect_err(|error| crate::duplicates::warn_about_store(&with_causes(error)))
            .ok()
    };
    let found = duplicates::find(
        scan,
        &analysis.managed,
        &options,
        store.as_mut(),
        cancel,
        |progress| scan::show_status(&crate::duplicates::progress_line(&progress)),
    );
    scan::show_status("");
    match found {
        Err(SearchError::Cancelled) => Ok(None),
        found => Ok(Some(found?)),
    }
}
