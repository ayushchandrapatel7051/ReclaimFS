//! Which snapshots go. Only decides, the database does the rest.
//!
//! Days, weeks and months are fixed blocks of Unix time, not counted from the present. So a snapshot
//! that is the newest of its block stays the newest, and thinning out every day leaves the same as
//! thinning out once.

use std::collections::{HashMap, HashSet};

const DAY: i64 = 24 * 60 * 60;
const WEEK: i64 = 7 * DAY;
const MONTH: i64 = 30 * DAY;

/// Up to this age everything stays.
const ALL_FOR: i64 = 2 * DAY;
/// Up to this age the newest of each day stays.
const DAILY_FOR: i64 = 14 * DAY;
/// Up to this age the newest of each week stays.
const WEEKLY_FOR: i64 = 12 * WEEK;
/// Up to this age the newest of each 30 days stays. Older ones go.
const MONTHLY_FOR: i64 = 12 * MONTH;
/// So many of each series stay, however old they are. Whoever scans a folder again after two years
/// wants to know what has changed since the last time.
const NEWEST: usize = 2;

/// What the decision needs to know of a snapshot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Candidate {
    pub(super) id: i64,
    /// In Unix seconds.
    pub(super) taken_at: i64,
    pub(super) pinned: bool,
}

/// The snapshots of one series that are too many at `now`. Pinned ones are never among them.
///
/// A snapshot from after `now` was taken while the clock was wrong. It stays, and it does not stand
/// for its day, week or month, so no other one goes because of it.
pub(super) fn outdated(series: &[Candidate], now: i64) -> Vec<i64> {
    let mut newest_first: Vec<Candidate> = series
        .iter()
        .copied()
        .filter(|snapshot| snapshot.taken_at <= now)
        .collect();
    newest_first.sort_unstable_by_key(|snapshot| (snapshot.taken_at, snapshot.id));
    newest_first.reverse();

    let mut days = HashSet::new();
    let mut weeks = HashSet::new();
    let mut months = HashSet::new();
    let mut outdated = Vec::new();
    for (newer, snapshot) in newest_first.into_iter().enumerate() {
        let block = |length| snapshot.taken_at.div_euclid(length);
        let newest_of_day = days.insert(block(DAY));
        let newest_of_week = weeks.insert(block(WEEK));
        // Weeks do not fit into blocks of 30 days. Only what was the newest of its week is still there
        // when its month counts, so only such a one can stand for the month.
        let newest_of_month = newest_of_week && months.insert(block(MONTH));
        let age = now.saturating_sub(snapshot.taken_at);
        let stays = if newer < NEWEST || age <= ALL_FOR {
            true
        } else if age <= DAILY_FOR {
            newest_of_day
        } else if age <= WEEKLY_FOR {
            newest_of_week
        } else {
            age <= MONTHLY_FOR && newest_of_month
        };
        if !stays && !snapshot.pinned {
            outdated.push(snapshot.id);
        }
    }
    outdated
}

/// A snapshot for the limit of the whole database.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Weighed {
    pub(super) series: i64,
    pub(super) snapshot: Candidate,
    /// How many rows it has.
    pub(super) entries: u64,
}

/// The snapshots that have to go so that there are at most `limit` rows: the oldest first. Pinned
/// ones, the two newest of each series and `saved` stay, also if there are more rows then.
pub(super) fn over_limit(all: &[Weighed], saved: i64, limit: u64) -> Vec<i64> {
    let mut oldest_first = all.to_vec();
    oldest_first.sort_unstable_by_key(|it| (it.snapshot.taken_at, it.snapshot.id));
    let mut newer: HashMap<i64, usize> = HashMap::new();
    let mut may_go: Vec<&Weighed> = oldest_first
        .iter()
        .rev()
        .filter(|it| {
            let newer = newer.entry(it.series).or_default();
            *newer += 1;
            *newer > NEWEST && !it.snapshot.pinned && it.snapshot.id != saved
        })
        .collect();

    let mut rows = all
        .iter()
        .fold(0_u64, |sum, it| sum.saturating_add(it.entries));
    let mut go = Vec::new();
    while rows > limit {
        let Some(oldest) = may_go.pop() else {
            break;
        };
        rows = rows.saturating_sub(oldest.entries);
        go.push(oldest.snapshot.id);
    }
    go
}

#[cfg(test)]
mod tests;
