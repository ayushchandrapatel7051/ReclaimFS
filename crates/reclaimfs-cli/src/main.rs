//! Command line interface for `ReclaimFS`.

mod table;

use std::io::{self, BufWriter, Write};
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use reclaimfs_core::volumes::{self, VolumeError};
use thiserror::Error;
use tracing::Level;

const EXIT_CODES: &str = "\
Exit codes:
  0  Success
  1  The command failed
  2  The arguments are not valid";

/// Understand where your storage goes. This version only reads and never changes a file.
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
}

#[derive(Debug, Error)]
enum CliError {
    #[error("could not list the volumes")]
    Volumes(#[from] VolumeError),
    #[error("could not write the output")]
    Output(#[from] io::Error),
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
        Ok(()) => ExitCode::SUCCESS,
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

fn run(command: &Command) -> Result<(), CliError> {
    let mut out = BufWriter::new(io::stdout().lock());
    match command {
        Command::Volumes { json } => {
            let volumes = volumes::list()?;
            if *json {
                serde_json::to_writer_pretty(&mut out, &volumes).map_err(io::Error::from)?;
                writeln!(out)?;
            } else {
                table::write(&mut out, &volumes)?;
            }
        }
    }
    out.flush()?;
    Ok(())
}

/// Prints an error and everything that caused it on one line.
fn report(error: &CliError) {
    let mut message = format!("reclaimfs: {error}");
    let mut source = std::error::Error::source(error);
    while let Some(cause) = source {
        message.push_str(": ");
        message.push_str(&cause.to_string());
        source = cause.source();
    }
    // Nothing useful is left to do when stderr is gone as well.
    let _ = writeln!(io::stderr(), "{message}");
}
