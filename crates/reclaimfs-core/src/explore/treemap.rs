//! What a map of a directory shows.

use std::cmp::Ordering;
use std::collections::BinaryHeap;
use std::ffi::OsString;

use serde::Serialize;

use crate::scan::Scan;
use crate::snapshots::{Change, Since};
use crate::tree::{Kind, NodeId, NodeRef};

/// The most tiles that a map has. More would be too small to see and too slow to draw.
pub const MAX_TILES: usize = 2000;

/// An entry is shown by itself only if it has at least this share of the space of the map's directory,
/// one part in so many. On a map of a million pixels that is a square of 7 by 7, and anything smaller
/// is too small to point at.
const SMALLEST_SHARE: u64 = 20_000;

/// One area of the map. Its size stands for the disk space in use.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Tile {
    /// Position of the directory around this tile in the list of tiles. `None` for the first tile,
    /// which is the directory that the map is of. A directory always comes before what is in it.
    pub parent: Option<u32>,
    /// Disk space in use, for a directory including everything below it.
    pub allocated_bytes: u64,
    /// What the tile stands for.
    #[serde(flatten)]
    pub content: TileContent,
}

/// What a [`Tile`] stands for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum TileContent {
    /// One entry of the scan.
    #[serde(rename_all = "camelCase")]
    Item {
        /// Identifies the entry in its scan.
        id: NodeId,
        /// Its name, for display only. For the scanned directory this is the whole path.
        #[serde(serialize_with = "crate::lossy::serialize")]
        #[cfg_attr(feature = "typescript", ts(type = "string"))]
        name: OsString,
        /// What the entry is.
        kind: Kind,
        /// Files below, if this is a directory.
        file_count: u32,
        /// Whether everything below could be read. If not, the size is a lower limit.
        complete: bool,
        /// How its size has changed since the snapshot that the map is compared with. `None` without
        /// one.
        change: Option<Change>,
    },
    /// Everything else in the directory around the tile, which is too small to be shown by itself.
    #[serde(rename_all = "camelCase")]
    Smaller {
        /// How many entries of that directory it stands for.
        count: u32,
    },
}

/// Chooses the tiles for a map of a directory: the largest entries below it, whatever their depth, and
/// for every directory one tile for the rest. There are at most [`MAX_TILES`].
///
/// `since` is a snapshot to compare with. It changes what the tiles say, not which there are.
///
/// The directory itself comes first. The tiles in one directory come largest first, equal sizes by
/// name, and the tile for the rest comes after them.
///
/// Entries without a size have no area, so they are left out. Returns `None` if the scan has no
/// directory with this id.
#[must_use]
pub fn treemap(scan: &Scan, directory: NodeId, since: Option<&Since>) -> Option<Vec<Tile>> {
    let root = scan.tree.get(directory)?;
    (root.kind() == Kind::Directory).then(|| select(root, since, MAX_TILES))
}

/// What a shown directory holds that is not shown, so far.
#[derive(Default)]
struct Rest {
    count: u32,
    bytes: u64,
}

/// An entry that may be shown, because the directory around it is. The greatest one is shown first.
struct Candidate<'a> {
    node: NodeRef<'a>,
    /// Position of the tile of the directory around the entry.
    parent: u32,
}

impl Ord for Candidate<'_> {
    /// Ids differ between two scans of the same disk, so they must not decide. Names are unique in a
    /// directory, and the positions of the tiles depend only on what was shown before.
    fn cmp(&self, other: &Self) -> Ordering {
        self.node
            .allocated_bytes()
            .cmp(&other.node.allocated_bytes())
            .then_with(|| other.node.name().cmp(self.node.name()))
            .then_with(|| other.parent.cmp(&self.parent))
    }
}

impl PartialOrd for Candidate<'_> {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl PartialEq for Candidate<'_> {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}

impl Eq for Candidate<'_> {}

/// The tiles of a map and what may still be added to them.
struct Selection<'a> {
    tiles: Vec<Tile>,
    /// One for each tile, in the same order.
    rests: Vec<Rest>,
    candidates: BinaryHeap<Candidate<'a>>,
    /// Entries below this size are never shown by themselves.
    smallest_bytes: u64,
    since: Option<&'a Since>,
}

impl<'a> Selection<'a> {
    fn show(&mut self, parent: Option<u32>, node: NodeRef<'a>) {
        let position = u32::try_from(self.tiles.len()).unwrap_or(u32::MAX);
        let mut rest = Rest::default();
        for child in node.children().filter(|child| child.allocated_bytes() > 0) {
            rest.count += 1;
            rest.bytes = rest.bytes.saturating_add(child.allocated_bytes());
            if child.allocated_bytes() >= self.smallest_bytes {
                self.candidates.push(Candidate {
                    node: child,
                    parent: position,
                });
            }
        }
        self.rests.push(rest);
        self.tiles.push(Tile {
            parent,
            allocated_bytes: node.allocated_bytes(),
            content: TileContent::Item {
                id: node.id(),
                name: node.name().to_owned(),
                kind: node.kind(),
                file_count: node.file_count(),
                complete: node.is_complete(),
                change: self.since.and_then(|since| since.change(node)),
            },
        });
    }
}

/// Shows entries from the largest on, as long as at most `limit` tiles are needed. `limit` must be at
/// least 2.
fn select<'a>(root: NodeRef<'a>, since: Option<&'a Since>, limit: usize) -> Vec<Tile> {
    let mut selection = Selection {
        tiles: Vec::new(),
        rests: Vec::new(),
        candidates: BinaryHeap::new(),
        smallest_bytes: root.allocated_bytes().div_ceil(SMALLEST_SHARE),
        since,
    };
    selection.show(None, root);
    // Counts the tiles for the rest that are added at the end.
    let mut needed = 1 + usize::from(selection.rests[0].count > 0);

    while let Some(Candidate { node, parent }) = selection.candidates.pop() {
        let around = parent as usize;
        // A directory with contents also needs a tile for its rest. The last entry of a directory
        // makes the tile for the rest around it unnecessary.
        let has_contents = node.children().any(|child| child.allocated_bytes() > 0);
        let is_last = selection.rests[around].count == 1;
        let needed_with_it = needed + 1 + usize::from(has_contents) - usize::from(is_last);
        if needed_with_it > limit {
            // A smaller entry can still fit, so go on.
            continue;
        }
        needed = needed_with_it;
        let rest = &mut selection.rests[around];
        rest.count -= 1;
        rest.bytes = rest.bytes.saturating_sub(node.allocated_bytes());
        selection.show(Some(parent), node);
    }

    let mut tiles = selection.tiles;
    for (parent, rest) in (0..).zip(selection.rests) {
        if rest.count > 0 {
            tiles.push(Tile {
                parent: Some(parent),
                allocated_bytes: rest.bytes,
                content: TileContent::Smaller { count: rest.count },
            });
        }
    }
    tiles
}

#[cfg(test)]
mod tests {
    use std::collections::{HashMap, HashSet};

    use super::super::testing::{Fixture, entry, since};
    use super::*;

    /// A tile as a test reads it: the position of the directory around it, what it is called, and its
    /// size. The tile for the rest is called by the number of entries in it.
    fn summary(tiles: &[Tile]) -> Vec<(Option<u32>, String, u64)> {
        tiles
            .iter()
            .map(|tile| {
                let label = match &tile.content {
                    TileContent::Item { name, .. } => name.to_string_lossy().into_owned(),
                    TileContent::Smaller { count } => format!("+{count}"),
                };
                (tile.parent, label, tile.allocated_bytes)
            })
            .collect()
    }

    fn expected(rows: &[(Option<u32>, &str, u64)]) -> Vec<(Option<u32>, String, u64)> {
        rows.iter()
            .map(|&(parent, label, bytes)| (parent, label.to_owned(), bytes))
            .collect()
    }

    fn id_of(tile: &Tile) -> Option<NodeId> {
        match tile.content {
            TileContent::Item { id, .. } => Some(id),
            TileContent::Smaller { .. } => None,
        }
    }

    fn sized(node: NodeRef<'_>) -> Vec<NodeRef<'_>> {
        node.children()
            .filter(|child| child.allocated_bytes() > 0)
            .collect()
    }

    fn is_large_enough(node: NodeRef<'_>, root: NodeRef<'_>) -> bool {
        u128::from(node.allocated_bytes()) * u128::from(SMALLEST_SHARE)
            >= u128::from(root.allocated_bytes())
    }

    /// Fails if the tiles break one of the rules of a map.
    fn assert_rules(scan: &Scan, directory: NodeId, tiles: &[Tile], limit: usize) {
        let root = scan.tree.node(directory);
        assert!(tiles.len() <= limit, "{} tiles", tiles.len());
        assert_eq!((tiles[0].parent, id_of(&tiles[0])), (None, Some(directory)));

        let mut inside: HashMap<u32, Vec<&Tile>> = HashMap::new();
        for (position, tile) in tiles.iter().enumerate().skip(1) {
            let parent = tile.parent.unwrap();
            assert!((parent as usize) < position, "{tile:?}");
            inside.entry(parent).or_default().push(tile);
            if let Some(id) = id_of(tile) {
                let node = scan.tree.node(id);
                let holder = node.parent().unwrap().id();
                assert_eq!(Some(holder), id_of(&tiles[parent as usize]), "{tile:?}");
                assert_eq!(tile.allocated_bytes, node.allocated_bytes());
                assert!(tile.allocated_bytes > 0 && is_large_enough(node, root));
            }
        }

        let shown: HashSet<_> = tiles.iter().filter_map(id_of).collect();
        let smallest_shown = tiles[1..]
            .iter()
            .filter(|tile| id_of(tile).is_some())
            .map(|tile| tile.allocated_bytes)
            .min();
        for (position, tile) in (0..).zip(tiles) {
            let Some(id) = id_of(tile) else {
                assert!(!inside.contains_key(&position), "{tile:?}");
                continue;
            };
            let children = sized(scan.tree.node(id));
            let within = inside.remove(&position).unwrap_or_default();
            assert_eq!(within.is_empty(), children.is_empty(), "{tile:?}");
            let total = |sizes: &mut dyn Iterator<Item = u64>| sizes.fold(0, u64::saturating_add);
            assert_eq!(
                total(&mut within.iter().map(|tile| tile.allocated_bytes)),
                total(&mut children.iter().map(|child| child.allocated_bytes())),
                "{tile:?}"
            );

            let items = within.iter().take_while(|tile| id_of(tile).is_some());
            let order: Vec<_> = items
                .map(|tile| {
                    let node = scan.tree.node(id_of(tile).unwrap());
                    (u64::MAX - tile.allocated_bytes, node.name())
                })
                .collect();
            assert!(order.is_sorted(), "{order:?}");
            let hidden = children.iter().filter(|child| !shown.contains(&child.id()));
            let hidden: Vec<_> = hidden.collect();
            match within[order.len()..] {
                [] => assert!(hidden.is_empty(), "{tile:?}"),
                [rest] => {
                    let count = u32::try_from(hidden.len()).unwrap();
                    assert_eq!(rest.content, TileContent::Smaller { count });
                    assert!(count > 0);
                }
                _ => panic!("the tile for the rest is not the last one: {within:?}"),
            }

            // Nothing that was left out, is larger than a shown entry and would still fit.
            for &child in &hidden {
                if is_large_enough(*child, root)
                    && smallest_shown.is_some_and(|bytes| child.allocated_bytes() > bytes)
                {
                    let with_it = tiles.len() + 1 + usize::from(!sized(*child).is_empty())
                        - usize::from(hidden.len() == 1);
                    assert!(with_it > limit, "{:?} is missing", child.path());
                }
            }
        }
    }

    /// The same choice made in the plainest way: look at everything again for every tile.
    fn slow_items(root: NodeRef<'_>, limit: usize) -> Vec<NodeId> {
        let mut shown = vec![root];
        loop {
            let ids: HashSet<_> = shown.iter().map(|node| node.id()).collect();
            let hidden = |node: NodeRef<'_>| {
                sized(node)
                    .iter()
                    .filter(|child| !ids.contains(&child.id()))
                    .count()
            };
            let needed = shown.len() + shown.iter().filter(|node| hidden(**node) > 0).count();
            let next = shown
                .iter()
                .enumerate()
                .flat_map(|(position, node)| {
                    sized(*node).into_iter().map(move |child| (position, child))
                })
                .filter(|&(position, child)| {
                    !ids.contains(&child.id())
                        && is_large_enough(child, root)
                        && needed + 1 + usize::from(!sized(child).is_empty())
                            - usize::from(hidden(shown[position]) == 1)
                            <= limit
                })
                .min_by_key(|&(position, child)| {
                    (u64::MAX - child.allocated_bytes(), child.name(), position)
                });
            let Some((_, child)) = next else {
                return ids_in_order(&shown);
            };
            shown.push(child);
        }
    }

    fn ids_in_order(nodes: &[NodeRef<'_>]) -> Vec<NodeId> {
        nodes.iter().map(|node| node.id()).collect()
    }

    /// An entry of a tree that can be built in more than one order.
    struct Planned {
        /// Position of the directory in the plan. The scanned directory is 0 and is not in it.
        parent: usize,
        depth: usize,
        name: String,
        kind: Kind,
        bytes: u64,
    }

    fn build(plan: &[Planned], backwards: bool) -> Scan {
        let mut order: Vec<_> = (0..plan.len()).collect();
        if backwards {
            order.reverse();
        }
        order.sort_by_key(|&index| plan[index].depth);
        let mut fixture = Fixture::new();
        let mut ids = vec![NodeId::ROOT; plan.len() + 1];
        for index in order {
            let planned = &plan[index];
            ids[index + 1] = fixture.add(
                ids[planned.parent],
                planned.name.as_ref(),
                &entry(planned.kind, planned.bytes),
            );
        }
        fixture.finish()
    }

    /// Xorshift, which is random enough to vary the shape of a tree.
    struct Random(u64);

    impl Random {
        fn below(&mut self, limit: u64) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0 % limit
        }
    }

    /// Few names and sizes, so that ties are common.
    fn random_plan(random: &mut Random) -> Vec<Planned> {
        let mut plan: Vec<Planned> = Vec::new();
        let mut directories = vec![(0, 0)];
        let mut names = HashSet::new();
        for _ in 0..random.below(60) {
            let choice = usize::try_from(random.below(directories.len() as u64)).unwrap();
            let (parent, depth) = directories[choice];
            let name = format!("n{}", random.below(12));
            if !names.insert((parent, name.clone())) {
                continue;
            }
            let kind = if random.below(3) == 0 {
                Kind::Directory
            } else {
                Kind::File
            };
            let sizes = [0, 1, 7, 7, 100, 100, 5_000, 3_000_000];
            let bytes = sizes[usize::try_from(random.below(8)).unwrap()];
            plan.push(Planned {
                parent,
                depth: depth + 1,
                name,
                kind,
                bytes,
            });
            if kind == Kind::Directory {
                directories.push((plan.len(), depth + 1));
            }
        }
        plan
    }

    #[test]
    fn random_trees_follow_the_rules_in_any_order() {
        let mut random = Random(0x2545_f491_4f6c_dd1d);
        for _ in 0..400 {
            let plan = random_plan(&mut random);
            let limit = 2 + usize::try_from(random.below(30)).unwrap();
            let scan = build(&plan, false);
            let tiles = select(scan.tree.root(), None, limit);

            assert_rules(&scan, NodeId::ROOT, &tiles, limit);
            let items: Vec<_> = tiles.iter().filter_map(id_of).collect();
            assert_eq!(items, slow_items(scan.tree.root(), limit));

            let other = build(&plan, true);
            assert_eq!(
                summary(&tiles),
                summary(&select(other.tree.root(), None, limit))
            );
        }
    }

    fn change_of(tile: &Tile) -> Option<Change> {
        match tile.content {
            TileContent::Item { change, .. } => change,
            TileContent::Smaller { .. } => None,
        }
    }

    #[test]
    fn a_snapshot_changes_what_the_tiles_say_and_not_which_there_are() {
        let mut random = Random(0x9e37_79b9_7f4a_7c15);
        for _ in 0..10 {
            let after = build(&random_plan(&mut random), false);
            let since = since(&build(&random_plan(&mut random), false), &after);
            let limit = 2 + usize::try_from(random.below(30)).unwrap();

            let plain = select(after.tree.root(), None, limit);
            let mut compared = select(after.tree.root(), Some(&since), limit);
            assert!(plain.iter().all(|tile| change_of(tile).is_none()));
            for tile in &mut compared {
                if let TileContent::Item { id, change, .. } = &mut tile.content {
                    assert!(change.is_some(), "{tile:?}");
                    assert_eq!(*change, since.change(after.tree.node(*id)));
                    *change = None;
                }
            }
            assert_eq!(compared, plain);
        }
    }

    #[test]
    fn the_largest_entries_are_shown_whatever_their_depth() {
        let mut fixture = Fixture::new();
        let own_blocks = entry(Kind::Directory, 100);
        let lab = fixture.add(NodeId::ROOT, "ml-lab".as_ref(), &own_blocks);
        let models = fixture.directory(lab, "models");
        fixture.file(models, "llama", 500_000);
        fixture.file(models, "config", 1);
        let app = fixture.directory(NodeId::ROOT, "web-app");
        fixture.file(app, "bundle", 300_000);
        fixture.file(NodeId::ROOT, "video", 400_000);
        fixture.mount_point(NodeId::ROOT, "disk");
        fixture.file(NodeId::ROOT, "empty", 0);
        let scan = fixture.finish();

        let tiles = treemap(&scan, NodeId::ROOT, None).unwrap();
        assert_eq!(
            summary(&tiles),
            expected(&[
                (None, "/data", 1_200_101),
                (Some(0), "ml-lab", 500_101),
                (Some(1), "models", 500_001),
                (Some(2), "llama", 500_000),
                (Some(0), "video", 400_000),
                (Some(0), "web-app", 300_000),
                (Some(5), "bundle", 300_000),
                (Some(2), "+1", 1),
            ])
        );
        assert_rules(&scan, NodeId::ROOT, &tiles, MAX_TILES);

        let tiles = treemap(&scan, models, None).unwrap();
        assert_eq!(
            summary(&tiles),
            expected(&[
                (None, "models", 500_001),
                (Some(0), "llama", 500_000),
                (Some(0), "+1", 1),
            ])
        );
    }

    #[test]
    fn an_entry_below_the_smallest_share_is_not_shown_by_itself() {
        let mut fixture = Fixture::new();
        fixture.file(NodeId::ROOT, "large", 2 * SMALLEST_SHARE - 3);
        fixture.file(NodeId::ROOT, "enough", 2);
        fixture.file(NodeId::ROOT, "tiny", 1);
        let scan = fixture.finish();

        let tiles = treemap(&scan, NodeId::ROOT, None).unwrap();
        assert_eq!(
            summary(&tiles)[1..],
            expected(&[
                (Some(0), "large", 2 * SMALLEST_SHARE - 3),
                (Some(0), "enough", 2),
                (Some(0), "+1", 1),
            ])
        );
    }

    #[test]
    fn many_equal_files_fill_the_map_by_name() {
        let mut fixture = Fixture::new();
        for number in (0..5000).rev() {
            fixture.file(NodeId::ROOT, &format!("{number:04}"), 1);
        }
        let scan = fixture.finish();

        let tiles = treemap(&scan, NodeId::ROOT, None).unwrap();
        assert_eq!(tiles.len(), MAX_TILES);
        assert_rules(&scan, NodeId::ROOT, &tiles, MAX_TILES);
        let summary = summary(&tiles);
        assert_eq!(summary[1].1, "0000");
        assert_eq!(summary[MAX_TILES - 2].1, "1997");
        assert_eq!(summary[MAX_TILES - 1], (Some(0), "+3002".to_owned(), 3002));
    }

    #[test]
    fn a_deep_chain_is_shown_as_far_as_the_map_reaches() {
        let mut fixture = Fixture::new();
        let mut deepest = NodeId::ROOT;
        for _ in 0..10_000 {
            deepest = fixture.directory(deepest, "d");
        }
        fixture.file(deepest, "file", 1);
        let scan = fixture.finish();

        let tiles = treemap(&scan, NodeId::ROOT, None).unwrap();
        assert_eq!(tiles.len(), MAX_TILES);
        assert_rules(&scan, NodeId::ROOT, &tiles, MAX_TILES);
    }

    /// The last entry of a directory takes the place of the tile for its rest.
    #[test]
    fn a_full_map_still_takes_an_entry_that_needs_no_more_tiles() {
        let mut fixture = Fixture::new();
        let app = fixture.directory(NodeId::ROOT, "web-app");
        fixture.file(app, "bundle", 10);
        let scan = fixture.finish();

        let tiles = select(scan.tree.root(), None, 3);
        assert_eq!(
            summary(&tiles)[1..],
            expected(&[(Some(0), "web-app", 10), (Some(1), "bundle", 10)])
        );
    }

    #[test]
    fn equal_names_in_different_directories_do_not_depend_on_the_order_of_the_scan() {
        let projects = ["web-app", "ml-lab", "api", "docs"];
        let mut plan = Vec::new();
        for (index, project) in projects.into_iter().enumerate() {
            plan.push(Planned {
                parent: 0,
                depth: 1,
                name: project.to_owned(),
                kind: Kind::Directory,
                bytes: 0,
            });
            plan.push(Planned {
                parent: 2 * index + 1,
                depth: 2,
                name: "node_modules".to_owned(),
                kind: Kind::File,
                bytes: 50,
            });
        }
        let (one, other) = (build(&plan, false), build(&plan, true));

        for limit in 2..=10 {
            assert_eq!(
                summary(&select(one.tree.root(), None, limit)),
                summary(&select(other.tree.root(), None, limit)),
                "{limit}"
            );
        }
    }

    #[test]
    fn a_directory_without_anything_of_a_size_is_one_tile() {
        let mut fixture = Fixture::new();
        let empty = fixture.directory(NodeId::ROOT, "empty");
        let unmeasured = fixture.directory(NodeId::ROOT, "unmeasured");
        fixture.mount_point(unmeasured, "disk");
        fixture.file(unmeasured, "nothing", 0);
        let scan = fixture.finish();

        for directory in [NodeId::ROOT, empty, unmeasured] {
            let tiles = treemap(&scan, directory, None).unwrap();
            assert_eq!(tiles.len(), 1, "{tiles:?}");
        }
    }

    #[test]
    fn only_a_directory_of_the_scan_has_a_map() {
        let mut fixture = Fixture::new();
        let file = fixture.file(NodeId::ROOT, "video", 5);
        let scan = fixture.finish();
        let mut larger = Fixture::new();
        larger.file(NodeId::ROOT, "one", 1);
        let missing = larger.file(NodeId::ROOT, "two", 1);

        assert_eq!(treemap(&scan, file, None), None);
        assert_eq!(treemap(&scan, missing, None), None);
    }

    #[test]
    fn a_directory_that_could_not_be_read_completely_is_marked() {
        let mut fixture = Fixture::new();
        let locked = fixture.directory(NodeId::ROOT, "locked");
        fixture.file(locked, "seen", 1);
        fixture.mark_unreadable(locked);
        let scan = fixture.finish();

        let tiles = treemap(&scan, NodeId::ROOT, None).unwrap();
        let complete: Vec<_> = tiles
            .iter()
            .map(|tile| match tile.content {
                TileContent::Item { complete, .. } => complete,
                TileContent::Smaller { .. } => panic!("{tile:?}"),
            })
            .collect();
        assert_eq!(complete, [false, false, true]);
    }
}
