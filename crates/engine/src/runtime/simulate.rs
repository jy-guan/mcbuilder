//! Many runs on several threads, with the same result on any number of them.

use std::collections::HashMap;
use std::fmt;
use std::num::{NonZeroU64, NonZeroUsize};
use std::panic;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::thread;

use super::run::Run;
use super::{Model, PolicyId};
use crate::error::Error;

/// About as many runs as are folded together by one thread. It must not depend
/// on the number of threads, since it decides the order in which floating-point
/// sums are added.
const CHUNK: u64 = 1024;

/// What to simulate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Plan {
    /// Makes the choices, as in [`Model::start`].
    pub policy: Option<PolicyId>,
    pub seed: u64,
    /// Each plays one campaign.
    pub players: u64,
    /// Runs per player. Run `i` of player `p`, both counted from 0, is run
    /// number `p * campaign + i`.
    pub campaign: NonZeroU64,
    pub threads: NonZeroUsize,
}

impl Plan {
    /// The number of runs, or `None` if they are too many to number.
    pub fn runs(&self) -> Option<u64> {
        self.players.checked_mul(self.campaign.get())
    }
}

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

/// Why a simulation gave no results.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SimulateError {
    /// A run failed.
    Failed(Failure),
    /// The observer asked to stop.
    Stopped,
}

impl fmt::Display for SimulateError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Failed(failure) => failure.fmt(f),
            Self::Stopped => f.write_str("the simulation was stopped"),
        }
    }
}

impl std::error::Error for SimulateError {}

/// Watches a simulation, and may stop it. A closure that takes the number of
/// runs is an observer that never does.
pub trait Observer: Sync {
    /// Called after each chunk with the number of runs in it.
    fn progress(&self, runs: u64);

    /// Asked before each run, on the thread that would play it, whether to give
    /// up. Once true it should stay so.
    fn stopped(&self) -> bool {
        false
    }
}

impl<F: Fn(u64) + Sync> Observer for F {
    fn progress(&self, runs: u64) {
        self(runs);
    }
}

/// Why [`Model::simulate_with`] is to give up a run.
pub(crate) enum Halt<E> {
    /// The observer asked to stop.
    Stopped,
    Failed(E),
}

/// The results of chunks, merged in pairs as they are finished. The pairs are
/// those of a binary tree over the chunk numbers, so which results are merged
/// does not depend on the order in which they arrive.
struct Tree<T> {
    /// Results waiting for their sibling, by level and place in that level.
    waiting: Mutex<HashMap<(u32, u64), T>>,
}

impl<T> Tree<T> {
    fn add(&self, mut chunk: u64, mut result: T, merge: impl Fn(&mut T, T)) {
        let mut level = 0;
        loop {
            let other = {
                let mut waiting = lock(&self.waiting);
                let Some(other) = waiting.remove(&(level, chunk ^ 1)) else {
                    waiting.insert((level, chunk), result);
                    return;
                };
                other
            };
            let (mut left, right) = if chunk & 1 == 0 {
                (result, other)
            } else {
                (other, result)
            };
            merge(&mut left, right);
            result = left;
            level += 1;
            chunk /= 2;
        }
    }

    /// What is left once every chunk has been added, merged from left to right.
    fn finish(self, mut total: T, merge: impl Fn(&mut T, T)) -> T {
        let waiting = self.waiting.into_inner();
        let waiting = waiting.unwrap_or_else(PoisonError::into_inner);
        let mut left: Vec<_> = waiting.into_iter().collect();
        left.sort_by_key(|&((level, place), _)| place << level);
        for (_, result) in left {
            merge(&mut total, result);
        }
        total
    }
}

// Nothing that can panic is done while it is locked, save running out of memory.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Model {
    /// Simulates the campaigns of `plan.players` players and collects their
    /// results. Players beyond those whose runs can be numbered are left out.
    ///
    /// Players are taken in chunks that do not depend on the number of threads.
    /// Each chunk starts from `init`, `each` adds every finished run to it in
    /// order, and `merge` joins neighbouring chunks, the second into the first.
    /// So the result, floating-point sums included, is the same on any number
    /// of threads. A player's runs are all in one chunk, one after another:
    /// the last has a number that is one less than a multiple of the campaign.
    ///
    /// `observer` is told the progress, and can stop the simulation, which then
    /// gives no results even if some are complete.
    pub fn simulate<T: Send>(
        &self,
        plan: &Plan,
        init: impl Fn() -> T + Sync,
        each: impl Fn(&mut T, &Run) + Sync,
        merge: impl Fn(&mut T, T) + Sync,
        observer: impl Observer,
    ) -> Result<T, SimulateError> {
        let play = |_: &mut (), run: &mut Run, result: &mut T| {
            run.finish().map_err(Halt::Failed)?;
            each(result, run);
            Ok(())
        };
        let simulated = self.simulate_with(plan, init, || (), play, merge, observer);
        simulated.map_err(|failed| match failed {
            Some((run, error)) => SimulateError::Failed(Failure { run, error }),
            None => SimulateError::Stopped,
        })
    }

    /// [`Model::simulate`], with runs that the caller plays: `play` is given a
    /// run at its start, to finish and add to the result, along with what
    /// `worker` made for its thread.
    ///
    /// The error is that of the lowest failing run, with its number, or `None`
    /// if the simulation was stopped.
    pub(crate) fn simulate_with<'g, T: Send, W, E: Send>(
        &'g self,
        plan: &Plan,
        init: impl Fn() -> T + Sync,
        worker: impl Fn() -> W + Sync,
        play: impl Fn(&mut W, &mut Run<'g>, &mut T) -> Result<(), Halt<E>> + Sync,
        merge: impl Fn(&mut T, T) + Sync,
        observer: impl Observer,
    ) -> Result<T, Option<(u64, E)>> {
        self.simulate_in_chunks(plan, CHUNK, init, worker, play, merge, observer)
    }

    /// [`Model::simulate_with`], with chunks of about `chunk_runs` runs, for
    /// runs that each take long. It must not depend on the number of threads.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn simulate_in_chunks<'g, T: Send, W, E: Send>(
        &'g self,
        plan: &Plan,
        chunk_runs: u64,
        init: impl Fn() -> T + Sync,
        worker: impl Fn() -> W + Sync,
        play: impl Fn(&mut W, &mut Run<'g>, &mut T) -> Result<(), Halt<E>> + Sync,
        merge: impl Fn(&mut T, T) + Sync,
        observer: impl Observer,
    ) -> Result<T, Option<(u64, E)>> {
        let seed = plan.seed;
        let campaign = plan.campaign.get();
        let players = plan.players.min(u64::MAX / campaign);
        let per_chunk = (chunk_runs / campaign).max(1);
        let chunks = players.div_ceil(per_chunk);
        let next = AtomicU64::new(0);
        // The lowest failing run so far. Runs above it are not needed.
        let lowest = AtomicU64::new(u64::MAX);
        let stopped = AtomicBool::new(false);
        let tree = Tree {
            waiting: Mutex::new(HashMap::new()),
        };

        let work = || {
            let mut failures = Vec::new();
            let mut run = self.start(plan.policy, seed, 0);
            run.keep_apart();
            let mut own = worker();
            loop {
                let chunk = next.fetch_add(1, Ordering::Relaxed);
                // Chunks are taken in order, so every chunk before this one is
                // taken, and a thread that stops here leaves no lower run out.
                if chunk >= chunks
                    || chunk * per_chunk * campaign > lowest.load(Ordering::Relaxed)
                    || stopped.load(Ordering::Relaxed)
                {
                    return failures;
                }
                let first = chunk * per_chunk;
                let end = first.saturating_add(per_chunk).min(players);
                let mut result = init();
                'chunk: for player in first..end {
                    let start = player * campaign;
                    for number in start..start + campaign {
                        if observer.stopped() {
                            stopped.store(true, Ordering::Relaxed);
                            return failures;
                        }
                        if number > lowest.load(Ordering::Relaxed) {
                            break 'chunk;
                        }
                        if number == start {
                            run.restart(seed, number);
                        } else {
                            run.carry_on(seed, number);
                        }
                        match play(&mut own, &mut run, &mut result) {
                            Ok(()) => {}
                            Err(Halt::Failed(error)) => {
                                lowest.fetch_min(number, Ordering::Relaxed);
                                failures.push((number, error));
                                break 'chunk;
                            }
                            Err(Halt::Stopped) => {
                                stopped.store(true, Ordering::Relaxed);
                                return failures;
                            }
                        }
                    }
                }
                // After a failure the results are not wanted.
                if lowest.load(Ordering::Relaxed) == u64::MAX {
                    tree.add(chunk, result, &merge);
                    observer.progress((end - first) * campaign);
                }
            }
        };

        let threads = chunks.min(plan.threads.get() as u64);
        let failures: Vec<(u64, E)> = thread::scope(|scope| {
            let handles: Vec<_> = (0..threads).map(|_| scope.spawn(work)).collect();
            handles
                .into_iter()
                .flat_map(|handle| handle.join().unwrap_or_else(|e| panic::resume_unwind(e)))
                .collect()
        });

        // Once stopped, a lower run may have failed unseen.
        if stopped.into_inner() {
            return Err(None);
        }
        if let Some(first) = failures.into_iter().min_by_key(|failure| failure.0) {
            return Err(Some(first));
        }
        Ok(tree.finish(init(), &merge))
    }
}
