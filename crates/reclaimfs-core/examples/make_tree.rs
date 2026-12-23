//! Generates a large directory tree for benchmarks. The same arguments always give the same names,
//! shape and file lengths.
//!
//! ```text
//! make_tree <new directory> [--entries 1000000] [--seed 1]
//! make_tree <new directory> --same-length <files>
//! ```
//!
//! With `--same-length`, all files are 64 KiB long, so that a search for duplicates has to compare
//! every one of them. Each has one block of its own content at its end, and the rest is a hole. A
//! million of them need about 4 GB of disk space.
//!
//! It only creates new directories and files, and refuses a directory that already exists.

use std::ffi::OsString;
use std::fs::{self, File};
use std::io::{self, Write};
use std::os::unix::fs::FileExt;
use std::path::PathBuf;
use std::process::ExitCode;

const USAGE: &str = "usage: make_tree <new directory> [--entries 1000000] [--seed 1]
       make_tree <new directory> --same-length <files>";

/// Entries per directory, on average.
const ENTRIES_PER_DIRECTORY: u64 = 14;
/// Deepest directory below the root. Its files are one level further down.
const DEEPEST_DIRECTORY: u8 = 11;
/// One directory in this many entries is very wide.
const ENTRIES_PER_WIDE_DIRECTORY: u64 = 100_000;
const LONGEST_FILE: u64 = 4096;

/// The length of every file of `--same-length`.
const SAME_LENGTH: u64 = 64 * 1024;
const BLOCK: usize = 4096;
const FILES_PER_DIRECTORY: u64 = 1000;

/// `SplitMix64`: small, and the same sequence on every machine.
struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut value = self.0;
        value = (value ^ (value >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        value = (value ^ (value >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        value ^ (value >> 31)
    }

    /// A number from 0 up to, but not including, `limit`.
    fn below(&mut self, limit: u64) -> u64 {
        self.next() % limit.max(1)
    }

    fn index(&mut self, length: usize) -> usize {
        usize::try_from(self.below(length as u64)).unwrap_or(0)
    }
}

struct Arguments {
    root: PathBuf,
    entries: u64,
    seed: u64,
    /// Number of files of `--same-length`.
    same_length: Option<u64>,
}

fn arguments(mut given: impl Iterator<Item = OsString>) -> Option<Arguments> {
    let mut root = None;
    let mut entries = 1_000_000;
    let mut seed = 1;
    let mut same_length = None;
    while let Some(argument) = given.next() {
        match argument.to_str() {
            Some("--entries") => entries = given.next()?.to_str()?.parse().ok()?,
            Some("--seed") => seed = given.next()?.to_str()?.parse().ok()?,
            Some("--same-length") => same_length = Some(given.next()?.to_str()?.parse().ok()?),
            Some(option) if option.starts_with('-') => return None,
            _ if root.is_none() => root = Some(PathBuf::from(argument)),
            _ => return None,
        }
    }
    Some(Arguments {
        root: root?,
        entries,
        seed,
        same_length,
    })
}

/// A name of 5 to 40 characters. The number at its end makes it unique in the whole tree.
fn name(random: &mut Random, number: u64) -> String {
    const LETTERS: &[u8] = b"abcdefghijklmnopqrstuvwxyz";
    const OTHERS: &[u8] = b"abcdefghijklmnopqrstuvwxyz0123456789-_.";
    const DIGITS: &[u8] = b"0123456789abcdefghijklmnopqrstuvwxyz";

    let mut suffix = Vec::new();
    let mut rest = number;
    loop {
        suffix.push(char::from(DIGITS[usize::try_from(rest % 36).unwrap_or(0)]));
        rest /= 36;
        if rest == 0 {
            break;
        }
    }
    // The smaller of two numbers, so that short names are more common than long ones.
    let length = 5 + random.below(36).min(random.below(36));
    let length = usize::try_from(length).unwrap_or(5);
    let mut name = String::from(char::from(LETTERS[random.index(LETTERS.len())]));
    while name.len() + suffix.len() + 1 < length {
        name.push(char::from(OTHERS[random.index(OTHERS.len())]));
    }
    name.push('~');
    name.extend(suffix.into_iter().rev());
    name
}

/// What was created.
struct Created {
    files: u64,
    directories: u64,
    file_bytes: u64,
}

/// Files of one length that all differ.
fn generate_same_length(arguments: &Arguments, files: u64) -> io::Result<Created> {
    fs::create_dir(&arguments.root)?;
    let mut directory = arguments.root.clone();
    let mut block = [b'x'; BLOCK];
    for number in 0..files {
        if number % FILES_PER_DIRECTORY == 0 {
            directory = arguments
                .root
                .join(format!("part-{}", number / FILES_PER_DIRECTORY));
            fs::create_dir(&directory)?;
        }
        block[..8].copy_from_slice(&number.to_le_bytes());
        let file = File::create_new(directory.join(format!("file-{number}")))?;
        // Writing at the end leaves a hole before it.
        file.write_all_at(&block, SAME_LENGTH - BLOCK as u64)?;
    }
    Ok(Created {
        files,
        directories: files.div_ceil(FILES_PER_DIRECTORY),
        file_bytes: files * SAME_LENGTH,
    })
}

fn generate(arguments: &Arguments) -> io::Result<Created> {
    let mut random = Random(arguments.seed);
    let entries = arguments.entries;
    let directory_count = entries / ENTRIES_PER_DIRECTORY;
    let file_count = entries - directory_count;
    let mut number = 0;

    fs::create_dir(&arguments.root)?;

    // Every new directory goes into a random earlier one, which gives a few levels with many
    // directories and a long thin tail.
    let mut directories = vec![(arguments.root.clone(), 0_u8)];
    while (directories.len() as u64) <= directory_count {
        let (parent, depth) = &directories[random.index(directories.len())];
        if *depth >= DEEPEST_DIRECTORY {
            continue;
        }
        let depth = depth + 1;
        let path = parent.join(name(&mut random, number));
        number += 1;
        fs::create_dir(&path)?;
        directories.push((path, depth));
    }

    // Some directories get many more files than others.
    let mut total_weight = 0;
    let cumulative: Vec<u64> = directories
        .iter()
        .map(|_| {
            let weight = random.below(100);
            total_weight += weight * weight + 1;
            total_weight
        })
        .collect();

    let wide_count = (entries / ENTRIES_PER_WIDE_DIRECTORY).max(1);
    let mut wide = Vec::new();
    for _ in 0..wide_count {
        let size = (3000 + random.below(5000)).min(entries / 10);
        wide.push((random.index(directories.len()), size));
    }
    let mut wide_files = wide
        .iter()
        .flat_map(|&(directory, size)| (0..size).map(move |_| directory));

    let content = [b'x'; 4096];
    let mut file_bytes = 0;
    for index in 0..file_count {
        let directory = wide_files.next().unwrap_or_else(|| {
            let ticket = random.below(total_weight);
            cumulative.partition_point(|&end| end <= ticket)
        });
        let path = directories[directory].0.join(name(&mut random, number));
        number += 1;
        let mut file = File::create_new(path)?;
        // Every second file is empty.
        if index % 2 == 1 {
            let length = 1 + random.below(LONGEST_FILE);
            file.write_all(&content[..usize::try_from(length).unwrap_or(1)])?;
            file_bytes += length;
        }
    }

    Ok(Created {
        files: file_count,
        directories: directory_count,
        file_bytes,
    })
}

fn main() -> ExitCode {
    let Some(arguments) = arguments(std::env::args_os().skip(1)) else {
        let _ = writeln!(io::stderr(), "{USAGE}");
        return ExitCode::from(2);
    };
    let result = match arguments.same_length {
        Some(files) => generate_same_length(&arguments, files),
        None => generate(&arguments),
    };
    let result = result.and_then(|created| {
        writeln!(
            io::stdout(),
            "created {} files and {} directories below {}\nsum of file lengths: {} bytes (seed {})",
            created.files,
            created.directories,
            arguments.root.display(),
            created.file_bytes,
            arguments.seed,
        )
    });
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            let _ = writeln!(
                io::stderr(),
                "make_tree: {}: {error}",
                arguments.root.display()
            );
            ExitCode::FAILURE
        }
    }
}
