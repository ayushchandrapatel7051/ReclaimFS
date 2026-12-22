//! Builds every fixture and compares what GNU `du` says about it with sizes written by hand. This shows
//! that the fixtures are what `PLAN.md` describes, before any scanner is held against them.

#![expect(
    clippy::unwrap_used,
    reason = "clippy.toml exempts test functions, but not the helpers they call"
)]

mod common;

use std::ops::RangeInclusive;
use std::path::Path;

use common::{Fixture, Tree, du};
use rustix::fs::statfs;

const KIB: u64 = 1 << 10;
const MIB: u64 = 1 << 20;
const BLOCK: u64 = 4096;

/// The magic number that ext2, ext3 and ext4 share.
const EXT4: i128 = 0xEF53;

/// Allocated sizes depend on the filesystem. These ones are written down for ext4 with 4 KiB blocks.
fn is_ext4_with_4k_blocks(path: &Path) -> bool {
    let filesystem = statfs(path).unwrap();
    i128::from(filesystem.f_type) == EXT4 && i128::from(filesystem.f_bsize) == i128::from(BLOCK)
}

/// Compares `du` with the apparent size, which is exact everywhere, and with the allocated size, which
/// is exact on ext4 and only bounded elsewhere.
fn check(fixture: Fixture, apparent: u64, on_ext4: u64, elsewhere: RangeInclusive<u64>) {
    let tree = Tree::build(fixture);
    let totals = du(tree.root(), fixture == Fixture::Unreadable);
    assert_eq!(totals.apparent_bytes, apparent, "{}", totals.version);
    let expected = if is_ext4_with_4k_blocks(tree.root()) {
        on_ext4..=on_ext4
    } else {
        elsewhere
    };
    assert!(
        expected.contains(&totals.allocated_bytes),
        "{} reports {} allocated bytes, expected {expected:?}",
        totals.version,
        totals.allocated_bytes
    );
}

#[test]
fn plain() {
    let data = 4 * KIB + MIB;
    // Three directories, and a block for the file of one byte.
    let on_ext4 = 3 * BLOCK + BLOCK + data;
    check(Fixture::Plain, 1 + data, on_ext4, data..=2 * MIB);
}

#[test]
fn hard_links() {
    check(
        Fixture::HardLinks,
        MIB,
        3 * BLOCK + MIB,
        MIB..=MIB + 512 * KIB,
    );
}

#[test]
fn sparse() {
    check(Fixture::Sparse, 1 << 30, 2 * BLOCK, BLOCK..=MIB);
}

#[test]
fn symlinks() {
    // A symlink is as long as its target, and a short target needs no block.
    let apparent = ("..".len() + "missing".len() + "../outside".len()) as u64;
    check(Fixture::Symlinks, apparent, 2 * BLOCK, 0..=MIB);
}

#[test]
fn unreadable() {
    // The locked directory counts, the 2 MiB in it cannot be seen.
    check(Fixture::Unreadable, 4 * KIB, 4 * BLOCK, 4 * KIB..=MIB);
}

#[test]
fn odd_names() {
    // Two directories and four small files.
    check(Fixture::OddNames, 1 + 2 + 3 + 4, 6 * BLOCK, 10..=MIB);
}

#[test]
fn special() {
    check(Fixture::Special, 0, BLOCK, 0..=64 * KIB);
}

#[test]
fn deep() {
    // The root, two chains of 15 directories and one file.
    check(Fixture::Deep, 100, (1 + 2 * 15 + 1) * BLOCK, 100..=MIB);
}

/// The size of a directory with 100,000 names depends on how ext4 hashes them, so it is only bounded.
#[test]
fn wide() {
    let tree = Tree::build(Fixture::Wide);
    let totals = du(tree.root(), false);
    assert_eq!(totals.apparent_bytes, 0, "{}", totals.version);
    let smallest = if is_ext4_with_4k_blocks(tree.root()) {
        MIB
    } else {
        0
    };
    assert!(
        (smallest..=16 * MIB).contains(&totals.allocated_bytes),
        "{} reports {} allocated bytes",
        totals.version,
        totals.allocated_bytes
    );
}
