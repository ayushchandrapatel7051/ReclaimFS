//! Threads that work through a list, and hand what they found to the calling thread.

use std::io;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{RecvTimeoutError, sync_channel};
use std::thread;
use std::time::Duration;

use crate::scan::CancelToken;

use super::SearchError;

/// Results that can wait for the calling thread, for each thread. More would only use memory.
const WAITING: usize = 16;

/// Runs `work` for every job on up to `threads` threads. `scratch` is what a thread keeps from one job
/// to the next.
///
/// `receive` runs on the calling thread: with each job and its result, in no particular order, and with
/// `None` if nothing arrived within `patience`. Once `cancel` is set, no more jobs are started, and the
/// results of those that were are still received.
pub(super) fn work_through<J: Sync, R: Send, S: Default>(
    threads: usize,
    jobs: &[J],
    cancel: &CancelToken,
    patience: Duration,
    work: impl Fn(&J, &mut S) -> R + Sync,
    mut receive: impl FnMut(Option<(&J, R)>),
) -> Result<(), SearchError> {
    let threads = threads.clamp(1, jobs.len().max(1));
    let next = AtomicUsize::new(0);
    thread::scope(|scope| {
        // Lives in this closure, so that no thread waits for it after an early return.
        let (sender, receiver) = sync_channel(threads.saturating_mul(WAITING));
        let mut running = Vec::with_capacity(threads);
        for _ in 0..threads {
            let sender = sender.clone();
            let (next, work) = (&next, &work);
            let thread = thread::Builder::new()
                .spawn_scoped(scope, move || {
                    let mut scratch = S::default();
                    while !cancel.is_cancelled() {
                        let Some(job) = jobs.get(next.fetch_add(1, Ordering::Relaxed)) else {
                            break;
                        };
                        if sender.send((job, work(job, &mut scratch))).is_err() {
                            break;
                        }
                    }
                })
                .map_err(SearchError::Worker)?;
            running.push(thread);
        }
        drop(sender);

        loop {
            match receiver.recv_timeout(patience) {
                Ok(found) => receive(Some(found)),
                Err(RecvTimeoutError::Timeout) => receive(None),
                // Every thread has ended.
                Err(RecvTimeoutError::Disconnected) => break,
            }
        }
        let mut result = Ok(());
        for thread in running {
            if thread.join().is_err() {
                result = Err(SearchError::Worker(io::Error::other("a thread panicked")));
            }
        }
        result
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const PATIENCE: Duration = Duration::from_millis(1);

    #[test]
    fn every_job_is_done_once_with_any_number_of_threads() {
        let jobs: Vec<u64> = (0..500).collect();
        for threads in [0, 1, 3, 64] {
            let mut sum = 0;
            let cancel = CancelToken::default();
            let double = |job: &u64, (): &mut ()| job * 2;
            work_through(threads, &jobs, &cancel, PATIENCE, double, |found| {
                sum += found.map_or(0, |(_, result)| result);
            })
            .unwrap();
            assert_eq!(sum, 499 * 500, "{threads} threads");
        }
    }

    #[test]
    fn a_thread_that_panics_is_an_error_and_nothing_hangs() {
        let jobs: Vec<u64> = (0..500).collect();
        for threads in [1, 4] {
            let work = |job: &u64, (): &mut ()| assert_ne!(*job, 100, "made to fail");
            let cancel = CancelToken::default();
            let result = work_through(threads, &jobs, &cancel, PATIENCE, work, |_| {});
            assert!(matches!(result, Err(SearchError::Worker(_))));
        }
    }
}
