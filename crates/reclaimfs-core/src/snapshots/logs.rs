//! Log files that have grown, and how fast.

use std::collections::HashMap;
use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;

use super::FILE_BYTES;
use super::compare::{LogGrowth, Tree, When, largest};

/// The most log files that are listed.
const MAX_LOGS: usize = 20;

/// A log that grows by less than this per day is not worth naming.
const SLOWEST_BYTES_PER_DAY: u64 = 1024 * 1024;

/// A shorter time between two scans counts as this long. A few minutes would turn one burst of
/// messages into an absurd rate per day.
const SHORTEST_SECONDS: u64 = 60 * 60;

/// Folders in which every file is taken for a log.
const FOLDERS: [&str; 3] = ["log", "logs", "journal"];

/// Endings of compressed files, which do not grow.
const COMPRESSED: [&str; 10] = [
    "7z", "br", "bz2", "gz", "lz4", "lzma", "xz", "z", "zip", "zst",
];

/// The logs that have grown, those that grow the fastest first. `seconds` lie between the two scans.
///
/// Where the earlier size is unknown, the file was smaller than [`FILE_BYTES`], so it has grown by at
/// least what it has beyond that.
pub(super) fn growing(tree: &Tree, seconds: u64) -> Vec<LogGrowth> {
    let moved_here = tree.moved_here();
    // Files that are no longer at their path, to follow a log that was renamed and then written to.
    let left: HashMap<u64, u64> = (0..tree.len())
        .filter_map(|at| {
            let inode = tree.inode(at, When::Before)?;
            let gone = tree.inode(at, When::After) != Some(inode);
            gone.then_some((inode, tree.recorded(at, When::Before)?))
        })
        .collect();
    let seconds = seconds.max(SHORTEST_SECONDS);

    let mut found = Vec::new();
    for (at, &moved) in moved_here.iter().enumerate() {
        let (Some(after_bytes), Some(inode)) =
            (tree.recorded(at, When::After), tree.inode(at, When::After))
        else {
            continue;
        };
        if moved || !is_log(tree, at) {
            continue;
        }
        let before_bytes = tree
            .recorded(at, When::Before)
            .or_else(|| left.get(&inode).copied());
        let at_least = if tree.absent_is_empty(at) {
            0
        } else {
            FILE_BYTES
        };
        let grown = after_bytes.saturating_sub(before_bytes.unwrap_or(at_least));
        let per_day = u128::from(grown) * 86_400 / u128::from(seconds);
        let per_day = u64::try_from(per_day).unwrap_or(u64::MAX);
        if per_day >= SLOWEST_BYTES_PER_DAY {
            found.push((per_day, (at, before_bytes, after_bytes)));
        }
    }
    largest(found, MAX_LOGS, |&(at, _, _)| tree.path(at))
        .into_iter()
        .map(
            |(bytes_per_day, path, (_, before_bytes, after_bytes))| LogGrowth {
                path,
                before_bytes,
                after_bytes,
                bytes_per_day,
            },
        )
        .collect()
}

/// Whether the file at `at` is a log, by its name or by a folder that it is in.
fn is_log(tree: &Tree, mut at: usize) -> bool {
    let name = tree.name(at).as_bytes().to_ascii_lowercase();
    if is_compressed(&name) {
        return false;
    }
    if is_log_name(&name) {
        return true;
    }
    while let Some(parent) = tree.parent(at) {
        at = parent;
        // The name of the scanned directory is a whole path.
        if Path::new(tree.name(at)).iter().any(is_log_folder) {
            return true;
        }
    }
    false
}

fn is_log_folder(name: &OsStr) -> bool {
    FOLDERS
        .iter()
        .any(|folder| name.as_bytes().eq_ignore_ascii_case(folder.as_bytes()))
}

fn is_compressed(name: &[u8]) -> bool {
    name.rsplit(|&byte| byte == b'.')
        .next()
        .is_some_and(|ending| COMPRESSED.iter().any(|known| known.as_bytes() == ending))
}

/// `app.log`, `system.journal`, and rotated ones such as `app.log.1`, `app.log-20240131` or
/// `app.log.old`. `name` is in lower case.
fn is_log_name(name: &[u8]) -> bool {
    if name.ends_with(b".log") || name.ends_with(b".journal") || name.ends_with(b".log.old") {
        return true;
    }
    let number = name
        .iter()
        .rev()
        .take_while(|&&byte| byte.is_ascii_digit() || b".-_".contains(&byte))
        .count();
    let (stem, number) = name.split_at(name.len() - number);
    stem.ends_with(b".log") && number.iter().any(u8::is_ascii_digit)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_log_is_known_by_its_name_and_a_compressed_one_does_not_count() {
        let cases = [
            ("app.log", true),
            ("app.log.1", true),
            ("app.log-20240131", true),
            ("app.log.2024-01-31", true),
            ("app.log.old", true),
            ("system.journal", true),
            ("app.log.gz", false),
            ("app.log.1.zst", false),
            ("app.logic", false),
            ("catalog", false),
            ("app.log.", false),
            ("changelog.md", false),
            ("data.1", false),
        ];
        for (name, expected) in cases {
            let is_log = !is_compressed(name.as_bytes()) && is_log_name(name.as_bytes());
            assert_eq!(is_log, expected, "{name}");
        }
    }
}
