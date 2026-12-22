//! Measures the scanner on a directory. Run it with `--release`.
//!
//! ```text
//! bench_scan <directory> [--threads 1,2,4,8,16] [--runs 5]
//! ```

use std::error::Error;
use std::ffi::OsString;
use std::fs;
use std::io::{self, Write};
use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::thread;
use std::time::{Duration, Instant};

use reclaimfs_core::scan::{CancelToken, Scan, ScanError, ScanOptions, scan};

const USAGE: &str = "usage: bench_scan <directory> [--threads 1,2,4,8,16] [--runs 5]";

const CANCEL_AFTER: Duration = Duration::from_millis(50);
const CANCEL_RUNS: usize = 5;

struct Arguments {
    root: PathBuf,
    threads: Vec<NonZeroUsize>,
    runs: NonZeroUsize,
}

fn arguments(mut given: impl Iterator<Item = OsString>) -> Option<Arguments> {
    let mut root = None;
    let mut threads = [1, 2, 4, 8, 16]
        .into_iter()
        .filter_map(NonZeroUsize::new)
        .collect();
    let mut runs = NonZeroUsize::new(5)?;
    while let Some(argument) = given.next() {
        match argument.to_str() {
            Some("--threads") => {
                threads = given
                    .next()?
                    .to_str()?
                    .split(',')
                    .map(|count| count.parse().ok())
                    .collect::<Option<Vec<_>>>()?;
            }
            Some("--runs") => runs = given.next()?.to_str()?.parse().ok()?,
            Some(option) if option.starts_with('-') => return None,
            _ if root.is_none() => root = Some(PathBuf::from(argument)),
            _ => return None,
        }
    }
    Some(Arguments {
        root: root?,
        threads,
        runs,
    })
}

/// Memory of this process that is not backed by a file, from `/proc/self/status`.
fn anonymous_bytes() -> Result<u64, Box<dyn Error>> {
    let status = fs::read_to_string("/proc/self/status")?;
    let kibibytes: u64 = status
        .lines()
        .find_map(|line| line.strip_prefix("RssAnon:"))
        .and_then(|value| value.split_whitespace().next())
        .ok_or("/proc/self/status has no RssAnon line")?
        .parse()?;
    Ok(kibibytes * 1024)
}

fn run(root: &Path, threads: Option<NonZeroUsize>) -> Result<Scan, ScanError> {
    let options = ScanOptions {
        threads,
        ..ScanOptions::default()
    };
    scan(root, &options, &CancelToken::default(), |_| {})
}

fn median(times: &mut [Duration]) -> Duration {
    times.sort_unstable();
    times[times.len() / 2]
}

fn milliseconds(time: Duration) -> f64 {
    time.as_secs_f64() * 1000.0
}

/// Has to run before any other scan: memory that an earlier scan freed would be used again and not
/// show up as growth.
fn measure_memory(root: &Path, out: &mut impl Write) -> Result<u32, Box<dyn Error>> {
    let before = anonymous_bytes()?;
    let result = run(root, None)?;
    let growth = anonymous_bytes()?.saturating_sub(before);
    let entries = u32::try_from(result.tree.nodes().count())?;
    writeln!(out, "directory: {}", root.display())?;
    writeln!(
        out,
        "entries: {entries}, of them directories: {}, unreadable: {}, vanished: {}",
        result.tree.directory_count(),
        result.unreadable.len(),
        result.vanished_count,
    )?;
    writeln!(
        out,
        "allocated bytes: {}",
        result.tree.root().allocated_bytes()
    )?;
    writeln!(out, "processors: {}", thread::available_parallelism()?)?;
    let tenths = growth * 10 / u64::from(entries);
    writeln!(
        out,
        "memory: RssAnon grew by {growth} bytes with the tree alive, {}.{} bytes per entry",
        tenths / 10,
        tenths % 10,
    )?;
    Ok(entries)
}

fn measure_times(
    arguments: &Arguments,
    entries: u32,
    out: &mut impl Write,
) -> Result<(), Box<dyn Error>> {
    writeln!(out, "\n{} runs for each thread count", arguments.runs)?;
    writeln!(
        out,
        "threads  median ms  fastest ms  entries/s (median)  all runs in ms"
    )?;
    for &threads in &arguments.threads {
        let mut times = Vec::new();
        for _ in 0..arguments.runs.get() {
            let started = Instant::now();
            let result = run(&arguments.root, Some(threads))?;
            times.push(started.elapsed());
            drop(result);
        }
        let all: Vec<String> = times
            .iter()
            .map(|&time| format!("{:.1}", milliseconds(time)))
            .collect();
        let median = median(&mut times);
        writeln!(
            out,
            "{threads:>7}  {:>9.1}  {:>10.1}  {:>18.0}  {}",
            milliseconds(median),
            milliseconds(times[0]),
            f64::from(entries) / median.as_secs_f64(),
            all.join(" "),
        )?;
    }
    Ok(())
}

fn measure_progress(root: &Path, out: &mut impl Write) -> Result<(), Box<dyn Error>> {
    let mut reports = Vec::new();
    let started = Instant::now();
    let result = scan(
        root,
        &ScanOptions::default(),
        &CancelToken::default(),
        |_| reports.push(started.elapsed()),
    )?;
    let total = started.elapsed();
    drop(result);
    let (Some(&first), Some(&last)) = (reports.first(), reports.last()) else {
        writeln!(out, "\nprogress: no report")?;
        return Ok(());
    };
    writeln!(
        out,
        "\nfirst progress report after {:.3} ms",
        milliseconds(first)
    )?;
    write!(
        out,
        "progress reports: {} in a scan of {:.0} ms",
        reports.len(),
        milliseconds(total)
    )?;
    if reports.len() > 1 {
        let gaps = u32::try_from(reports.len() - 1)?;
        let rate = f64::from(gaps) / last.saturating_sub(first).as_secs_f64();
        writeln!(out, ", {rate:.1} per second")?;
    } else {
        writeln!(out, ", too short for a rate")?;
    }
    Ok(())
}

/// Time from the call to cancel until the scan has returned, or `None` if it finished first.
fn cancel_once(root: &Path) -> Result<Option<Duration>, Box<dyn Error>> {
    let token = CancelToken::default();
    let (result, time) = thread::scope(|scope| {
        let scanning = scope.spawn(|| scan(root, &ScanOptions::default(), &token, |_| {}));
        thread::sleep(CANCEL_AFTER);
        let cancelled = Instant::now();
        token.cancel();
        let result = scanning.join();
        (result, cancelled.elapsed())
    });
    match result.map_err(|_| "the scan panicked")? {
        Err(ScanError::Cancelled) => Ok(Some(time)),
        Ok(_) => Ok(None),
        Err(error) => Err(error.into()),
    }
}

fn measure_cancel(root: &Path, out: &mut impl Write) -> Result<(), Box<dyn Error>> {
    let mut times = Vec::new();
    for _ in 0..CANCEL_RUNS {
        times.extend(cancel_once(root)?);
    }
    let finished = CANCEL_RUNS - times.len();
    if times.is_empty() {
        writeln!(
            out,
            "cancel: not measured, the scan finished before the cancel after {} ms in all {CANCEL_RUNS} runs",
            CANCEL_AFTER.as_millis(),
        )?;
        return Ok(());
    }
    let median = median(&mut times);
    writeln!(
        out,
        "cancel after {} ms: scan returned {:.3} ms later (median of {}, slowest {:.3} ms)",
        CANCEL_AFTER.as_millis(),
        milliseconds(median),
        times.len(),
        milliseconds(times[times.len() - 1]),
    )?;
    if finished > 0 {
        writeln!(
            out,
            "cancel: in {finished} more runs the scan finished first"
        )?;
    }
    Ok(())
}

fn measure(arguments: &Arguments) -> Result<(), Box<dyn Error>> {
    let mut out = io::stdout().lock();
    if cfg!(debug_assertions) {
        writeln!(out, "WARNING: this is a debug build, use --release")?;
    }
    let entries = measure_memory(&arguments.root, &mut out)?;
    measure_times(arguments, entries, &mut out)?;
    measure_progress(&arguments.root, &mut out)?;
    measure_cancel(&arguments.root, &mut out)?;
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
            let _ = writeln!(io::stderr(), "bench_scan: {error}");
            ExitCode::FAILURE
        }
    }
}
