//! Command line interface for `ReclaimFS`.

mod approve;
mod clean;
mod compare;
mod duplicates;
mod format;
mod history;
mod large;
mod projects;
mod scan;
mod shipped;
mod size;
mod snapshots;
mod summary;
mod table;

use std::ffi::OsStr;
use std::io::{self, BufWriter, Write};
use std::path::PathBuf;
use std::process::ExitCode;

use clap::{CommandFactory, Parser, Subcommand};
use reclaimfs_cleanup::CleanupError;
use reclaimfs_core::duplicates::{SMALLEST_LIMIT, SearchError};
use reclaimfs_core::scan::ScanError;
use reclaimfs_core::settings::SettingsError;
use reclaimfs_core::snapshots::{Difference, SnapshotError, SnapshotId};
use reclaimfs_core::store::{Store, StoreError};
use reclaimfs_core::volumes::{self, VolumeError};
use thiserror::Error;
use tracing::Level;

const EXIT_CODES: &str = "\
Exit codes:
  0  Success
  1  The command failed
  2  The arguments are not valid
  3  The scan finished, but some directories could not be read
  130  The scan was cancelled with Ctrl-C";

/// The same for all commands together.
const ALL_EXIT_CODES: &str = "\
Exit codes:
  0  Success
  1  The command failed
  2  The arguments are not valid
  3  The scan finished, but some directories could not be read
  4  clean, restore, purge: something that was picked was left out, skipped or failed
  5  clean, restore, purge: refused, nothing was changed
  130  The scan was cancelled with Ctrl-C, or nothing was approved";

/// Understand where your storage goes, and get some of it back
///
/// Only clean, restore and purge change your files. They show everything first and ask you to type
/// a code. clean moves things to the trash, restore puts them back, and purge removes them from the
/// trash for good. All other commands only read your files.
///
/// `ReclaimFS` remembers the names of folders and large files, sizes and dates to show what grew.
/// It never saves contents. clean --dry-run and --no-snapshot leave the scan out of history.
/// Set `snapshots = false` in the settings file to leave out all scans.
///
/// If a folder reclaimfs-data lies next to the program, the settings and what is remembered are kept
/// in it.
#[derive(Debug, Parser)]
#[command(name = "reclaimfs", version, arg_required_else_help = true, after_help = ALL_EXIT_CODES)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// List mounted volumes and how full they are
    Volumes {
        /// Print JSON with exact byte counts instead of a table
        #[arg(long)]
        json: bool,
    },
    /// Measure a directory and list what uses the most space in it
    Scan(scan::ScanArgs),
    /// List the largest files below a directory, wherever they are
    Large(large::LargeArgs),
    /// Find files with the same content. Nothing is changed
    ///
    /// Lists the files below a directory that have exactly the same content, and how much would come
    /// back if only one file of each group stayed. Several names of one file (hard links) are not
    /// copies of each other. Folders that belong to programs, such as installed packages, build
    /// output and hidden folders, are left out. Nothing is removed.
    Duplicates(duplicates::DuplicatesArgs),
    /// Find projects, their packages and build output, caches and tools. Nothing is changed
    ///
    /// Looks below a directory for projects, the packages installed for them and what building them
    /// left behind, for the caches of developer tools and for installed compilers and SDKs. Says how
    /// much removing each would free and what speaks against it. Nothing is changed.
    Projects(projects::ProjectsArgs),
    /// Move packages, build output, caches or extra copies to the trash. Asks first
    ///
    /// Scans a folder, shows everything that would be moved to the trash, and asks you to type a
    /// code before anything happens. Without --item and --copy it takes everything of low risk.
    /// Moving to the trash frees no disk space until you remove it from there.
    Clean(clean::CleanArgs),
    /// List what was cleaned up, and where it is now
    History(history::HistoryArgs),
    /// Put things back from the trash. Asks first
    Restore(history::RestoreArgs),
    /// Remove things from the trash for good, which cannot be undone. Asks first
    ///
    /// Only what was moved to the trash from here can be removed. This is what frees the disk space.
    Purge(history::PurgeArgs),
    /// List earlier scans, and keep or forget them
    Snapshots(snapshots::SnapshotsArgs),
    /// Show what has changed between two scans of a folder
    Compare(compare::CompareArgs),
    /// Print the completions for a shell, for those who build reclaimfs themselves
    ///
    /// The packages install them already.
    Completions {
        #[arg(value_name = "SHELL")]
        shell: shipped::CompletionShell,
    },
    /// Print the man page. The script that builds the packages calls this
    #[command(hide = true)]
    Man,
}

#[derive(Debug, Error)]
enum CliError {
    #[error("could not list the volumes")]
    Volumes(#[from] VolumeError),
    #[error(transparent)]
    Scan(#[from] ScanError),
    #[error(transparent)]
    Settings(#[from] SettingsError),
    #[error(transparent)]
    Search(#[from] SearchError),
    #[error(transparent)]
    Store(#[from] StoreError),
    #[error("there is no earlier scan {0}. reclaimfs snapshots lists them")]
    UnknownScan(SnapshotId),
    #[error("scans {0} and {1} cannot be compared: {2}")]
    NotComparable(SnapshotId, SnapshotId, Difference),
    #[error("scan {0} cannot be compared with itself")]
    SameScan(SnapshotId),
    #[error("there is no other scan of this folder to compare {0} with yet")]
    OnlyScan(SnapshotId),
    #[error(
        "scan {0} is the newest of its folder. Name an earlier one too: reclaimfs compare {1} {0}"
    )]
    NewestScan(SnapshotId, SnapshotId),
    #[error(transparent)]
    Snapshot(SnapshotError),
    #[error(transparent)]
    Cleanup(#[from] CleanupError),
    #[error("{} was not found in {}", .path.display(), .folder.display())]
    NotInScan { path: PathBuf, folder: PathBuf },
    #[error("could not look up {}", .0.display())]
    Lookup(PathBuf, #[source] io::Error),
    #[error(
        "{} is not something that can be cleaned up. reclaimfs projects {} lists what can: packages, \
         build output, caches and tools",
        .path.display(),
        .folder.display()
    )]
    NotAFinding { path: PathBuf, folder: PathBuf },
    #[error("{} is not a file, so it cannot be a duplicate", .0.display())]
    NotAFile(PathBuf),
    #[error("{} is smaller than {}, the smallest size that can be compared", .0.display(), format::iec(SMALLEST_LIMIT))]
    TooSmall(PathBuf),
    #[error("there is no item {0} in the history. reclaimfs history lists them")]
    UnknownItem(i64),
    #[error("could not listen for Ctrl-C")]
    Signal(#[source] io::Error),
    #[error("could not write the output")]
    Output(#[from] io::Error),
}

/// In words of the command line, which calls them earlier scans.
impl From<SnapshotError> for CliError {
    fn from(error: SnapshotError) -> Self {
        match error {
            SnapshotError::Unknown(id) => Self::UnknownScan(id),
            SnapshotError::NotComparable(a, b, difference) => Self::NotComparable(a, b, difference),
            SnapshotError::Store(error) => Self::Store(error),
            error => Self::Snapshot(error),
        }
    }
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    tracing_subscriber::fmt()
        .with_max_level(Level::WARN)
        .with_writer(io::stderr)
        .with_target(false)
        .without_time()
        .init();

    match run(&cli.command) {
        Ok(code) => code,
        // The reader has seen enough, as in `reclaimfs volumes | head -1`.
        Err(CliError::Output(error)) if error.kind() == io::ErrorKind::BrokenPipe => {
            ExitCode::SUCCESS
        }
        Err(CliError::Cleanup(CleanupError::Cancelled)) => approve::cancelled(),
        Err(error) => {
            report(&error);
            match error {
                CliError::Cleanup(CleanupError::Root | CleanupError::Busy) => {
                    ExitCode::from(approve::REFUSED)
                }
                _ => ExitCode::FAILURE,
            }
        }
    }
}

fn run(command: &Command) -> Result<ExitCode, CliError> {
    // These commands also open the journal through the cleanup crate.
    if matches!(
        command,
        Command::History(_) | Command::Purge(_) | Command::Restore(_) | Command::Clean(_)
    ) && let Ok(path) = Store::path_of_current_user()
    {
        snapshots::warn_if_shared(&path);
    }
    match command {
        Command::Volumes { json } => list_volumes(*json).map(|()| ExitCode::SUCCESS),
        Command::Scan(args) => scan::run(args),
        Command::Large(args) => large::run(args),
        Command::Duplicates(args) => duplicates::run(args),
        Command::Projects(args) => projects::run(args),
        Command::Clean(args) => clean::run(args),
        Command::History(args) => history::list(args).map(|()| ExitCode::SUCCESS),
        Command::Restore(args) => history::restore(args),
        Command::Purge(args) => history::purge(args),
        Command::Snapshots(args) => snapshots::run(args),
        Command::Compare(args) => compare::run(args).map(|()| ExitCode::SUCCESS),
        Command::Completions { shell } => {
            shipped::completions(Cli::command(), *shell)?;
            Ok(ExitCode::SUCCESS)
        }
        Command::Man => {
            shipped::man_page(Cli::command(), ALL_EXIT_CODES)?;
            Ok(ExitCode::SUCCESS)
        }
    }
}

fn list_volumes(json: bool) -> Result<(), CliError> {
    let volumes = volumes::list()?;
    let mut out = BufWriter::new(io::stdout().lock());
    if json {
        serde_json::to_writer_pretty(&mut out, &volumes).map_err(io::Error::from)?;
        writeln!(out)?;
    } else {
        table::write(&mut out, &volumes)?;
    }
    out.flush()?;
    Ok(())
}

/// Prints an error and everything that caused it on one line.
fn report(error: &CliError) {
    let message = format!("reclaimfs: {}", with_causes(error));
    // Nothing useful is left to do when stderr is gone as well.
    // The message can contain a path, and with it whatever a file name can contain.
    let _ = writeln!(io::stderr(), "{}", format::printable(OsStr::new(&message)));
}

/// An error and everything that caused it, on one line.
fn with_causes(error: &dyn std::error::Error) -> String {
    let mut message = error.to_string();
    let mut source = error.source();
    while let Some(cause) = source {
        message.push_str(": ");
        message.push_str(&cause.to_string());
        source = cause.source();
    }
    message
}
