//! Which directories and files explain a growth or a loss.

use super::tree::{Tree, When};
use super::{Growth, largest};
use crate::tree::Kind;

/// The most rows that explain a growth or a loss.
const MAX_ROWS: usize = 10;

/// What is less than this part of the whole change gets no row.
const SMALLEST_PART: u64 = 20;

/// The rows that explain a change. `changes` says by how much each entry changed, with what is in it.
///
/// The rule: from the scanned directory down, everything that makes up at least a twentieth of the
/// whole change is looked into. A directory in which nothing is that large gets one row for all of
/// it. A directory with such entries gets a row for the rest only if the rest is that large itself.
/// So growth deep inside a tree is named where it happened, and many small changes all over a
/// directory are one row. No byte is in two rows.
pub(super) fn explain(tree: &Tree, changes: &[u64]) -> Vec<Growth> {
    let total = changes.first().copied().unwrap_or_default();
    if total == 0 {
        return Vec::new();
    }
    let worth_a_row = total.div_ceil(SMALLEST_PART);
    let mut children = vec![Vec::new(); tree.len()];
    for (at, &change) in changes.iter().enumerate() {
        if let Some(parent) = tree.parent(at)
            && change >= worth_a_row
        {
            children[parent].push(at);
        }
    }
    // Each with its bytes, and whether it is about the rest of a directory.
    let mut found = Vec::new();
    let mut open = vec![0];
    while let Some(at) = open.pop() {
        let heavy = std::mem::take(&mut children[at]);
        if heavy.is_empty() {
            found.push((changes[at], (at, false)));
            continue;
        }
        let explained: u64 = heavy.iter().map(|&child| changes[child]).sum();
        let rest = changes[at].saturating_sub(explained);
        if rest >= worth_a_row {
            found.push((rest, (at, true)));
        }
        open.extend(heavy);
    }
    largest(found, MAX_ROWS, |&(at, _)| tree.path(at))
        .into_iter()
        .map(|(bytes, path, (at, is_rest))| Growth {
            path,
            kind: if tree.is_directory(at) {
                Kind::Directory
            } else {
                Kind::File
            },
            bytes,
            before_bytes: tree.recorded(at, When::Before),
            after_bytes: tree.recorded(at, When::After),
            is_rest,
            exact: tree.is_exact(at),
        })
        .collect()
}
