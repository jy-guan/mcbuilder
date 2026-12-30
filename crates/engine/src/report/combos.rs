//! Which items work together: every pair is given to runs, and compared with
//! the same runs given each item alone, or neither. See `docs/RESULTS.md`.

use std::fmt;
use std::num::{NonZeroU64, NonZeroUsize};

use serde::Serialize;

use super::options::Source;
use super::signals::Difference;
use super::stats::{Moments, Z, contrast, normal, normal_quantile, standard_error, wilson};
use super::{Lent, Mean, Measure};
use crate::error::Error;
use crate::formula::ItemId;
use crate::runtime::{
    EXAMPLE, Granting, Grants, Halt, Model, Observer, Plan, PolicyId, Run, screening_seed,
};

/// About as many runs as a thread plays before its results are put away, the
/// runs with and without items all counted.
const CHUNK: u64 = 1024;

/// The screen keeps a pair with a chance of about 90% if its own combo is this far above the
/// smallest kept one. The unit is the standard error.
const Z_90: f64 = 1.2815515655446004;

/// What `combos` does besides the runs of its plan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ComboSettings {
    /// Runs with which every pair is tried first.
    pub screen: NonZeroU64,
    /// How many pairs are measured and reported.
    pub top: NonZeroU64,
    /// What is compared, in place of the `measure` of `project.yaml`.
    pub measure: Option<String>,
}

/// Which pairs of items add the most to each other, or the least.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct CombosReport {
    /// The project's name, if it has one.
    pub project: Option<String>,
    pub seed: u64,
    /// Runs of each policy with which the reported pairs are measured.
    pub runs: u64,
    /// Runs for the first try of every pair. 0 without a screen.
    pub screen: u64,
    pub top: u64,
    pub measure: Measure,
    /// The collection that receives the items.
    pub into: String,
    /// The node they are given before, or `None` for the start of a run.
    pub at: Option<String>,
    /// The items tried, in file order.
    pub items: Vec<String>,
    /// The number of pairs of them.
    pub tried: u64,
    pub policies: Vec<CombosPolicy>,
}

/// The pairs of one policy.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct CombosPolicy {
    pub policy: Option<String>,
    /// Runs that got the items, in the measure stage.
    pub granted: u64,
    /// The measure in those runs with neither item. `None` if there were none.
    pub normal: Option<Mean>,
    /// `None` without a screen, or if no pair that it left out made a difference in it.
    pub could_miss: Option<CouldMiss>,
    /// The highest combo first. It is empty if no run got the items in the screen.
    pub pairs: Vec<Combo>,
}

/// The smallest combos that the screen would probably keep. The pairs may lack weaker ones.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct CouldMiss {
    /// The smallest above 0.
    pub above: f64,
    /// The smallest below 0. It is `None` if `top` is 1, which keeps none of the lowest.
    pub below: Option<f64>,
}

/// What a pair of items did.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct Combo {
    /// In file order.
    pub items: [String; 2],
    /// `both - A - B + neither`. It is `None`, as are `both` and `alone`, if no run got the items.
    pub combo: Option<Difference>,
    /// From a run with neither.
    pub both: Option<Difference>,
    /// From a run with neither, in the order of `items`.
    pub alone: Option<[Difference; 2]>,
    pub held: Held,
}

/// How often normal runs held both items at once.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct Held {
    pub runs: u64,
    /// Of all the runs.
    pub share: f64,
    pub low: f64,
    pub high: f64,
}

/// A run that failed, with what it was given.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ComboRunError {
    pub policy: Option<PolicyId>,
    /// The policy's name.
    pub name: Option<String>,
    pub run: u64,
    /// The seed of the run, which differs from the requested one in the screen.
    pub seed: u64,
    pub screening: bool,
    /// The items it was given: none, one or two.
    pub given: Vec<String>,
    pub error: Error,
}

impl fmt::Display for ComboRunError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "run {}", self.run)?;
        if self.screening {
            write!(f, " of the screening, with seed {},", self.seed)?;
        }
        if let Some(name) = &self.name {
            write!(f, " under policy '{name}'")?;
        }
        if !self.given.is_empty() {
            write!(f, " given '{}'", self.given.join("' and '"))?;
        }
        write!(f, " failed: {}", self.error)
    }
}

impl std::error::Error for ComboRunError {}

/// Why there is no report of combos.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CombosError {
    /// The project has no `combos` block.
    NoBlock,
    /// The measure asked for cannot be used.
    Measure {
        asked: String,
        known: Vec<String>,
    },
    Run(Box<ComboRunError>),
    /// The runs are too many to number.
    TooManyRuns,
    /// The observer asked to stop.
    Stopped,
}

impl fmt::Display for CombosError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoBlock => write!(
                f,
                "the project has no `combos` block; add one to project.yaml, such as:\n{EXAMPLE}"
            ),
            Self::Measure { asked, known } => write!(
                f,
                "no measure called '{asked}'; the project has: {}",
                known.join(", ")
            ),
            Self::Run(error) => error.fmt(f),
            Self::TooManyRuns => f.write_str("there are too many runs to number"),
            Self::Stopped => f.write_str("the simulation was stopped"),
        }
    }
}

impl std::error::Error for CombosError {}

/// What one stage plays: the items given alone, and the pairs of them.
struct Stage {
    singles: Vec<ItemId>,
    /// Positions among `singles`.
    pairs: Vec<(usize, usize)>,
}

impl Stage {
    /// The runs played from each run: with neither, each item and each pair.
    fn arms(&self) -> usize {
        1 + self.singles.len() + self.pairs.len()
    }

    /// What arm `arm`, which is not the first, is given.
    fn given(&self, arm: usize) -> ([ItemId; 2], usize) {
        let arm = arm - 1;
        match self.singles.get(arm) {
            Some(&item) => ([item, item], 1),
            None => {
                let (a, b) = self.pairs[arm - self.singles.len()];
                ([self.singles[a], self.singles[b]], 2)
            }
        }
    }
}

/// Values added up, with their squares.
#[derive(Debug, Clone, Copy, Default)]
struct Sum {
    sum: f64,
    squares: f64,
}

impl Sum {
    fn add(&mut self, value: f64) {
        self.sum += value;
        self.squares += value * value;
    }

    fn merge(&mut self, other: Sum) {
        self.sum += other.sum;
        self.squares += other.squares;
    }

    /// The mean over `n` runs, with its interval.
    fn difference(self, n: u64, z: f64, boolean: bool) -> Difference {
        let (difference, bounds) = contrast(self.sum, self.squares, n, z, boolean);
        Difference {
            difference,
            low: bounds.map(|b| b.0),
            high: bounds.map(|b| b.1),
        }
    }
}

#[derive(Debug, Clone, Copy, Default)]
struct PairSums {
    combo: Sum,
    /// Both, less neither.
    both: Sum,
    /// Runs that held both.
    held: u64,
}

/// What a chunk of a stage has seen. Each difference is between runs that are
/// the same but for the items.
struct Tally {
    /// Runs that got the items.
    granted: u64,
    /// The measure with neither, in those runs.
    neither: Moments,
    /// Each of `singles`, less neither.
    alone: Vec<Sum>,
    pairs: Vec<PairSums>,
}

impl Tally {
    fn new(stage: &Stage) -> Self {
        Self {
            granted: 0,
            neither: Moments::default(),
            alone: vec![Sum::default(); stage.singles.len()],
            pairs: vec![PairSums::default(); stage.pairs.len()],
        }
    }

    /// Adds a run whose measure in each arm is in `values`.
    fn add(&mut self, stage: &Stage, values: &[f64]) {
        let neither = values[0];
        let (alone, both) = values[1..].split_at(stage.singles.len());
        self.granted += 1;
        self.neither.push(neither, 1.0);
        for (sum, &value) in self.alone.iter_mut().zip(alone) {
            sum.add(value - neither);
        }
        let pairs = self.pairs.iter_mut().zip(&stage.pairs).zip(both);
        for ((sums, &(a, b)), &value) in pairs {
            sums.combo.add(value - alone[a] - alone[b] + neither);
            sums.both.add(value - neither);
        }
    }

    fn merge(&mut self, other: Tally) {
        self.granted += other.granted;
        self.neither.merge(&other.neither);
        for (mine, theirs) in self.alone.iter_mut().zip(other.alone) {
            mine.merge(theirs);
        }
        for (mine, theirs) in self.pairs.iter_mut().zip(other.pairs) {
            mine.combo.merge(theirs.combo);
            mine.both.merge(theirs.both);
            mine.held += theirs.held;
        }
    }
}

/// Room for one thread's work.
struct Worker<'g> {
    grants: Grants<'g>,
    /// The measure in each arm of the current run.
    values: Vec<f64>,
    /// Whether each of `singles` is held now, and each pair has been.
    has: Vec<bool>,
    held: Vec<bool>,
}

/// What every stage shares.
struct Trial<'g> {
    model: &'g Model,
    granting: &'g Granting,
    source: Source<'g>,
    policy: Option<PolicyId>,
    threads: NonZeroUsize,
}

/// A stage that failed: the run, what it was given, and why. `None` if the
/// simulation was stopped.
type Broke = Option<(u64, (Vec<ItemId>, Error))>;

impl<'g> Trial<'g> {
    /// Plays `runs` runs in every arm of a stage. `planned` arms are reported
    /// done for each, however many it has. With `watch`, it is noted which
    /// pairs the runs without items held.
    fn play(
        &self,
        stage: &Stage,
        seed: u64,
        runs: u64,
        planned: u64,
        watch: bool,
        observer: &impl Observer,
    ) -> Result<Tally, Broke> {
        let plan = Plan {
            policy: self.policy,
            seed,
            players: runs,
            campaign: NonZeroU64::MIN,
            threads: self.threads,
        };
        let arms = stage.arms();
        let mut single = vec![None; self.model.item_count()];
        for (position, item) in stage.singles.iter().enumerate() {
            single[item.0] = Some(position);
        }
        let worker = || Worker {
            grants: Grants::new(self.model, self.granting, self.policy, seed),
            values: Vec::with_capacity(arms + 16),
            has: vec![false; stage.singles.len()],
            held: vec![false; stage.pairs.len()],
        };
        let play = |worker: &mut Worker<'g>, run: &mut Run<'g>, tally: &mut Tally| {
            let Worker {
                grants,
                values,
                has,
                held,
            } = worker;
            held.fill(false);
            let reached = grants.play(run, watch, |items| {
                has.fill(false);
                for item in items {
                    if let Some(position) = single[item.0] {
                        has[position] = true;
                    }
                }
                for (held, &(a, b)) in held.iter_mut().zip(&stage.pairs) {
                    *held |= has[a] && has[b];
                }
            });
            let reached = reached.map_err(|error| Halt::Failed((Vec::new(), error)))?;
            for (sums, &held) in tally.pairs.iter_mut().zip(held.iter()) {
                sums.held += u64::from(held);
            }
            if reached {
                values.clear();
                values.push(self.source.value(self.model, run));
                for arm in 1..arms {
                    if observer.stopped() {
                        return Err(Halt::Stopped);
                    }
                    let (items, count) = stage.given(arm);
                    let items = &items[..count];
                    let end = grants.given(items);
                    let end = end.map_err(|error| Halt::Failed((items.to_vec(), error)))?;
                    values.push(self.source.value(self.model, end));
                }
                tally.add(stage, values);
            }
            observer.progress(planned);
            Ok(())
        };
        self.model.simulate_in_chunks(
            &plan,
            (CHUNK / arms as u64).max(1),
            || Tally::new(stage),
            worker,
            play,
            Tally::merge,
            // Progress is counted in runs with and without items, above.
            Stoppable(observer),
        )
    }
}

/// An observer told of nothing, which can still stop.
struct Stoppable<'a, O>(&'a O);

impl<O: Observer> Observer for Stoppable<'_, O> {
    fn progress(&self, _: u64) {}

    fn stopped(&self) -> bool {
        self.0.stopped()
    }
}

/// How many pairs are made of `items`.
fn pairs_of(items: u64) -> u64 {
    items * items.saturating_sub(1) / 2
}

/// The planned number of runs for each stage, from each of its runs. The screen has every arm, if
/// there is a screen. The later stage has at most those of `top` pairs.
fn planned(items: u64, top: u64) -> (u64, u64) {
    let pairs = pairs_of(items);
    let kept = top.min(pairs);
    let screening = if pairs > top { 1 + items + pairs } else { 0 };
    (screening, 1 + items.min(kept.saturating_mul(2)) + kept)
}

impl Model {
    /// What `combos` compares unless told otherwise, and all that it can, if
    /// the project has a `combos` block.
    pub fn combo_measures(&self) -> Option<(&str, Vec<String>)> {
        let granting = self.combos.as_ref()?;
        let measures = self.combo_sources().into_iter();
        let measures = measures.map(|(measure, _)| measure.measure).collect();
        Some((&granting.measure, measures))
    }

    /// `win`, then the metrics at `run_end`, but for one called `win`.
    fn combo_sources(&self) -> Vec<(Measure, Source<'_>)> {
        let mut sources = self.sources();
        sources.retain(|(measure, _)| measure.of == "outcome" || measure.measure != "win");
        sources
    }

    /// The runs that `combos_report` plays for each policy, those with and
    /// without items all counted, which is what its observer counts up to.
    /// `None` if there is no `combos` block, or they are too many to number.
    pub fn combos_work(&self, runs: u64, screen: u64, top: u64) -> Option<u64> {
        let items = self.combos.as_ref()?.items.len() as u64;
        let (screening, measuring) = planned(items, top);
        let screening = screen.checked_mul(screening)?;
        screening.checked_add(runs.checked_mul(measuring)?)
    }

    /// Screens every pair of the items of `combos`, and measures the pairs that
    /// stand out, with the `players` of `plan` as runs. Its policy is not used,
    /// and nor is its campaign: each run is a new player's first.
    ///
    /// The observer is told of every run played, up to [`Model::combos_work`]
    /// for each policy, and can stop between any of them.
    pub fn combos_report(
        &self,
        plan: &Plan,
        policies: &[Option<PolicyId>],
        settings: &ComboSettings,
        observer: impl Observer,
    ) -> Result<CombosReport, CombosError> {
        let Some(granting) = &self.combos else {
            return Err(CombosError::NoBlock);
        };
        let asked = settings.measure.as_ref().unwrap_or(&granting.measure);
        let sources = self.combo_sources();
        let found = sources.iter().find(|(m, _)| m.measure == *asked);
        let Some((measure, source)) = found.cloned() else {
            let known = sources.into_iter().map(|(m, _)| m.measure).collect();
            return Err(CombosError::Measure {
                asked: asked.clone(),
                known,
            });
        };
        let (runs, screen, top) = (plan.players, settings.screen.get(), settings.top.get());
        let work = self.combos_work(runs, screen, top);
        let work = work.and_then(|work| work.checked_mul(policies.len() as u64));
        work.ok_or(CombosError::TooManyRuns)?;
        let tried = pairs_of(granting.items.len() as u64);
        let screened = tried > top;
        let mut reports = Vec::with_capacity(policies.len());
        for &policy in policies {
            let trial = Trial {
                model: self,
                granting,
                source,
                policy,
                threads: plan.threads,
            };
            let name = policy.map(|id| self.policy_name(id).to_string());
            let boolean = measure.kind == "boolean";
            reports.push(self.pairs(&trial, name, boolean, plan, settings, Lent(&observer))?);
        }
        Ok(CombosReport {
            project: self.name.clone(),
            seed: plan.seed,
            runs,
            screen: if screened { screen } else { 0 },
            top,
            measure,
            into: self.collection_name(granting.into).to_string(),
            at: granting.at.map(|at| {
                let (graph, node) = self.name(at);
                format!("{graph}.{node}")
            }),
            items: granting
                .items
                .iter()
                .map(|&item| self.item(item).name().to_string())
                .collect(),
            tried,
            policies: reports,
        })
    }

    /// Both stages under one policy.
    fn pairs(
        &self,
        trial: &Trial,
        name: Option<String>,
        boolean: bool,
        plan: &Plan,
        settings: &ComboSettings,
        observer: impl Observer,
    ) -> Result<CombosPolicy, CombosError> {
        let items = &trial.granting.items;
        let (runs, screen, top) = (plan.players, settings.screen.get(), settings.top.get());
        let (screening, measuring) = planned(items.len() as u64, top);
        let failed = |seed: u64, screening: bool, broke: Broke| match broke {
            None => CombosError::Stopped,
            Some((run, (given, error))) => CombosError::Run(Box::new(ComboRunError {
                policy: trial.policy,
                name: name.clone(),
                run,
                seed,
                screening,
                given: given
                    .iter()
                    .map(|&item| self.item(item).name().to_string())
                    .collect(),
                error,
            })),
        };
        let every: Vec<(usize, usize)> = (0..items.len())
            .flat_map(|a| (a + 1..items.len()).map(move |b| (a, b)))
            .collect();
        let mut could_miss = None;
        let kept = if screening == 0 {
            every
        } else {
            let stage = Stage {
                singles: items.clone(),
                pairs: every,
            };
            let seed = screening_seed(plan.seed);
            let tally = trial.play(&stage, seed, screen, screening, false, &observer);
            let tally = tally.map_err(|broke| failed(seed, true, broke))?;
            let n = tally.granted;
            if n == 0 {
                // Counted as done, though there is nothing to measure.
                observer.progress(runs * measuring);
                return Ok(CombosPolicy {
                    policy: name,
                    granted: 0,
                    normal: None,
                    could_miss: None,
                    pairs: Vec::new(),
                });
            }
            // Half from each end, and one more of the highest if `top` is odd.
            // Both sorts keep file order among ties.
            let sum = |pair: usize| tally.pairs[pair].combo.sum;
            let mut highest: Vec<usize> = (0..stage.pairs.len()).collect();
            highest.sort_by(|&a, &b| sum(b).total_cmp(&sum(a)));
            let mut rest = highest.split_off(top.div_ceil(2) as usize);
            rest.sort_unstable();
            rest.sort_by(|&a, &b| sum(a).total_cmp(&sum(b)));
            let mut lowest = rest;
            let rest = lowest.split_off((top / 2) as usize);
            let error = rest.iter().filter_map(|&pair| {
                let combo = tally.pairs[pair].combo;
                standard_error(combo.sum, combo.squares, n)
            });
            let error = error.fold(0.0, f64::max);
            let mean = |pair: &usize| sum(*pair) / n as f64;
            could_miss = (error > 0.0).then(|| CouldMiss {
                above: highest.last().map_or(0.0, mean).max(0.0) + Z_90 * error,
                below: lowest.last().map(|pair| mean(pair).min(0.0) - Z_90 * error),
            });
            let mut kept = [highest, lowest].concat();
            kept.sort_unstable();
            kept.iter().map(|&pair| stage.pairs[pair]).collect()
        };
        // Only the items of the pairs kept are given alone.
        let mut used: Vec<usize> = kept.iter().flat_map(|&(a, b)| [a, b]).collect();
        used.sort_unstable();
        used.dedup();
        let place = |item: usize| used.binary_search(&item).expect("an item used");
        let stage = Stage {
            singles: used.iter().map(|&item| items[item]).collect(),
            pairs: kept.iter().map(|&(a, b)| (place(a), place(b))).collect(),
        };
        let tally = trial.play(&stage, plan.seed, runs, measuring, true, &observer);
        let tally = tally.map_err(|broke| failed(plan.seed, false, broke))?;

        let granted = tally.granted;
        let some = granted > 0;
        let z = normal_quantile(1.0 - 0.025 / stage.pairs.len() as f64);
        let item = |single: usize| self.item(stage.singles[single]).name().to_string();
        let mut pairs: Vec<Combo> = stage
            .pairs
            .iter()
            .zip(&tally.pairs)
            .map(|(&(a, b), sums)| {
                let share = sums.held as f64 / runs as f64;
                let (low, high) = wilson(share, runs as f64);
                let alone = |single: usize| tally.alone[single].difference(granted, Z, boolean);
                Combo {
                    items: [item(a), item(b)],
                    combo: some.then(|| sums.combo.difference(granted, z, boolean)),
                    both: some.then(|| sums.both.difference(granted, Z, boolean)),
                    alone: some.then(|| [alone(a), alone(b)]),
                    held: Held {
                        runs: sums.held,
                        share,
                        low,
                        high,
                    },
                }
            })
            .collect();
        // The highest first. The sort keeps file order among ties.
        let combo = |pair: &Combo| pair.combo.as_ref().map_or(0.0, |c| c.difference);
        pairs.sort_by(|a, b| combo(b).total_cmp(&combo(a)));
        let normal = some.then(|| {
            let (found, n) = (tally.neither, granted as f64);
            let mean = if boolean {
                // The share of runs, as `run` calculates it. A mean that updates run by run only
                // comes close to it.
                (found.mean * n).round() / n
            } else {
                found.mean
            };
            let bounds = if boolean {
                Some(wilson(mean, n))
            } else {
                (granted > 1).then(|| normal(mean, found.m2 / (n - 1.0) / n))
            };
            Mean {
                mean,
                low: bounds.map(|b| b.0),
                high: bounds.map(|b| b.1),
            }
        });
        Ok(CombosPolicy {
            policy: name,
            granted,
            normal,
            could_miss,
            pairs,
        })
    }
}

#[cfg(test)]
mod tests;
