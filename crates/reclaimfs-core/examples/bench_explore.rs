//! Measures the questions about a finished scan: opening a directory, sorting, the map, the large
//! files, looking for projects, and comparing with an earlier scan. Run it with `--release`.
//!
//! ```text
//! cargo run --release -p reclaimfs-core --example make_tree -- target/tree --entries 1000000
//! cargo run --release -p reclaimfs-core --example bench_explore -- target/tree [--directories 1000] [--seed 1]
//! ```
//!
//! The same seed picks the same random directories in the same tree.
//!
//! For the comparison it saves the scan in a new database in the temporary directory, and says where.
//! It does not remove it.

use std::error::Error;
use std::ffi::OsString;
use std::io::{self, Write};
use std::num::NonZeroUsize;
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use reclaimfs_core::detect::{AnalysisOptions, Places, analyse};
use reclaimfs_core::explore::{Listing, Sort, SortKey, large_files, treemap};
use reclaimfs_core::scan::{CancelToken, Scan, ScanOptions, scan};
use reclaimfs_core::snapshots::{self, Since};
use reclaimfs_core::store::Store;
use reclaimfs_core::tree::{Kind, NodeId};

const USAGE: &str = "usage: bench_explore <directory> [--directories 1000] [--seed 1]";

/// Entries on the page that opening a directory shows.
const PAGE: usize = 200;
/// How many large files are described.
const LARGE_FILES: usize = 1000;
/// Runs of everything that is not repeated over random directories.
const RUNS: usize = 5;

struct Arguments {
    root: PathBuf,
    directories: NonZeroUsize,
    seed: u64,
}

fn arguments(mut given: impl Iterator<Item = OsString>) -> Option<Arguments> {
    let mut root = None;
    let mut directories = NonZeroUsize::new(1000)?;
    let mut seed = 1;
    while let Some(argument) = given.next() {
        match argument.to_str() {
            Some("--directories") => directories = given.next()?.to_str()?.parse().ok()?,
            Some("--seed") => seed = given.next()?.to_str()?.parse().ok()?,
            Some(option) if option.starts_with('-') => return None,
            _ if root.is_none() => root = Some(PathBuf::from(argument)),
            _ => return None,
        }
    }
    Some(Arguments {
        root: root?,
        directories,
        seed,
    })
}

/// `SplitMix64`, as in `make_tree`: small, and the same sequence on every machine.
struct Random(u64);

impl Random {
    fn index(&mut self, length: usize) -> usize {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut value = self.0;
        value = (value ^ (value >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        value = (value ^ (value >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        value ^= value >> 31;
        usize::try_from(value % (length.max(1) as u64)).unwrap_or(0)
    }
}

/// Runs `work` once for every input and prints how long that took.
fn row<T>(
    out: &mut impl Write,
    label: &str,
    inputs: impl IntoIterator<Item = T>,
    mut work: impl FnMut(T) -> Result<(), Box<dyn Error>>,
) -> Result<(), Box<dyn Error>> {
    let mut times = Vec::new();
    for input in inputs {
        let started = Instant::now();
        work(input)?;
        times.push(started.elapsed());
    }
    times.sort_unstable();
    let milliseconds = |time: Duration| time.as_secs_f64() * 1000.0;
    let at = |percent: usize| milliseconds(times[(times.len() * percent).div_ceil(100) - 1]);
    writeln!(
        out,
        "{label:<40} {:>5} {:>10.3} {:>10.3} {:>10.3}",
        times.len(),
        at(50),
        at(95),
        at(100),
    )?;
    Ok(())
}

/// Sorts a directory and turns its first page into JSON, as opening it in the app does.
fn open(scan: &Scan, directory: NodeId) -> Result<(), Box<dyn Error>> {
    let sort = Sort {
        key: SortKey::Size,
        descending: true,
    };
    let listing = Listing::new(scan, directory, sort, None).ok_or("not a directory")?;
    std::hint::black_box(serde_json::to_vec(&listing.page(scan, None, 0, PAGE))?);
    Ok(())
}

/// Makes the map of a directory as JSON and counts its tiles.
fn map(scan: &Scan, directory: NodeId, most_tiles: &mut usize) -> Result<(), Box<dyn Error>> {
    let tiles = treemap(scan, directory, None).ok_or("not a directory")?;
    *most_tiles = (*most_tiles).max(tiles.len());
    std::hint::black_box(serde_json::to_vec(&tiles)?);
    Ok(())
}

/// Saves the scan and measures what comparing with it costs.
fn compare(out: &mut impl Write, scan: &Scan, fullest: NodeId) -> Result<PathBuf, Box<dyn Error>> {
    let now = SystemTime::now().duration_since(UNIX_EPOCH)?;
    let name = format!("reclaimfs-bench-{}-{}", std::process::id(), now.as_nanos());
    let database = std::env::temp_dir().join(name).join("reclaimfs.db");
    let mut store = Store::open(&database)?;
    let snapshot = snapshots::save(&mut store, scan, i64::try_from(now.as_secs())?)?;

    let mut since = None;
    row(out, "read an earlier scan", 0..RUNS, |_| {
        since = Some(Since::new(&store, snapshot, scan)?);
        Ok(())
    })?;
    let since = since.as_ref();
    let sort = Sort {
        key: SortKey::Change,
        descending: true,
    };
    row(out, "open the fullest directory by change", 0..RUNS, |_| {
        let listing = Listing::new(scan, fullest, sort, since).ok_or("not a directory")?;
        std::hint::black_box(serde_json::to_vec(&listing.page(scan, since, 0, PAGE))?);
        Ok(())
    })?;
    Ok(database)
}

fn measure(arguments: &Arguments) -> Result<(), Box<dyn Error>> {
    let mut out = io::stdout().lock();
    if cfg!(debug_assertions) {
        writeln!(out, "WARNING: this is a debug build, use --release")?;
    }
    let scan = scan(
        &arguments.root,
        &ScanOptions::default(),
        &CancelToken::default(),
        |_| {},
    )?;

    let directories: Vec<_> = scan
        .tree
        .nodes()
        .filter(|node| node.kind() == Kind::Directory)
        .collect();
    let (fullest, entries) = directories
        .iter()
        .map(|node| (node.id(), node.children().count()))
        .max_by_key(|&(_, entries)| entries)
        .ok_or("the scanned path is not a directory")?;
    let mut random = Random(arguments.seed);
    let chosen: Vec<_> = (0..arguments.directories.get())
        .map(|_| directories[random.index(directories.len())].id())
        .collect();

    writeln!(
        out,
        "entries: {}, of them directories: {}, in the fullest directory: {entries}",
        scan.tree.nodes().count(),
        directories.len(),
    )?;
    writeln!(
        out,
        "\n{:<40} {:>5} {:>10} {:>10} {:>10}",
        "times in ms", "runs", "median", "95th", "slowest",
    )?;

    row(&mut out, "open a random directory", chosen.iter(), |&id| {
        open(&scan, id)
    })?;
    for (label, key, descending) in [
        ("sort the fullest directory by name", SortKey::Name, false),
        ("sort the fullest directory by size", SortKey::Size, true),
        ("sort the fullest directory by files", SortKey::Files, true),
        (
            "sort the fullest directory by time",
            SortKey::Modified,
            true,
        ),
    ] {
        row(&mut out, label, 0..RUNS, |_| {
            let sort = Sort { key, descending };
            std::hint::black_box(Listing::new(&scan, fullest, sort, None));
            Ok(())
        })?;
    }

    let mut most_tiles = 0;
    row(&mut out, "map of the scanned directory", 0..RUNS, |_| {
        map(&scan, NodeId::ROOT, &mut most_tiles)
    })?;
    row(
        &mut out,
        "map of a random directory",
        chosen.iter(),
        |&id| map(&scan, id, &mut most_tiles),
    )?;
    for (label, min_bytes) in [
        ("large files from 0 bytes", 0),
        ("large files from 100 MiB", 100 << 20),
    ] {
        row(&mut out, label, 0..RUNS, |_| {
            std::hint::black_box(large_files(&scan, min_bytes, LARGE_FILES));
            Ok(())
        })?;
    }
    let options = AnalysisOptions {
        places: Places::current(),
        now: i64::MAX,
        ..AnalysisOptions::default()
    };
    let mut found = (0, 0);
    row(&mut out, "look for projects", 0..RUNS, |_| {
        let analysis = analyse(&scan, &options, &CancelToken::default())?;
        found = (analysis.projects.len(), analysis.findings.len());
        Ok(())
    })?;
    let database = compare(&mut out, &scan, fullest)?;
    writeln!(out, "\nmost tiles in a map: {most_tiles}")?;
    writeln!(out, "projects: {}, findings: {}", found.0, found.1)?;
    writeln!(out, "database left at {}", database.display())?;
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
            let _ = writeln!(io::stderr(), "bench_explore: {error}");
            ExitCode::FAILURE
        }
    }
}
