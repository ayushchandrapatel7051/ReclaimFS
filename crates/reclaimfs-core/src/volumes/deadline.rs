//! Runs measurements that may never return, and waits for all of them with one time limit.
//!
//! A thread that hangs in a system call cannot be stopped, so it is left behind. It is remembered
//! until it ends, so that asking again does not leave one more thread behind every time.

use std::collections::BTreeMap;
use std::io;
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

type Task = Box<dyn FnOnce() + Send>;

/// The measurements that are still running, one for every key at most.
pub(super) struct Measurements<K, V> {
    running: Mutex<BTreeMap<K, Arc<Slot<V>>>>,
    spawn: fn(Task) -> io::Result<()>,
}

/// Where a measurement leaves its result for everyone who waits for it.
struct Slot<V> {
    result: Mutex<Option<V>>,
    ready: Condvar,
}

fn spawn_thread(task: Task) -> io::Result<()> {
    thread::Builder::new()
        .name("reclaimfs-measure".to_owned())
        .spawn(task)
        .map(drop)
}

impl<K, V> Measurements<K, V>
where
    K: Ord + Copy + Send + 'static,
    V: Clone + Send + 'static,
{
    pub(super) const fn new() -> Self {
        Self {
            running: Mutex::new(BTreeMap::new()),
            spawn: spawn_thread,
        }
    }

    /// Runs all measurements at the same time and returns their results in the same order, after
    /// `limit` at the latest. `None` stands for a measurement that did not end in time, an error for
    /// one that could not be started.
    ///
    /// If an earlier measurement with the same key is still running, its result is awaited instead
    /// of starting another one.
    pub(super) fn run<F>(
        &'static self,
        measurements: impl IntoIterator<Item = (K, F)>,
        limit: Duration,
    ) -> Vec<io::Result<Option<V>>>
    where
        F: FnOnce() -> V + Send + 'static,
    {
        let started = Instant::now();
        let slots: Vec<_> = measurements
            .into_iter()
            .map(|(key, measure)| self.start(key, measure))
            .collect();
        slots
            .into_iter()
            .map(|slot| slot.map(|slot| slot.wait(limit.saturating_sub(started.elapsed()))))
            .collect()
    }

    fn start<F>(&'static self, key: K, measure: F) -> io::Result<Arc<Slot<V>>>
    where
        F: FnOnce() -> V + Send + 'static,
    {
        let mut running = self.running.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(slot) = running.get(&key) {
            return Ok(Arc::clone(slot));
        }
        let slot = Arc::new(Slot {
            result: Mutex::new(None),
            ready: Condvar::new(),
        });
        let filled = Arc::clone(&slot);
        // The new thread cannot remove its key before it is added, because the lock is still held.
        (self.spawn)(Box::new(move || {
            let result = measure();
            // Removed first, so that whoever has seen the result gets a new measurement next time.
            self.running
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .remove(&key);
            *filled.result.lock().unwrap_or_else(PoisonError::into_inner) = Some(result);
            filled.ready.notify_all();
        }))?;
        running.insert(key, Arc::clone(&slot));
        Ok(slot)
    }
}

impl<V: Clone> Slot<V> {
    fn wait(&self, limit: Duration) -> Option<V> {
        let result = self.result.lock().unwrap_or_else(PoisonError::into_inner);
        let (result, _) = self
            .ready
            .wait_timeout_while(result, limit, |result| result.is_none())
            .unwrap_or_else(PoisonError::into_inner);
        result.clone()
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Barrier;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::mpsc::{self, Receiver, Sender};

    use super::*;

    /// Long enough that a measurement which does end is never taken for a hanging one.
    const PATIENT: Duration = Duration::from_secs(30);
    /// For measurements that are meant to hang.
    const SHORT: Duration = Duration::from_millis(50);

    type Measure = Box<dyn FnOnce() -> u32 + Send>;

    fn measurements() -> &'static Measurements<u8, u32> {
        Box::leak(Box::new(Measurements::new()))
    }

    /// A measurement that counts its starts and then blocks until the sender is dropped.
    fn blocked(starts: &Arc<AtomicUsize>, result: u32) -> (Sender<()>, Measure) {
        let (release, released): (Sender<()>, Receiver<()>) = mpsc::channel();
        let starts = Arc::clone(starts);
        let measure = move || {
            starts.fetch_add(1, Ordering::SeqCst);
            released.recv().ok();
            result
        };
        (release, Box::new(measure))
    }

    fn ready(result: u32) -> Measure {
        Box::new(move || result)
    }

    fn results(found: Vec<io::Result<Option<u32>>>) -> Vec<Option<u32>> {
        found.into_iter().map(Result::unwrap).collect()
    }

    fn wait_until_idle(measurements: &Measurements<u8, u32>) {
        let started = Instant::now();
        while !measurements.running.lock().unwrap().is_empty() {
            assert!(started.elapsed() < PATIENT, "a measurement did not end");
            thread::sleep(Duration::from_millis(1));
        }
    }

    #[test]
    fn what_answers_is_returned_next_to_what_does_not() {
        let (_release, hanging) = blocked(&Arc::default(), 2);
        let found = measurements().run([(1, ready(1)), (2, hanging), (3, ready(3))], SHORT);
        assert_eq!(results(found), [Some(1), None, Some(3)]);
    }

    #[test]
    fn measurements_run_at_the_same_time() {
        let barrier = Arc::new(Barrier::new(3));
        let jobs = (0..3).map(|key| {
            let barrier = Arc::clone(&barrier);
            let measure = move || {
                barrier.wait();
                u32::from(key)
            };
            (key, measure)
        });
        let found = measurements().run(jobs, PATIENT);
        assert_eq!(results(found), [Some(0), Some(1), Some(2)]);
    }

    #[test]
    fn several_hanging_measurements_share_one_time_limit() {
        let limit = Duration::from_millis(500);
        let (releases, jobs): (Vec<_>, Vec<_>) = (0..4)
            .map(|key| {
                let (release, measure) = blocked(&Arc::default(), 0);
                (release, (key, measure))
            })
            .unzip();
        let started = Instant::now();
        let found = measurements().run(jobs, limit);
        let elapsed = started.elapsed();
        assert_eq!(results(found), [None; 4]);
        assert!(elapsed >= limit && elapsed < limit * 3, "{elapsed:?}");
        drop(releases);
    }

    #[test]
    fn nothing_new_is_started_while_a_measurement_hangs() {
        let measurements = measurements();
        let starts = Arc::default();
        let (release, first) = blocked(&starts, 1);
        assert_eq!(results(measurements.run([(1, first)], SHORT)), [None]);

        let (_unused, second) = blocked(&starts, 2);
        assert_eq!(results(measurements.run([(1, second)], SHORT)), [None]);
        assert_eq!(starts.load(Ordering::SeqCst), 1);

        // It measures again once the old thread has ended.
        drop(release);
        wait_until_idle(measurements);
        let found = measurements.run([(1, ready(3))], PATIENT);
        assert_eq!(results(found), [Some(3)]);
    }

    #[test]
    fn a_second_caller_gets_the_result_of_the_running_measurement() {
        let measurements = measurements();
        let starts = Arc::default();
        let (release, first) = blocked(&starts, 1);
        assert_eq!(results(measurements.run([(1, first)], SHORT)), [None]);

        let (_unused, second) = blocked(&starts, 2);
        let waiting = thread::spawn(move || measurements.run([(1, second)], PATIENT));
        // Releases the first one only after the second caller has found it.
        let slot = Arc::clone(&measurements.running.lock().unwrap()[&1]);
        let started = Instant::now();
        while Arc::strong_count(&slot) < 4 {
            assert!(
                started.elapsed() < SHORT * 100,
                "the second caller did not join"
            );
            thread::sleep(Duration::from_millis(1));
        }
        drop(release);
        assert_eq!(results(waiting.join().unwrap()), [Some(1)]);
        assert_eq!(starts.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn a_thread_that_cannot_start_is_an_error_and_is_tried_again() {
        let measurements: &Measurements<u8, u32> = Box::leak(Box::new(Measurements {
            running: Mutex::default(),
            spawn: |_| Err(io::Error::other("no more threads")),
        }));
        let found = measurements.run([(1, ready(1))], PATIENT);
        assert_eq!(
            found[0].as_ref().unwrap_err().to_string(),
            "no more threads"
        );
        assert!(measurements.running.lock().unwrap().is_empty());
    }
}
