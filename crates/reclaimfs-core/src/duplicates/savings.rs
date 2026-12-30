//! How much space comes back when only one of several copies stays.

use std::collections::HashSet;

use crate::detect::Reclaimable;

use super::extents::{Blocks, Rest};

/// What decides how much space comes back when this copy is removed under all of its names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Removal {
    /// Block addresses are local to a filesystem.
    pub(super) device: u64,
    pub(super) blocks: Blocks,
    /// Whether it has names outside of the scan. They keep its space in use.
    pub(super) has_names_elsewhere: bool,
    /// Whether it has to stay.
    pub(super) is_protected: bool,
}

impl Removal {
    /// The bytes that certainly come back.
    fn certain_bytes(self) -> u64 {
        if self.is_protected || self.has_names_elsewhere {
            0
        } else {
            self.blocks.own_bytes
        }
    }

    /// Whether exactly these bytes come back, whatever stays.
    fn is_exact(self) -> bool {
        self.has_names_elsewhere || self.blocks.rest == Rest::Nothing
    }

    /// The number of the blocks that it shares, if it shares any.
    fn shared(self) -> Option<(u64, u64)> {
        match self.blocks.rest {
            Rest::Shared(number) => Some((self.device, number)),
            Rest::Nothing | Rest::Unknown => None,
        }
    }
}

/// What the filesystem gets back if one of these copies stays and all others are removed, whichever it
/// is that stays. If some are protected, those are the ones that stay.
///
/// A shared block certainly stays in use only if a copy that certainly stays uses it too. Otherwise it
/// may come back or not, because nobody knows who else uses it.
pub(super) fn reclaimable(copies: &[Removal]) -> Reclaimable {
    let all = copies
        .iter()
        .fold(0, |sum: u64, copy| sum.saturating_add(copy.certain_bytes()));
    let others = || copies.iter().filter(|copy| !copy.is_protected);
    // Protected copies stay, and a file with a name outside of the scan stays under that name.
    let staying: HashSet<_> = copies
        .iter()
        .filter(|copy| copy.is_protected || copy.has_names_elsewhere)
        .filter_map(|copy| copy.shared())
        .collect();
    let mut is_exact = others().all(|copy| {
        copy.is_exact()
            || copy
                .shared()
                .is_some_and(|number| staying.contains(&number))
    });
    let bytes = if others().count() < copies.len() {
        all
    } else {
        // One of them stays, and it may be the one that would free the most.
        let sizes = || others().map(|copy| copy.certain_bytes());
        let (smallest, largest) = (sizes().min().unwrap_or(0), sizes().max().unwrap_or(0));
        // Whichever stays also keeps the blocks that all of them share.
        let first = others().next().and_then(|copy| copy.shared());
        is_exact |= first.is_some() && others().all(|copy| copy.shared() == first);
        is_exact &= smallest == largest;
        all - largest
    };
    match (bytes, is_exact) {
        (_, true) => Reclaimable::Exact(bytes),
        // "At least nothing" would say as little.
        (0, false) => Reclaimable::Unknown,
        (_, false) => Reclaimable::AtLeast(bytes),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn copy(own_bytes: u64, rest: Rest) -> Removal {
        Removal {
            device: 1,
            blocks: Blocks { own_bytes, rest },
            has_names_elsewhere: false,
            is_protected: false,
        }
    }

    fn plain(bytes: u64) -> Removal {
        copy(bytes, Rest::Nothing)
    }

    fn protected(copy: Removal) -> Removal {
        Removal {
            is_protected: true,
            ..copy
        }
    }

    fn named_elsewhere(copy: Removal) -> Removal {
        Removal {
            has_names_elsewhere: true,
            ..copy
        }
    }

    #[test]
    fn block_addresses_on_different_partitions_do_not_prove_sharing() {
        let first = copy(0, Rest::Shared(1));
        let second = Removal { device: 2, ..first };
        assert_eq!(reclaimable(&[first, second]), Reclaimable::Unknown);
    }

    #[test]
    fn all_copies_but_one_come_back() {
        let copies = [plain(100), plain(100), plain(100)];
        assert_eq!(reclaimable(&copies), Reclaimable::Exact(200));
    }

    #[test]
    fn with_copies_of_different_sizes_the_largest_may_be_the_one_that_stays() {
        // Sparse files can use fewer blocks for the same content.
        let copies = [plain(100), plain(40), plain(100)];
        assert_eq!(reclaimable(&copies), Reclaimable::AtLeast(140));
    }

    #[test]
    fn a_copy_with_names_outside_of_the_scan_frees_nothing() {
        let copies = [plain(100), plain(100), named_elsewhere(plain(100))];
        assert_eq!(reclaimable(&copies), Reclaimable::AtLeast(100));
        let copies = [named_elsewhere(plain(100)), named_elsewhere(plain(100))];
        assert_eq!(reclaimable(&copies), Reclaimable::Exact(0));
    }

    #[test]
    fn beside_a_protected_copy_all_others_come_back() {
        let copies = [plain(100), protected(plain(100)), plain(40)];
        assert_eq!(reclaimable(&copies), Reclaimable::Exact(140));
        let copies = [protected(plain(100)), protected(plain(100))];
        assert_eq!(reclaimable(&copies), Reclaimable::Exact(0));
    }

    #[test]
    fn copies_that_share_all_blocks_with_each_other_free_nothing() {
        let copies = [copy(0, Rest::Shared(1)), copy(0, Rest::Shared(1))];
        assert_eq!(reclaimable(&copies), Reclaimable::Exact(0));
        // Partly shared: what each one has for itself comes back.
        let copies = [copy(60, Rest::Shared(1)), copy(60, Rest::Shared(1))];
        assert_eq!(reclaimable(&copies), Reclaimable::Exact(60));
    }

    #[test]
    fn blocks_that_are_shared_with_something_else_are_not_certain() {
        let copies = [copy(60, Rest::Shared(1)), copy(60, Rest::Shared(2))];
        assert_eq!(reclaimable(&copies), Reclaimable::AtLeast(60));
        // Whoever keeps the unshared copy cannot know whether anything comes back.
        let copies = [
            plain(100),
            copy(0, Rest::Shared(1)),
            copy(0, Rest::Shared(1)),
        ];
        assert_eq!(reclaimable(&copies), Reclaimable::Unknown);
        let copies = [plain(100), protected(copy(0, Rest::Shared(1)))];
        assert_eq!(reclaimable(&copies), Reclaimable::Exact(100));
    }

    #[test]
    fn unknown_blocks_make_the_amount_a_lower_limit() {
        let copies = [plain(100), plain(100), copy(0, Rest::Unknown)];
        assert_eq!(reclaimable(&copies), Reclaimable::AtLeast(100));
        let copies = [copy(0, Rest::Unknown), copy(0, Rest::Unknown)];
        assert_eq!(reclaimable(&copies), Reclaimable::Unknown);
    }

    #[test]
    fn of_three_copies_two_of_which_share_blocks_only_the_third_is_certain() {
        // Keeping one of the pair frees the third, keeping the third frees nothing that is certain.
        let pair = copy(0, Rest::Shared(1));
        assert_eq!(reclaimable(&[pair, pair, plain(100)]), Reclaimable::Unknown);
        // With a third copy that shares nothing, a fourth of its kind makes one of them certain.
        let copies = [pair, pair, plain(100), plain(100)];
        assert_eq!(reclaimable(&copies), Reclaimable::AtLeast(100));
    }

    #[test]
    fn a_shared_copy_with_a_name_outside_of_the_scan_keeps_the_blocks() {
        let kept = named_elsewhere(copy(0, Rest::Shared(1)));
        let other = copy(0, Rest::Shared(1));
        assert_eq!(reclaimable(&[kept, other]), Reclaimable::Exact(0));
        let copies = [protected(plain(100)), kept, other, other];
        assert_eq!(reclaimable(&copies), Reclaimable::Exact(0));
    }

    #[test]
    fn sparse_copies_that_share_blocks_promise_the_smallest_choice() {
        let copies = [copy(10, Rest::Shared(1)), copy(30, Rest::Shared(1))];
        assert_eq!(reclaimable(&copies), Reclaimable::AtLeast(10));
    }

    #[test]
    fn a_protected_copy_does_not_vouch_for_blocks_that_it_does_not_share() {
        let copies = [
            protected(copy(0, Rest::Shared(1))),
            copy(5, Rest::Shared(2)),
        ];
        assert_eq!(reclaimable(&copies), Reclaimable::AtLeast(5));
        let copies = [protected(copy(0, Rest::Unknown)), copy(0, Rest::Unknown)];
        assert_eq!(reclaimable(&copies), Reclaimable::Unknown);
    }

    /// A file on a simulated disk. Each bit of `blocks` is one block.
    #[derive(Debug, Clone, Copy)]
    struct Simulated {
        blocks: u32,
        is_protected: bool,
        has_names_elsewhere: bool,
        is_unclear: bool,
    }

    /// What the search would be told about each file, on a disk on which `outside` are the blocks
    /// that files which are no copies use.
    fn observe(files: &[Simulated], outside: u32) -> Vec<Removal> {
        files
            .iter()
            .enumerate()
            .map(|(position, file)| {
                let elsewhere = files
                    .iter()
                    .enumerate()
                    .filter(|&(other, _)| other != position)
                    .fold(outside, |used, (_, other)| used | other.blocks);
                let shared = file.blocks & elsewhere;
                let own = u64::from((file.blocks & !shared).count_ones());
                let (own_bytes, rest) = if file.is_unclear {
                    (own / 2, Rest::Unknown)
                } else if shared == 0 {
                    (own, Rest::Nothing)
                } else {
                    (own, Rest::Shared(u64::from(shared)))
                };
                Removal {
                    device: 1,
                    blocks: Blocks { own_bytes, rest },
                    has_names_elsewhere: file.has_names_elsewhere,
                    is_protected: file.is_protected,
                }
            })
            .collect()
    }

    /// What comes back, for each way in which all copies but the staying ones can be removed.
    fn every_outcome(files: &[Simulated], outside: u32) -> Vec<u64> {
        let any_protected = files.iter().any(|file| file.is_protected);
        let choices = if any_protected { 1 } else { files.len() };
        (0..choices)
            .map(|kept| {
                let (mut removed, mut used) = (0, outside);
                for (position, file) in files.iter().enumerate() {
                    let stays = if any_protected {
                        file.is_protected
                    } else {
                        position == kept
                    };
                    if stays || file.has_names_elsewhere {
                        used |= file.blocks;
                    } else {
                        removed |= file.blocks;
                    }
                }
                u64::from((removed & !used).count_ones())
            })
            .collect()
    }

    /// Numbers that look random and are the same in every run.
    fn random(state: &mut u64) -> u32 {
        *state ^= *state << 13;
        *state ^= *state >> 7;
        *state ^= *state << 17;
        u32::try_from(*state >> 32).unwrap()
    }

    #[test]
    fn no_simulated_disk_gets_less_back_than_was_promised() {
        let mut state = 0x1234_5678_9abc_def1;
        for round in 0..200_000 {
            // Few kinds of content, so that files often share all, a part or nothing.
            let kinds = [0; 3].map(|_| random(&mut state) & random(&mut state) & 0xff);
            let count = 2 + random(&mut state) % 4;
            let files: Vec<_> = (0..count)
                .map(|position| {
                    let chance = random(&mut state);
                    let kind = kinds[(chance % 3) as usize];
                    let extra = if chance & 0x10 == 0 {
                        0
                    } else {
                        1 << (8 + position)
                    };
                    Simulated {
                        blocks: kind | extra,
                        is_protected: chance & 0xe0 == 0,
                        has_names_elsewhere: chance & 0x700 == 0,
                        is_unclear: chance & 0x7800 == 0,
                    }
                })
                .collect();
            let outside = if round % 2 == 0 {
                0
            } else {
                random(&mut state) & 0xff
            };
            let copies = observe(&files, outside);
            let answer = reclaimable(&copies);
            let outcomes = every_outcome(&files, outside);
            let smallest = outcomes.iter().copied().min().unwrap();
            let promised = answer.bytes().unwrap_or(0);
            let context = format!("{files:?} beside {outside:#x}: {answer:?}, {outcomes:?}");
            assert!(promised <= smallest, "{context}");
            if matches!(answer, Reclaimable::Exact(_)) {
                assert!(outcomes.iter().all(|&freed| freed == promised), "{context}");
            }
            // Nothing certain is left out: this much comes back at least on the disk on which other
            // files use every shared block as well.
            if !files.iter().any(|file| file.is_unclear) {
                let mut seen = 0;
                let shared = files.iter().fold(outside, |shared, file| {
                    let again = seen & file.blocks;
                    seen |= file.blocks;
                    shared | again
                });
                let worst = every_outcome(&files, shared).into_iter().min().unwrap();
                assert_eq!(promised, worst, "{context}");
            }
        }
    }
}
