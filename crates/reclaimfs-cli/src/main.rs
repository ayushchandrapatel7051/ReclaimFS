//! Command line interface for `ReclaimFS`.

mod compare;
mod duplicates;
mod format;
mod large;
mod projects;
mod scan;
mod size;
mod snapshots;
mod summary;
mod table;

use std::ffi::OsStr;
use std::io::{self, BufWriter, Write};
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use reclaimfs_core::duplicates::SearchError;
use reclaimfs_core::scan::ScanError;
use reclaimfs_core::settings::SettingsError;
use reclaimfs_core::snapshots::{Difference, SnapshotError, SnapshotId};
use reclaimfs_core::store::StoreError;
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

/// Understand where your storage goes. Your files are only read, never changed or removed
///
/// Every finished scan is remembered, to see later what has grown: the names of folders and large
/// files, sizes and dates, never contents. --no-snapshot leaves one scan out, and `snapshots = false`
/// in the settings file all of them.
#[derive(Debug, Parser)]
#[command(name = "reclaimfs", version, arg_required_else_help = true, after_help = EXIT_CODES)]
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
    /// List earlier scans, and keep or forget them
    Snapshots(snapshots::SnapshotsArgs),
    /// Show what has changed between two scans of a folder
    Compare(compare::CompareArgs),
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
        Err(error) => {
            report(&error);
            ExitCode::FAILURE
        }
    }
}

fn run(command: &Command) -> Result<ExitCode, CliError> {
    match command {
        Command::Volumes { json } => list_volumes(*json).map(|()| ExitCode::SUCCESS),
        Command::Scan(args) => scan::run(args),
        Command::Large(args) => large::run(args),
        Command::Duplicates(args) => duplicates::run(args),
        Command::Projects(args) => projects::run(args),
        Command::Snapshots(args) => snapshots::run(args),
        Command::Compare(args) => compare::run(args).map(|()| ExitCode::SUCCESS),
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
