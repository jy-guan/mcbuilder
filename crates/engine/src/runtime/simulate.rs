//! Many runs on several threads, with the same result on any number of them.

use std::fmt;
use std::num::NonZeroUsize;
use std::panic;
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;

use super::run::Snapshot;
use super::{Game, PolicyId};
use crate::error::Error;

/// Runs folded together by one thread. It must not depend on the number of
/// threads, since it decides the order in which floating-point sums are added.
const CHUNK: u64 = 1024;

/// The first run that failed, and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failure {
    /// The lowest number of a failing run.
    pub run: u64,
    /// What went wrong in it.
    pub error: Error,
}

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "run {}: {}", self.run, self.error)
    }
}

impl std::error::Error for Failure {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(&self.error)
    }
}

/// What one thread has done.
struct Work<T> {
    /// The result of each chunk, with its number.
    chunks: Vec<(u64, T)>,
    failures: Vec<Failure>,
}

impl Game {
    /// Simulates runs 0 to `runs - 1` of a policy, as in [`Game::start`], and
    /// collects their results.
    ///
    /// Runs are taken in chunks of fixed size. Each chunk starts from `init`,
    /// `each` adds every finished run to it in order, and `merge` then adds the
    /// chunks, in order, to another `init`. So the result, floating-point sums
    /// included, is the same on any number of threads.
    #[allow(clippy::too_many_arguments)]
    pub fn simulate<T: Send>(
        &self,
        policy: Option<PolicyId>,
        seed: u64,
        runs: u64,
        threads: NonZeroUsize,
        init: impl Fn() -> T + Sync,
        each: impl Fn(&mut T, &Snapshot) + Sync,
        merge: impl Fn(&mut T, T),
    ) -> Result<T, Failure> {
        let chunks = runs.div_ceil(CHUNK);
        let next = AtomicU64::new(0);
        // The lowest failing run so far. Runs above it are not needed.
        let lowest = AtomicU64::new(u64::MAX);

        let work = || {
            let mut work = Work {
                chunks: Vec::new(),
                failures: Vec::new(),
            };
            let mut run = self.start(policy, seed, 0);
            run.keep_apart();
            loop {
                let chunk = next.fetch_add(1, Ordering::Relaxed);
                // Chunks are taken in order, so every chunk before this one is
                // taken, and a thread that stops here leaves no lower run out.
                if chunk >= chunks || chunk * CHUNK > lowest.load(Ordering::Relaxed) {
                    return work;
                }
                let first = chunk * CHUNK;
                let mut result = init();
                for number in first..first.saturating_add(CHUNK).min(runs) {
                    if number > lowest.load(Ordering::Relaxed) {
                        break;
                    }
                    run.restart(seed, number);
                    if let Err(error) = run.finish() {
                        lowest.fetch_min(number, Ordering::Relaxed);
                        work.failures.push(Failure { run: number, error });
                        break;
                    }
                    each(&mut result, run.snapshot());
                }
                work.chunks.push((chunk, result));
            }
        };

        let threads = chunks.min(threads.get() as u64);
        let done: Vec<Work<T>> = thread::scope(|scope| {
            let handles: Vec<_> = (0..threads).map(|_| scope.spawn(work)).collect();
            handles
                .into_iter()
                .map(|handle| handle.join().unwrap_or_else(|e| panic::resume_unwind(e)))
                .collect()
        });

        let mut results = Vec::new();
        let mut failures = Vec::new();
        for work in done {
            results.extend(work.chunks);
            failures.extend(work.failures);
        }
        if let Some(first) = failures.into_iter().min_by_key(|failure| failure.run) {
            return Err(first);
        }
        results.sort_by_key(|&(chunk, _)| chunk);
        let mut total = init();
        for (_, result) in results {
            merge(&mut total, result);
        }
        Ok(total)
    }
}
