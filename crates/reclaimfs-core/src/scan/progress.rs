//! When to report progress, and how far a scan is.

use std::time::{Duration, Instant};

/// Shortest time between two progress reports.
const INTERVAL: Duration = Duration::from_millis(100);

/// The clock is read once for this many entries, because reading it for each one costs time.
const ENTRIES_PER_CLOCK_CHECK: u32 = 32;

/// Spaces out the reports that follow the first one.
pub(super) struct Throttle {
    last: Instant,
    unchecked: u32,
}

impl Throttle {
    /// `first` is when the first report was made.
    pub(super) fn new(first: Instant) -> Self {
        Self {
            last: first,
            unchecked: 0,
        }
    }

    /// Called for every entry. Says whether a report is due.
    pub(super) fn is_due(&mut self, now: impl FnOnce() -> Instant) -> bool {
        self.unchecked += 1;
        if self.unchecked < ENTRIES_PER_CLOCK_CHECK {
            return false;
        }
        self.unchecked = 0;
        let now = now();
        let is_due = now.duration_since(self.last) >= INTERVAL;
        if is_due {
            self.last = now;
        }
        is_due
    }
}

/// The number of inodes in use, from the counts that `statvfs` gives. Filesystems that create inodes
/// as they go, such as Btrfs, report zeros.
pub(super) fn used_inodes(total: u64, free: u64) -> Option<u64> {
    total.checked_sub(free).filter(|&used| used > 0)
}

/// Share of a filesystem that `entries` are, if it is known how many it holds.
pub(super) fn fraction(entries: u64, used_inodes: Option<u64>) -> Option<f64> {
    #[expect(
        clippy::cast_precision_loss,
        reason = "a progress bar does not need every digit"
    )]
    used_inodes.map(|used| (entries as f64 / used as f64).min(1.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Feeds one clock check worth of entries, all at the time `now`.
    fn batch(throttle: &mut Throttle, now: Instant) -> bool {
        let mut due = false;
        for _ in 0..ENTRIES_PER_CLOCK_CHECK {
            due |= throttle.is_due(|| now);
        }
        due
    }

    #[test]
    fn reports_are_at_least_the_interval_apart() {
        let start = Instant::now();
        let mut throttle = Throttle::new(start);
        let at = |milliseconds| start + Duration::from_millis(milliseconds);
        assert!(!batch(&mut throttle, at(99)));
        assert!(batch(&mut throttle, at(150)));
        assert!(!batch(&mut throttle, at(249)));
        assert!(batch(&mut throttle, at(250)));
    }

    #[test]
    fn the_clock_is_not_read_for_every_entry() {
        let start = Instant::now();
        let mut throttle = Throttle::new(start);
        let mut reads = 0;
        for _ in 0..ENTRIES_PER_CLOCK_CHECK * 3 {
            throttle.is_due(|| {
                reads += 1;
                start
            });
        }
        assert_eq!(reads, 3);
    }

    #[test]
    fn the_fraction_needs_a_plausible_inode_count() {
        assert_eq!(used_inodes(100, 60), Some(40));
        assert_eq!(used_inodes(0, 0), None);
        assert_eq!(used_inodes(100, 100), None);
        assert_eq!(used_inodes(10, 20), None);

        assert_eq!(fraction(10, Some(40)), Some(0.25));
        assert_eq!(fraction(41, Some(40)), Some(1.0));
        assert_eq!(fraction(10, None), None);
    }
}
