//! Which blocks of a file belong to it alone.
//!
//! The kernel tells where the content of a file is, as a list of extents, and marks those that are
//! also in use elsewhere (`Documentation/filesystems/fiemap.rst` of Linux). A missing mark proves
//! something only on a filesystem that is known to set it. Btrfs and XFS do. ZFS, bcachefs and ocfs2
//! can share blocks, through copies, snapshots or deduplication, and so can whatever lies below a
//! network or overlay filesystem. Nothing says that they mark them all, so nothing is promised there,
//! whatever they answer.

use std::fs::File;
use std::io;

use fiemap::{Fiemap, FiemapExtentFlags};

/// Who uses the blocks of a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Blocks {
    /// Bytes that certainly come back when the file is removed.
    pub(super) own_bytes: u64,
    /// What it uses besides them.
    pub(super) rest: Rest,
}

/// The blocks of a file that do not certainly come back.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Rest {
    /// There are none.
    Nothing,
    /// Other files use them too. Files with the same number use exactly the same ones.
    Shared(u64),
    /// Nobody can tell who uses them, or how much space they take.
    Unknown,
}

/// The type numbers of the filesystems whose marks for shared extents can be relied on, see
/// `statfs(2)`: Btrfs and XFS.
const REPORTS_SHARING: [u32; 2] = [0x9123_683e, 0x5846_5342];

/// The most extents that are looked at. A file with more is left unclear, so that one badly
/// fragmented file cannot hold up the search.
const MOST_EXTENTS: usize = 100_000;

/// A part of a file that lies in one piece on the disk.
#[derive(Debug, Clone, Copy)]
struct Extent {
    /// Where it starts in the file.
    logical: u64,
    /// Where it starts on the disk.
    physical: u64,
    length: u64,
    flags: FiemapExtentFlags,
}

impl Extent {
    /// Whether its flags say that it takes `length` bytes of the disk at `physical`. Every other
    /// flag, also one that is added to the kernel later, leaves that open: the place is not known or
    /// not yet chosen, the content is compressed or encrypted, so that `length` is not what it takes,
    /// or it lies among other data.
    fn is_plain(self) -> bool {
        let harmless = FiemapExtentFlags::LAST
            | FiemapExtentFlags::SHARED
            | FiemapExtentFlags::UNWRITTEN
            | FiemapExtentFlags::MERGED;
        self.flags.bits() & !harmless.bits() == 0
    }

    fn is_shared(self) -> bool {
        self.flags.contains(FiemapExtentFlags::SHARED)
    }
}

impl Blocks {
    /// Nothing is certain.
    const UNCLEAR: Self = Self {
        own_bytes: 0,
        rest: Rest::Unknown,
    };

    /// Those of a file on a filesystem where no two files can share any.
    pub(super) fn unshared(allocated_bytes: u64) -> Self {
        Self {
            own_bytes: allocated_bytes,
            rest: Rest::Nothing,
        }
    }

    /// Finds out who uses the blocks of a file on a filesystem where files may share them.
    /// `allocated_bytes` is what the scan says that it uses.
    pub(super) fn of(file: &File, allocated_bytes: u64) -> Self {
        if !reports_sharing(file) {
            return Self::UNCLEAR;
        }
        ask(file).map_or(Self::UNCLEAR, |extents| reckon(&extents, allocated_bytes))
    }
}

fn reports_sharing(file: &File) -> bool {
    rustix::fs::fstatfs(file).is_ok_and(|found| {
        u32::try_from(found.f_type).is_ok_and(|number| REPORTS_SHARING.contains(&number))
    })
}

/// The extents of a file, or `None` if the kernel does not tell all of them.
///
/// It does not make the kernel write anything first. Data that is not on the disk yet is reported as
/// such.
fn ask(file: &File) -> Option<Vec<Extent>> {
    let found = Fiemap::new(file).map(|extent| {
        extent.map(|extent| Extent {
            logical: extent.fe_logical,
            physical: extent.fe_physical,
            length: extent.fe_length,
            flags: extent.fe_flags,
        })
    });
    take(found, MOST_EXTENTS)
}

/// Takes the extents as long as they make sense. Each one has to begin after the one before, so this
/// ends also if the kernel repeats itself or the file changes meanwhile. An extent is checked before
/// the next one is asked for, which the crate works out from its end.
fn take(found: impl Iterator<Item = io::Result<Extent>>, most: usize) -> Option<Vec<Extent>> {
    let mut extents = Vec::new();
    let mut end = 0;
    for extent in found {
        let extent = extent.ok()?;
        if extents.len() == most || extent.length == 0 || extent.logical < end {
            return None;
        }
        end = extent.logical.checked_add(extent.length)?;
        extent.physical.checked_add(extent.length)?;
        extents.push(extent);
    }
    Some(extents)
}

/// Works out who uses the blocks from the extents of a file, which are in its order.
fn reckon(extents: &[Extent], allocated_bytes: u64) -> Blocks {
    // A file that uses space has it somewhere.
    if extents.is_empty() && allocated_bytes > 0 {
        return Blocks::UNCLEAR;
    }
    let mut shared: Vec<Extent> = Vec::new();
    let mut shared_places = Vec::new();
    let mut plain_places = Vec::new();
    let mut is_unclear = false;
    for &extent in extents {
        let place = (
            extent.physical,
            extent.physical.saturating_add(extent.length),
        );
        if extent.is_shared() {
            shared_places.push(place);
        }
        if !extent.is_plain() {
            is_unclear = true;
            continue;
        }
        plain_places.push(place);
        if extent.is_shared() {
            join(&mut shared, extent);
        }
    }
    // A file can use the same blocks at two of its places. They come back once, and not at all if
    // one of the two is marked as shared.
    plain_places.extend_from_slice(&shared_places);
    let own = covered(plain_places).saturating_sub(covered(shared_places.clone()));
    let rest = match (shared_places.is_empty(), is_unclear) {
        (true, false) => Rest::Nothing,
        (false, false) => Rest::Shared(number(&shared)),
        (_, true) => Rest::Unknown,
    };
    Blocks {
        own_bytes: own.min(allocated_bytes),
        rest,
    }
}

/// Adds an extent, as a part of the one before if it continues it in the file and on the disk. Kernels
/// cut the same blocks into different pieces.
fn join(extents: &mut Vec<Extent>, next: Extent) {
    if let Some(last) = extents.last_mut()
        && last.logical.saturating_add(last.length) == next.logical
        && last.physical.saturating_add(last.length) == next.physical
    {
        last.length = last.length.saturating_add(next.length);
    } else {
        extents.push(next);
    }
}

/// How many bytes these stretches of the disk cover together, each given by its start and end.
fn covered(mut places: Vec<(u64, u64)>) -> u64 {
    places.sort_unstable();
    let mut sum: u64 = 0;
    let mut reached = 0;
    for (start, end) in places {
        sum += end.saturating_sub(start.max(reached));
        reached = reached.max(end);
    }
    sum
}

/// A hash of where the extents are, in the file and on the disk.
fn number(extents: &[Extent]) -> u64 {
    let mut hasher = blake3::Hasher::new();
    for extent in extents {
        for value in [extent.logical, extent.physical, extent.length] {
            hasher.update(&value.to_le_bytes());
        }
    }
    let mut first = [0; 8];
    hasher.finalize_xof().fill(&mut first);
    u64::from_le_bytes(first)
}

#[cfg(test)]
mod tests {
    use std::io::Write;
    use std::os::unix::fs::MetadataExt;

    use super::*;

    const PLAIN: FiemapExtentFlags = FiemapExtentFlags::empty();
    const SHARED: FiemapExtentFlags = FiemapExtentFlags::SHARED;

    fn extent(logical: u64, physical: u64, length: u64, flags: FiemapExtentFlags) -> Extent {
        Extent {
            logical,
            physical,
            length,
            flags,
        }
    }

    fn blocks(own_bytes: u64, rest: Rest) -> Blocks {
        Blocks { own_bytes, rest }
    }

    fn shared_number(extents: &[Extent]) -> u64 {
        match reckon(extents, u64::MAX).rest {
            Rest::Shared(number) => number,
            other => panic!("not shared: {other:?}"),
        }
    }

    #[test]
    fn extents_say_which_bytes_belong_to_the_file_alone() {
        use FiemapExtentFlags as F;
        let table: &[(&str, &[Extent], u64, Blocks)] = &[
            (
                "plain extents are its own",
                &[extent(0, 100, 10, PLAIN), extent(10, 500, 10, F::LAST)],
                20,
                blocks(20, Rest::Nothing),
            ),
            (
                "preallocated space is used like any other",
                &[extent(0, 100, 10, F::UNWRITTEN | F::MERGED)],
                10,
                blocks(10, Rest::Nothing),
            ),
            (
                "never more than the file uses",
                &[extent(0, 100, 10, PLAIN)],
                8,
                blocks(8, Rest::Nothing),
            ),
            (
                "blocks that it uses twice come back once",
                &[extent(0, 100, 10, PLAIN), extent(10, 105, 10, PLAIN)],
                20,
                blocks(15, Rest::Nothing),
            ),
            (
                "no extents for a file that uses space",
                &[],
                10,
                blocks(0, Rest::Unknown),
            ),
            (
                "no extents for a file without space",
                &[],
                0,
                blocks(0, Rest::Nothing),
            ),
        ];
        for (name, extents, allocated, expected) in table {
            assert_eq!(reckon(extents, *allocated), *expected, "{name}");
        }
    }

    #[test]
    fn shared_extents_are_not_its_own() {
        let extents = [extent(0, 100, 10, SHARED), extent(10, 500, 10, PLAIN)];
        let found = reckon(&extents, 20);
        assert_eq!(found.own_bytes, 10);
        assert!(matches!(found.rest, Rest::Shared(_)));
        // Also where another place of the file uses the same blocks without the mark.
        let extents = [extent(0, 100, 10, SHARED), extent(10, 100, 10, PLAIN)];
        assert_eq!(reckon(&extents, 20).own_bytes, 0);
    }

    #[test]
    fn extents_that_are_not_plain_are_never_counted() {
        use FiemapExtentFlags as F;
        let later_flag = F::from_bits_retain(0x8000);
        for flags in [
            F::UNKNOWN,
            F::DELALLOC | F::UNKNOWN,
            F::DELALLOC,
            F::ENCODED,
            F::DATA_ENCRYPTED,
            F::NOT_ALIGNED,
            F::DATA_INLINE,
            F::DATA_TAIL,
            later_flag,
        ] {
            let extents = [extent(0, 100, 10, flags), extent(10, 500, 10, PLAIN)];
            assert_eq!(reckon(&extents, 20), blocks(10, Rest::Unknown), "{flags:?}");
            // Shared and unclear together cannot be compared with another file.
            let extents = [extent(0, 100, 10, flags), extent(10, 500, 10, SHARED)];
            assert_eq!(reckon(&extents, 20), blocks(0, Rest::Unknown), "{flags:?}");
            let extents = [extent(0, 100, 10, flags | SHARED)];
            assert_eq!(reckon(&extents, 10), blocks(0, Rest::Unknown), "{flags:?}");
        }
    }

    #[test]
    fn the_number_says_which_blocks_are_shared_and_not_how_they_are_cut() {
        let whole = shared_number(&[extent(0, 100, 20, SHARED)]);
        let cut = [
            extent(0, 100, 5, SHARED),
            extent(5, 105, 15, SHARED | FiemapExtentFlags::LAST),
        ];
        assert_eq!(shared_number(&cut), whole);
        // Own extents do not change it.
        let with_more = [extent(0, 100, 20, SHARED), extent(20, 900, 5, PLAIN)];
        assert_eq!(shared_number(&with_more), whole);

        let others: &[&[Extent]] = &[
            &[extent(0, 101, 20, SHARED)],
            &[extent(1, 100, 20, SHARED)],
            &[extent(0, 100, 19, SHARED)],
            // Continues in the file, but not on the disk.
            &[extent(0, 100, 5, SHARED), extent(5, 300, 15, SHARED)],
            // Continues on the disk, but not in the file.
            &[extent(0, 100, 5, SHARED), extent(50, 105, 15, SHARED)],
        ];
        for other in others {
            assert_ne!(shared_number(other), whole, "{other:?}");
        }
    }

    #[test]
    fn extents_that_make_no_sense_give_no_list() {
        let good = |logical| Ok(extent(logical, 100, 10, PLAIN));
        assert_eq!(take([good(0), good(10)].into_iter(), 2).unwrap().len(), 2);
        let table: [(&str, Vec<io::Result<Extent>>); 6] = [
            ("one of no length", vec![Ok(extent(0, 100, 0, PLAIN))]),
            ("the same one again", vec![good(0), good(0)]),
            ("one that goes back", vec![good(20), good(5)]),
            ("too many", vec![good(0), good(10), good(20)]),
            (
                "one beyond the last byte",
                vec![Ok(extent(u64::MAX - 1, 100, 10, PLAIN))],
            ),
            (
                "a call that the filesystem does not support",
                vec![good(0), Err(io::ErrorKind::Unsupported.into())],
            ),
        ];
        for (name, found) in table {
            assert!(take(found.into_iter(), 2).is_none(), "{name}");
        }
    }

    #[test]
    fn a_kernel_that_never_ends_is_not_asked_forever() {
        let repeating = std::iter::repeat_with(|| Ok(extent(0, 100, 10, PLAIN)));
        assert!(take(repeating, MOST_EXTENTS).is_none());
        let endless = (0..).map(|number| Ok(extent(number * 10, 100, 10, PLAIN)));
        assert!(take(endless, MOST_EXTENTS).is_none());
    }

    #[test]
    fn a_filesystem_that_is_not_known_to_mark_shared_blocks_is_not_believed() {
        let file = File::open("/proc/self/status").unwrap();
        assert_eq!(Blocks::of(&file, 4096), Blocks::UNCLEAR);
    }

    #[test]
    #[expect(
        clippy::disallowed_methods,
        reason = "removes the file that this test created"
    )]
    fn the_kernel_answers_about_a_real_file() {
        let name = format!("reclaimfs-extents-{}", std::process::id());
        let path = std::env::temp_dir().join(name);
        let mut file = File::create_new(&path).unwrap();
        file.write_all(&vec![7; 100_000]).unwrap();
        file.sync_all().unwrap();
        let allocated = file.metadata().unwrap().blocks() * 512;
        let found = ask(&file);
        let blocks = Blocks::of(&file, allocated);
        std::fs::remove_file(&path).unwrap();

        assert!(blocks.own_bytes <= allocated);
        // tmpfs and ZFS cannot answer.
        if let Some(extents) = found {
            let answer = reckon(&extents, allocated);
            assert!(answer.own_bytes <= allocated);
            assert!(!matches!(answer.rest, Rest::Shared(_)));
        }
    }
}
