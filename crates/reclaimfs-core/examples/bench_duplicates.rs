//! Measures the search for duplicates on a directory. Run it with `--release`.
//!
//! ```text
//! bench_duplicates <directory> [--database <file>] [--threads N]
//! ```
//!
//! It scans the directory once and then searches it twice, both times with the database, if one is
//! named. Without one, the second search has to read everything again.

use std::error::Error;
use std::ffi::OsString;
use std::fs;
use std::io::{self, Write};
use std::num::NonZeroUsize;
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use reclaimfs_core::duplicates::{Listed, SMALLEST_LIMIT, SearchOptions, SearchStep, find};
use reclaimfs_core::scan::{CancelToken, Scan, ScanOptions, scan};
use reclaimfs_core::store::Store;

const USAGE: &str = "usage: bench_duplicates <directory> [--database <file>] [--threads N]";

struct Arguments {
    root: PathBuf,
    database: Option<PathBuf>,
    threads: Option<NonZeroUsize>,
}

fn arguments(mut given: impl Iterator<Item = OsString>) -> Option<Arguments> {
    let mut root = None;
    let mut database = None;
    let mut threads = None;
    while let Some(argument) = given.next() {
        match argument.to_str() {
            Some("--database") => database = Some(PathBuf::from(given.next()?)),
            Some("--threads") => threads = Some(given.next()?.to_str()?.parse().ok()?),
            Some(option) if option.starts_with('-') => return None,
            _ if root.is_none() => root = Some(PathBuf::from(argument)),
            _ => return None,
        }
    }
    Some(Arguments {
        root: root?,
        database,
        threads,
    })
}

/// A size from `/proc/self/status`: `VmRSS` is the memory that this process has in use, and `VmHWM` the
/// most that it has had so far.
fn memory_bytes(name: &str) -> Result<u64, Box<dyn Error>> {
    let status = fs::read_to_string("/proc/self/status")?;
    let kibibytes: u64 = status
        .lines()
        .find_map(|line| line.strip_prefix(name)?.strip_prefix(':'))
        .and_then(|value| value.split_whitespace().next())
        .ok_or("/proc/self/status does not have this line")?
        .parse()?;
    Ok(kibibytes * 1024)
}

fn search(
    scan: &Scan,
    threads: Option<NonZeroUsize>,
    store: Option<&mut Store>,
    out: &mut impl Write,
) -> Result<(), Box<dyn Error>> {
    let options = SearchOptions {
        min_bytes: SMALLEST_LIMIT,
        threads,
        now: i64::try_from(SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs())?,
    };
    let mut candidates = 0;
    let before = memory_bytes("VmRSS")?;
    let started = Instant::now();
    let found = find(
        scan,
        &[],
        &options,
        store,
        &CancelToken::default(),
        |progress| {
            if progress.step == SearchStep::Comparing {
                candidates = progress.total_files;
            }
        },
    )?;
    let time = started.elapsed();
    // The peak can also be from the scan before, so this is a limit and not the exact amount.
    let growth = memory_bytes("VmHWM")?.saturating_sub(before);
    let nothing = Listed {
        offset: 0,
        groups: 0,
        files: 0,
    };
    let report = found.report(scan, &[], nothing);
    writeln!(
        out,
        "candidates: {candidates}, groups: {}, unreadable: {}, changed: {}",
        report.group_count, report.unreadable_count, report.changed_count,
    )?;
    writeln!(out, "bytes read: {}", report.read_bytes)?;
    writeln!(out, "time: {:.1} ms", time.as_secs_f64() * 1000.0)?;
    writeln!(out, "memory: at most {growth} bytes more than before")?;
    if let Some(problem) = report.store_problem {
        writeln!(out, "database problem: {problem}")?;
    }
    Ok(())
}

fn measure(arguments: &Arguments) -> Result<(), Box<dyn Error>> {
    let mut out = io::stdout().lock();
    if cfg!(debug_assertions) {
        writeln!(out, "WARNING: this is a debug build, use --release")?;
    }
    let mut store = arguments.database.as_deref().map(Store::open).transpose()?;
    let options = ScanOptions::default();
    let scan = scan(&arguments.root, &options, &CancelToken::default(), |_| {})?;
    writeln!(out, "directory: {}", arguments.root.display())?;
    writeln!(out, "entries: {}", scan.tree.nodes().count())?;
    for run in ["first", "second"] {
        writeln!(out, "\n{run} search")?;
        search(&scan, arguments.threads, store.as_mut(), &mut out)?;
    }
    Ok(())
}

fn main() -> ExitCode {
    let Some(arguments) = arguments(std::env::args_os().skip(1)) else {
        let _ = writeln!(io::stderr(), "{USAGE}");
        return ExitCode::from(2);
    };
    match measure(&arguments) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            let _ = writeln!(io::stderr(), "bench_duplicates: {error}");
            ExitCode::FAILURE
        }
    }
}
