//! The `history`, `restore` and `purge` commands: what was cleaned up, and what to do with it now.

use std::io::{self, BufWriter, Write};
use std::process::ExitCode;

use clap::Args;
use reclaimfs_cleanup::{Cleaner, CleanupError, CleanupHistory, Preview, Whereabouts};
use reclaimfs_core::store::journal::ItemId;

use crate::CliError;
use crate::approve::{self, Approval, Interrupt};
use crate::format::{date, iec, printable, write_columns};

#[derive(Debug, Args)]
pub(crate) struct HistoryArgs {
    /// Print JSON with exact byte counts instead of a table
    #[arg(long)]
    json: bool,
}

#[derive(Debug, Args)]
#[command(after_help = approve::EXIT_CODES)]
pub(crate) struct RestoreArgs {
    /// Numbers from `reclaimfs history`
    #[arg(value_name = "ID", required = true)]
    ids: Vec<i64>,
    /// If something else is at the old place, put it next to that under a free name
    #[arg(long)]
    beside: bool,
    /// Create the folders around the old place again if they are gone
    #[arg(long)]
    create_folders: bool,
    #[command(flatten)]
    approval: Approval,
}

#[derive(Debug, Args)]
#[command(after_help = approve::EXIT_CODES)]
pub(crate) struct PurgeArgs {
    /// Numbers from `reclaimfs history`
    #[arg(
        value_name = "ID",
        required_unless_present = "all",
        conflicts_with = "all"
    )]
    ids: Vec<i64>,
    /// Everything that `ReclaimFS` has in the trash. What others put there stays
    #[arg(long)]
    all: bool,
    #[command(flatten)]
    approval: Approval,
}

pub(crate) fn list(args: &HistoryArgs) -> Result<(), CliError> {
    let cleaner = Cleaner::of_current_user()?;
    let history = read(&cleaner)?;
    let mut out = BufWriter::new(io::stdout().lock());
    if args.json {
        serde_json::to_writer_pretty(&mut out, &history).map_err(io::Error::from)?;
        writeln!(out)?;
    } else {
        write_table(&mut out, &history)?;
    }
    out.flush()?;
    Ok(())
}

/// The history, after what an interrupted cleanup left open has been looked into.
fn read(cleaner: &Cleaner) -> Result<CleanupHistory, CliError> {
    match cleaner.recover() {
        // While another cleanup runs, nothing is left over. And without the folder of the database
        // there is no journal yet.
        Ok(_) | Err(CleanupError::Busy | CleanupError::Lock(_)) => {}
        Err(error) => return Err(error.into()),
    }
    Ok(cleaner.history()?)
}

fn write_table(out: &mut impl Write, history: &CleanupHistory) -> io::Result<()> {
    if history.items.is_empty() {
        return writeln!(out, "Nothing was cleaned up yet.");
    }
    let rows: Vec<_> = history
        .items
        .iter()
        .map(|item| {
            [
                item.item.0.to_string(),
                date(item.at),
                iec(item.allocated_bytes),
                whereabouts(item.whereabouts).to_owned(),
                printable(item.path.as_os_str()),
            ]
        })
        .collect();
    write_columns(out, ["ID", "DATE", "SIZE", "NOW", "PATH"], &rows)?;
    // These need a word about what happened.
    for item in &history.items {
        if matches!(
            item.whereabouts,
            Whereabouts::Lost
                | Whereabouts::PartlyPurged
                | Whereabouts::Elsewhere
                | Whereabouts::InTrash
        ) && let Some(detail) = &item.detail
        {
            writeln!(out, "{}: {}", item.item.0, printable(detail.as_ref()))?;
        }
    }
    if !in_the_trash(history).is_empty() {
        writeln!(
            out,
            "\n{} is still in the trash. reclaimfs restore ID puts it back, reclaimfs purge ID \
             removes it for good.",
            iec(history.in_trash_bytes)
        )?;
    }
    Ok(())
}

fn whereabouts(whereabouts: Whereabouts) -> &'static str {
    match whereabouts {
        Whereabouts::InTrash => "in the trash",
        Whereabouts::Gone => "gone from the trash",
        Whereabouts::Restored => "put back",
        Whereabouts::Purged => "removed",
        Whereabouts::PartlyPurged => "partly removed",
        Whereabouts::Unreachable => "not mounted",
        Whereabouts::Elsewhere => "on another computer",
        Whereabouts::NotMoved => "not moved",
        Whereabouts::Lost => "lost",
    }
}

pub(crate) fn restore(args: &RestoreArgs) -> Result<ExitCode, CliError> {
    on_items(
        &args.approval,
        |history| known(history, &args.ids),
        |cleaner, ids| cleaner.preview_restore(ids, args.beside, args.create_folders),
    )
}

pub(crate) fn purge(args: &PurgeArgs) -> Result<ExitCode, CliError> {
    on_items(
        &args.approval,
        |history| {
            if args.all {
                Ok(in_the_trash(history))
            } else {
                known(history, &args.ids)
            }
        },
        Cleaner::preview_purge,
    )
}

/// What `restore` and `purge` have in common.
fn on_items(
    approval: &Approval,
    pick: impl FnOnce(&CleanupHistory) -> Result<Vec<ItemId>, CliError>,
    preview: impl FnOnce(&Cleaner, &[ItemId]) -> Result<Preview, CleanupError>,
) -> Result<ExitCode, CliError> {
    if approval.needs_missing_terminal() {
        return Ok(approve::no_terminal());
    }
    let cleaner = Cleaner::of_current_user()?;
    let ids = pick(&read(&cleaner)?)?;
    let preview = preview(&cleaner, &ids)?;
    // Only now, so that Ctrl-C ends the process at once while the items are looked at.
    let interrupt = Interrupt::listen()?;
    approve::offer(&cleaner, preview, approval, &interrupt, |_| Ok(()))
}

/// The items that were named, each once. A number that the history does not have is an error: the
/// cleanup would pass over it without a word.
fn known(history: &CleanupHistory, typed: &[i64]) -> Result<Vec<ItemId>, CliError> {
    let mut ids = Vec::new();
    for &number in typed {
        let id = ItemId(number);
        if !history.items.iter().any(|item| item.item == id) {
            return Err(CliError::UnknownItem(number));
        }
        if !ids.contains(&id) {
            ids.push(id);
        }
    }
    Ok(ids)
}

fn in_the_trash(history: &CleanupHistory) -> Vec<ItemId> {
    history
        .items
        .iter()
        .filter(|item| {
            matches!(
                item.whereabouts,
                Whereabouts::InTrash | Whereabouts::PartlyPurged
            )
        })
        .map(|item| item.item)
        .collect()
}
