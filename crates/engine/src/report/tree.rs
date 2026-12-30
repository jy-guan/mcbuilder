//! The tree of the runs: the paths they took, opened a node at a time. See
//! `docs/RESULTS.md`.
//!
//! The engine plays the runs once, and keeps how each ended. A node is the runs whose steps begin
//! with its path. The seed and the number of a run fix it. So to open a node, the engine plays its
//! runs again up to their next steps. It keeps snapshots of them, from where they stop, within a
//! limit of memory.
//!
//! A later open of a child continues from there.

use std::collections::HashMap;
use std::fmt;
use std::mem::size_of;
use std::num::{NonZeroU64, NonZeroUsize};
use std::ops::Range;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::{panic, thread};

use serde::Serialize;

use super::signals::{Difference, newcombe};
use super::stats::{Clusters, Moments, normal, wilson};
use super::{EndShare, Layout, Lent, OutcomeShare, PolicyError, ReportError};
use crate::formula::{ItemId, State};
use crate::project::Scalar;
use crate::runtime::{
    Failure, Model, Observer, Plan, PolicyId, Rules, SimulateError, Snapshot, StepKey, Value,
    Walker,
};

/// About as many runs as a thread takes at once in a replay.
const BATCH: usize = 64;

/// What to build a tree of.
#[derive(Debug, Clone)]
pub struct TreeSettings {
    /// Which players, in the order they are shown.
    pub policies: Vec<Option<PolicyId>>,
    pub seed: u64,
    /// Runs of each policy.
    pub runs: NonZeroU64,
    pub threads: NonZeroUsize,
    /// The graphs whose nodes add steps of their own, besides the start graph.
    pub unfold: Vec<String>,
    /// Children are shown until they hold this share of the node's runs, for
    /// every policy.
    pub cover: f64,
    /// The most children shown.
    pub most: usize,
    /// The memory, in bytes, for the snapshots of opened nodes.
    pub memory: usize,
}

impl TreeSettings {
    /// The usual settings for these policies.
    pub fn new(policies: Vec<Option<PolicyId>>) -> Self {
        Self {
            policies,
            seed: 1,
            runs: NonZeroU64::new(10_000).expect("not 0"),
            threads: NonZeroUsize::MIN,
            unfold: Vec::new(),
            cover: 0.9,
            most: 8,
            memory: 256 << 20,
        }
    }
}

/// What a tree is of.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct TreeInfo {
    /// The project's name, if it has one.
    pub project: Option<String>,
    pub seed: u64,
    /// Runs of each policy.
    pub runs: u64,
    pub policies: Vec<Option<String>>,
    pub unfolded: Vec<String>,
    /// The metric that the signals name as `progress`, to be listed first.
    pub progress: Option<String>,
}

/// One step of a path: a node and the way a run took out of it.
///
/// Two steps are equal if their node and way are.
#[derive(Debug, Clone, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct TreeStep {
    /// The node, as `graph.node`.
    pub node: String,
    /// The outcome, option, item or items, the node a `check` went on to, or
    /// for the end of a run its outcome, or `end`.
    pub way: String,
    /// The graph that a folded `call` step calls, which can be unfolded.
    /// [`TreeStep::parse_path`] leaves it out.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub graph: Option<String>,
}

impl PartialEq for TreeStep {
    fn eq(&self, other: &Self) -> bool {
        self.node == other.node && self.way == other.way
    }
}

impl Eq for TreeStep {}

impl TreeStep {
    /// Reads a path written as `graph.node: way > graph.node: way`. An empty
    /// text is the empty path.
    pub fn parse_path(text: &str) -> Result<Vec<TreeStep>, String> {
        if text.trim().is_empty() {
            return Ok(Vec::new());
        }
        let step = |part: &str| {
            let step = part.split_once(':').map(|(node, way)| Self {
                node: node.trim().to_string(),
                way: way.trim().to_string(),
                graph: None,
            });
            step.ok_or_else(|| format!("'{}' is not a step: write 'graph.node: way'", part.trim()))
        };
        text.split(" > ").map(step).collect()
    }

    /// A path as [`TreeStep::parse_path`] reads it.
    pub fn path_text(path: &[TreeStep]) -> String {
        let steps: Vec<String> = path.iter().map(ToString::to_string).collect();
        steps.join(" > ")
    }
}

impl fmt::Display for TreeStep {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.node, self.way)
    }
}

/// A number of runs, its share of a whole, and the 95% interval of that.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct Chance {
    pub runs: u64,
    pub share: f64,
    pub low: f64,
    pub high: f64,
}

impl Chance {
    /// `None` of no runs.
    fn of(runs: u64, whole: u64) -> Option<Self> {
        if whole == 0 {
            return None;
        }
        let share = runs as f64 / whole as f64;
        let (low, high) = wilson(share, whole as f64);
        Some(Self {
            runs,
            share,
            low,
            high,
        })
    }
}

/// An opened node.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct Opened {
    /// The path asked for.
    pub path: Vec<TreeStep>,
    /// For the root only: the steps that every run begins with. The node is
    /// the runs after them.
    pub chain: Vec<TreeStep>,
    /// The node's numbers, for each policy.
    pub policies: Vec<NodePolicy>,
    /// Every child, those with the highest chance first.
    pub children: Vec<Child>,
    /// The children that are not shown.
    pub others: Others,
    /// One for each policy after the first, against the first.
    pub gaps: Vec<TreeGap>,
}

/// How a policy differs from the first at a node: its number minus the
/// first's, with a 95% interval.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct TreeGap {
    pub policy: Option<String>,
    /// The first policy.
    pub other: Option<String>,
    /// In the chance of arrival here. `None` if neither has a run here.
    pub here: Option<Difference>,
    /// In the share of won runs of the node. `None` without `win`, or if either has no runs here.
    pub win: Option<Difference>,
    /// In the mean of `progress` over the runs of the node. `None` likewise. It has no bounds if
    /// either has a single run here.
    pub progress: Option<Difference>,
}

/// A node's numbers for one policy.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct NodePolicy {
    pub policy: Option<String>,
    /// The chance of arrival here: of all runs.
    pub here: Chance,
    /// `None` if no run of this policy gets here, as is `state`.
    pub follows: Option<Follows>,
    pub state: Option<StateHere>,
}

/// How the runs of a node end.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct Follows {
    /// Every `end` node of the start graph, in file order.
    pub ends: Vec<EndShare>,
    pub outcomes: Vec<OutcomeShare>,
    /// Each metric recorded at `run_end`.
    pub metrics: Vec<MetricMean>,
}

/// The mean of a metric over the runs of a node.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct MetricMean {
    pub metric: String,
    /// `number` or `boolean`.
    #[serde(rename = "type")]
    #[cfg_attr(feature = "ts", ts(type = "\"number\" | \"boolean\""))]
    pub kind: &'static str,
    pub mean: f64,
    /// The 95% interval. `None` with one run.
    pub low: Option<f64>,
    pub high: Option<f64>,
}

/// The state of the runs of a node as each reaches the node of its next step,
/// or its end.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct StateHere {
    pub variables: Vec<VariableHere>,
    pub collections: Vec<CollectionHere>,
    /// The statuses that any run holds.
    pub statuses: Vec<StatusHere>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct VariableHere {
    pub variable: String,
    pub spread: Spread,
}

/// What the runs of a node have in a variable.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub enum Spread {
    /// All have the same.
    Same {
        value: Value,
    },
    Numbers {
        mean: f64,
        min: f64,
        max: f64,
    },
    /// The share in which it is true.
    Booleans {
        share: f64,
    },
    /// The share with each text, the most common first.
    Texts {
        values: Vec<TextShare>,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct TextShare {
    pub value: String,
    pub share: f64,
}

/// A collection, and for each item that any run holds, the share of runs that hold at least one
/// copy. The most held come first.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct CollectionHere {
    pub collection: String,
    pub items: Vec<ItemShare>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct ItemShare {
    pub item: String,
    pub share: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct StatusHere {
    pub status: String,
    /// The share of runs that hold it.
    pub share: f64,
}

/// The runs that take one more step, or chain of steps, from a node.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct Child {
    /// The steps from the node to this one.
    pub chain: Vec<TreeStep>,
    /// Whether all its runs have ended.
    pub leaf: bool,
    /// Whether it is among those shown, rather than the others.
    pub shown: bool,
    pub policies: Vec<ChildPolicy>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct ChildPolicy {
    /// The chance of the step: of the parent's runs. `None` if the policy has
    /// none there.
    pub step: Option<Chance>,
    /// The chance of arrival there: of all runs. Its `runs` are those of the child.
    pub here: Chance,
}

/// The children that are not shown.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct Others {
    pub children: usize,
    pub policies: Vec<OtherPolicy>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct OtherPolicy {
    pub runs: u64,
    /// Of the runs of the node. `None` if the policy has none there.
    pub share: Option<f64>,
}

/// Why there is no tree, or no node of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TreeError {
    /// As for a report of the same runs.
    Run(Box<PolicyError>),
    /// A graph to unfold that the model does not have, and those it has.
    UnknownGraph {
        graph: String,
        known: Vec<String>,
    },
    /// A step of a path names a node that the model does not have.
    UnknownNode(TreeStep),
    /// No run takes the path. This is the longest start of it that any run takes.
    Untaken {
        taken: Vec<TreeStep>,
    },
    TooManyRuns,
    /// The observer asked to stop.
    Stopped,
}

impl fmt::Display for TreeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Run(error) => error.fmt(f),
            Self::UnknownGraph { graph, known } => {
                let known = known.join(", ");
                write!(f, "no graph called '{graph}'; the project has: {known}")
            }
            Self::UnknownNode(step) => write!(f, "no node called '{}'", step.node),
            Self::Untaken { taken } if taken.is_empty() => {
                f.write_str("no run takes this path, not even its first step")
            }
            Self::Untaken { taken } => write!(
                f,
                "no run takes this path; the longest part of it that runs take is: {}",
                TreeStep::path_text(taken)
            ),
            Self::TooManyRuns => f.write_str("there are too many runs to keep"),
            Self::Stopped => SimulateError::Stopped.fmt(f),
        }
    }
}

impl std::error::Error for TreeError {}

/// How the runs of one policy ended: the position of each one's `end` node,
/// and its value of each metric recorded at `run_end`.
#[derive(Default)]
struct Ends {
    ends: Vec<u32>,
    metrics: Vec<f64>,
}

/// A run stopped on its way.
struct Live {
    run: u64,
    snapshot: Snapshot,
}

/// The runs of a node, of each policy in turn, by number.
type Runs = Vec<Vec<Live>>;

/// A run one step on, and that step. `None` if the run had ended.
struct Moved {
    step: Option<StepKey>,
    snapshot: Snapshot,
}

/// The runs of an opened node, kept.
struct Entry {
    at: Vec<StepKey>,
    runs: Arc<Runs>,
    bytes: usize,
    used: u64,
}

#[derive(Default)]
struct Cache {
    entries: Vec<Entry>,
    bytes: usize,
    tick: u64,
    root: Option<Vec<StepKey>>,
}

impl Cache {
    /// The runs of the longest node kept that is on the way to `path`, and how
    /// long it is.
    fn on_the_way(&mut self, path: &[StepKey]) -> Option<(usize, Arc<Runs>)> {
        self.tick += 1;
        let entry = self
            .entries
            .iter_mut()
            .filter(|entry| path.starts_with(&entry.at))
            .max_by_key(|entry| entry.at.len())?;
        entry.used = self.tick;
        Some((entry.at.len(), Arc::clone(&entry.runs)))
    }

    /// Keeps the runs of a node, if they fit, and drops those least recently
    /// used until all fit.
    fn keep(&mut self, at: Vec<StepKey>, runs: &Arc<Runs>, limit: usize) {
        if self.entries.iter().any(|entry| entry.at == at) {
            return;
        }
        let bytes: usize = runs
            .iter()
            .flatten()
            .map(|live| size_of::<u64>() + live.snapshot.size())
            .sum();
        if bytes > limit {
            return;
        }
        while self.bytes + bytes > limit {
            let oldest = (0..self.entries.len()).min_by_key(|&i| self.entries[i].used);
            let oldest = self
                .entries
                .swap_remove(oldest.expect("what is held is in an entry"));
            self.bytes -= oldest.bytes;
        }
        self.tick += 1;
        self.bytes += bytes;
        self.entries.push(Entry {
            at,
            runs: Arc::clone(runs),
            bytes,
            used: self.tick,
        });
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The tree of the runs of some policies.
pub struct Tree {
    model: Arc<Model>,
    settings: TreeSettings,
    rules: Arc<Rules>,
    layout: Layout,
    /// For each policy.
    ends: Vec<Ends>,
    cache: Mutex<Cache>,
}

// A tree is kept between requests, which other threads answer.
const _: () = {
    const fn shared<T: Send + Sync>() {}
    shared::<Tree>();
};

impl Model {
    /// Whether [`Model::tree`] would refuse these settings before the first run.
    pub fn check_tree(&self, runs: NonZeroU64, unfold: &[String]) -> Result<(), TreeError> {
        self.tree_rules(runs, unfold).map(drop)
    }

    fn tree_rules(&self, runs: NonZeroU64, unfold: &[String]) -> Result<Rules, TreeError> {
        let rules = Rules::new(self, unfold);
        let rules = rules.map_err(|(graph, known)| TreeError::UnknownGraph { graph, known })?;
        if runs.get() > u64::from(u32::MAX) {
            return Err(TreeError::TooManyRuns);
        }
        Ok(rules)
    }

    /// Plays the runs of each policy, the same ones as
    /// [`Model::report_policies`] plays with this seed, and keeps how each ended.
    /// Nodes of the tree are then [opened](Tree::open) from them.
    pub fn tree(
        self: &Arc<Self>,
        settings: TreeSettings,
        observer: impl Observer,
    ) -> Result<Tree, TreeError> {
        let rules = self.tree_rules(settings.runs, &settings.unfold)?;
        let layout = Layout::new(self);
        let mut ends = Vec::with_capacity(settings.policies.len());
        for &policy in &settings.policies {
            let plan = Plan {
                policy,
                seed: settings.seed,
                players: settings.runs.get(),
                campaign: NonZeroU64::MIN,
                threads: settings.threads,
            };
            let played = self.simulate(
                &plan,
                Ends::default,
                |ends, run| {
                    let end = run.snapshot().end().expect("a finished run");
                    ends.ends.push(layout.end_at[end.0] as u32);
                    // Those recorded at `run_end` come last.
                    let records = run.records();
                    let records = &records[records.len() - self.end_metrics.len()..];
                    ends.metrics
                        .extend(records.iter().map(|record| record.value));
                },
                |ends, more| {
                    ends.ends.extend(more.ends);
                    ends.metrics.extend(more.metrics);
                },
                Lent(&observer),
            );
            ends.push(played.map_err(|error| match error {
                SimulateError::Stopped => TreeError::Stopped,
                SimulateError::Failed(failure) => self.tree_failed(policy, failure),
            })?);
        }
        Ok(Tree {
            model: Arc::clone(self),
            settings,
            rules: Arc::new(rules),
            layout,
            ends,
            cache: Mutex::new(Cache::default()),
        })
    }

    fn tree_failed(&self, policy: Option<PolicyId>, failure: Failure) -> TreeError {
        TreeError::Run(Box::new(PolicyError {
            policy,
            name: policy.map(|id| self.policy_name(id).to_string()),
            error: ReportError::Failed(failure),
        }))
    }
}

impl Tree {
    /// What the tree is of.
    pub fn info(&self) -> TreeInfo {
        let model = &self.model;
        let policies = self.settings.policies.iter();
        TreeInfo {
            project: model.name.clone(),
            seed: self.settings.seed,
            runs: self.settings.runs.get(),
            policies: policies
                .map(|policy| policy.map(|id| model.policy_name(id).to_string()))
                .collect(),
            unfolded: self.settings.unfold.clone(),
            progress: model
                .signals
                .as_ref()
                .and_then(|signals| signals.progress)
                .map(|index| model.metrics[index].name.clone()),
        }
    }

    /// The node at the end of `path`: its numbers and its children. The empty
    /// path is the root. The observer is told of the runs replayed, each once
    /// for every step it is taken, and can stop it.
    pub fn open(&self, path: &[TreeStep], observer: impl Observer) -> Result<Opened, TreeError> {
        let key = |step: &TreeStep| {
            let found = self.model.step_key(&self.rules, &step.node, &step.way);
            found.ok_or_else(|| TreeError::UnknownNode(step.clone()))
        };
        let keys: Vec<StepKey> = path.iter().map(key).collect::<Result<_, _>>()?;
        let (runs, chain) = if keys.is_empty() {
            self.root(&observer)?
        } else {
            (self.node(&keys, &observer)?, Vec::new())
        };
        let steps = |keys: &[StepKey]| keys.iter().map(|key| self.step(key)).collect();
        let (children, others) = self.children(&runs, &observer)?;
        let policies = self.numbers(&runs);
        let gaps = self.gaps(&runs, &policies);
        Ok(Opened {
            path: steps(&keys),
            chain: steps(&chain),
            policies,
            children,
            others,
            gaps,
        })
    }

    fn step(&self, key: &StepKey) -> TreeStep {
        let (node, way) = self.model.step_names(&self.rules, key);
        let graph = self.model.step_graph(&self.rules, key);
        TreeStep { node, way, graph }
    }

    /// The runs after the steps that every run begins with, and those steps.
    fn root(&self, observer: &impl Observer) -> Result<(Arc<Runs>, Vec<StepKey>), TreeError> {
        {
            let mut cache = lock(&self.cache);
            if let Some(chain) = cache.root.clone()
                && let Some((length, runs)) = cache.on_the_way(&chain)
                && length == chain.len()
            {
                return Ok((runs, chain));
            }
        }
        let mut runs = self.replay(&[], 0, None, observer)?;
        let mut chain = Vec::new();
        self.extend(&mut runs, &mut chain, &mut Vec::new(), observer)?;
        let runs = Arc::new(runs);
        let mut cache = lock(&self.cache);
        cache.keep(chain.clone(), &runs, self.settings.memory);
        cache.root = Some(chain.clone());
        Ok((runs, chain))
    }

    /// The runs at the node of a path.
    fn node(&self, path: &[StepKey], observer: &impl Observer) -> Result<Arc<Runs>, TreeError> {
        let kept = lock(&self.cache).on_the_way(path);
        let (done, from) = match kept {
            Some((length, runs)) if length == path.len() => return Ok(runs),
            Some((length, runs)) => (length, Some(runs)),
            None => (0, None),
        };
        let runs = Arc::new(self.replay(path, done, from.as_deref(), observer)?);
        lock(&self.cache).keep(path.to_vec(), &runs, self.settings.memory);
        Ok(runs)
    }

    /// Takes runs along `path`, of which `done` steps are behind those `from`,
    /// or else from their start, and keeps those that follow it all.
    fn replay(
        &self,
        path: &[StepKey],
        done: usize,
        from: Option<&Runs>,
        observer: &impl Observer,
    ) -> Result<Runs, TreeError> {
        let longest = AtomicUsize::new(done);
        let mut runs = Vec::with_capacity(self.settings.policies.len());
        for (index, &policy) in self.settings.policies.iter().enumerate() {
            let from = from.map(|runs| &runs[index]);
            let count = from.map_or(self.settings.runs.get() as usize, Vec::len);
            let mut found: Vec<Option<Live>> = (0..count).map(|_| None).collect();
            self.each(&mut found, observer, |walker, place, found| {
                let run = from.map_or(place as u64, |from| from[place].run);
                let failed = |error| self.model.tree_failed(policy, Failure { run, error });
                match from {
                    Some(from) => walker.load(&from[place].snapshot),
                    None => walker
                        .start(policy, self.settings.seed, run)
                        .map_err(failed)?,
                }
                for (taken, expected) in path.iter().enumerate().skip(done) {
                    let step = walker.advance().map_err(failed)?;
                    if step.as_ref() != Some(expected) {
                        longest.fetch_max(taken, Ordering::Relaxed);
                        return Ok(());
                    }
                }
                *found = Some(Live {
                    run,
                    snapshot: walker.snapshot().clone(),
                });
                Ok(())
            })?;
            runs.push(found.into_iter().flatten().collect::<Vec<_>>());
        }
        if !path.is_empty() && runs.iter().all(Vec::is_empty) {
            let taken = &path[..longest.into_inner()];
            let taken = taken.iter().map(|key| self.step(key)).collect();
            return Err(TreeError::Untaken { taken });
        }
        Ok(runs)
    }

    /// Runs `work` on each of `items`, on several threads, with a walker for
    /// each thread and the position of the item.
    fn each<'t, T: Send>(
        &'t self,
        items: &mut [T],
        observer: &impl Observer,
        work: impl Fn(&mut Walker<'t>, usize, &mut T) -> Result<(), TreeError> + Sync,
    ) -> Result<(), TreeError> {
        let threads = self.settings.threads.get().min(items.len().div_ceil(BATCH));
        // The position of the first item that failed, and why.
        let failed: Mutex<Option<(usize, TreeError)>> = Mutex::new(None);
        let stopped = AtomicBool::new(false);
        let batches = Mutex::new(items.chunks_mut(BATCH).enumerate());
        let run = || {
            let mut walker = Walker::new(&self.model, &self.rules);
            loop {
                let next = lock(&batches).next();
                let Some((number, batch)) = next else {
                    return;
                };
                let range: Range<usize> = number * BATCH..number * BATCH + batch.len();
                let count = batch.len() as u64;
                for (place, item) in range.zip(batch) {
                    if observer.stopped() {
                        stopped.store(true, Ordering::Relaxed);
                        return;
                    }
                    if let Err(error) = work(&mut walker, place, item) {
                        let mut failed = lock(&failed);
                        if failed.as_ref().is_none_or(|&(first, _)| place < first) {
                            *failed = Some((place, error));
                        }
                        return;
                    }
                }
                observer.progress(count);
            }
        };
        if threads <= 1 {
            run();
        } else {
            thread::scope(|scope| {
                let handles: Vec<_> = (0..threads).map(|_| scope.spawn(run)).collect();
                for handle in handles {
                    handle.join().unwrap_or_else(|e| panic::resume_unwind(e));
                }
            });
        }
        if stopped.into_inner() {
            return Err(TreeError::Stopped);
        }
        let failed = failed.into_inner().unwrap_or_else(PoisonError::into_inner);
        failed.map_or(Ok(()), |(_, error)| Err(error))
    }

    /// While every one of `runs` takes the same next step, takes it and adds it
    /// to `chain`. `spare` is room for the runs a step on.
    fn extend(
        &self,
        runs: &mut Runs,
        chain: &mut Vec<StepKey>,
        spare: &mut Vec<Option<Moved>>,
        observer: &impl Observer,
    ) -> Result<(), TreeError> {
        let total: usize = runs.iter().map(Vec::len).sum();
        if total == 0 {
            return Ok(());
        }
        loop {
            // What the first run does, which the others have to match.
            let first = runs.iter().flatten().next().expect("there are runs");
            let mut walker = Walker::new(&self.model, &self.rules);
            walker.load(&first.snapshot);
            let policy = first.snapshot.policy();
            let run = first.run;
            let expected = walker
                .advance()
                .map_err(|error| self.model.tree_failed(policy, Failure { run, error }))?;
            let Some(expected) = expected else {
                return Ok(());
            };
            spare.resize_with(spare.len().max(total), || None);
            let differ = AtomicBool::new(false);
            let mut from = 0;
            for held in runs.iter() {
                let slots = &mut spare[from..from + held.len()];
                from += held.len();
                self.each(slots, observer, |walker, place, slot| {
                    if differ.load(Ordering::Relaxed) {
                        return Ok(());
                    }
                    self.move_on(walker, &held[place], slot)?;
                    if slot.as_ref().expect("just moved").step.as_ref() != Some(&expected) {
                        differ.store(true, Ordering::Relaxed);
                    }
                    Ok(())
                })?;
                if differ.load(Ordering::Relaxed) {
                    return Ok(());
                }
            }
            for (live, moved) in runs.iter_mut().flatten().zip(spare.iter_mut()) {
                let moved = moved.as_mut().expect("every run was moved");
                std::mem::swap(&mut live.snapshot, &mut moved.snapshot);
            }
            chain.push(expected);
        }
    }

    /// Puts into `slot` what `live` is a step on.
    fn move_on(
        &self,
        walker: &mut Walker<'_>,
        live: &Live,
        slot: &mut Option<Moved>,
    ) -> Result<(), TreeError> {
        walker.load(&live.snapshot);
        let step = walker.advance().map_err(|error| {
            let failure = Failure {
                run: live.run,
                error,
            };
            self.model.tree_failed(live.snapshot.policy(), failure)
        })?;
        match slot {
            Some(moved) => {
                moved.step = step;
                moved.snapshot.copy_from(walker.snapshot());
            }
            None => {
                *slot = Some(Moved {
                    step,
                    snapshot: walker.snapshot().clone(),
                });
            }
        }
        Ok(())
    }

    /// The children of a node with these runs, and those not shown.
    fn children(
        &self,
        node: &Runs,
        observer: &impl Observer,
    ) -> Result<(Vec<Child>, Others), TreeError> {
        let policies = node.len();
        let mut groups: Vec<(StepKey, Runs)> = Vec::new();
        let mut found: HashMap<StepKey, usize> = HashMap::new();
        for (index, held) in node.iter().enumerate() {
            let mut moved: Vec<Option<Moved>> = (0..held.len()).map(|_| None).collect();
            self.each(&mut moved, observer, |walker, place, slot| {
                self.move_on(walker, &held[place], slot)
            })?;
            for (live, moved) in held.iter().zip(moved) {
                let Moved { step, snapshot } = moved.expect("every run was moved");
                let Some(step) = step else { continue };
                let group = *found.entry(step).or_insert_with_key(|step| {
                    let empty = (0..policies).map(|_| Vec::new()).collect();
                    groups.push((step.clone(), empty));
                    groups.len() - 1
                });
                groups[group].1[index].push(Live {
                    run: live.run,
                    snapshot,
                });
            }
        }
        let whole: Vec<u64> = node.iter().map(|held| held.len() as u64).collect();
        let mut spare = Vec::new();
        let mut children = Vec::with_capacity(groups.len());
        for (step, mut runs) in groups {
            let mut chain = vec![step];
            self.extend(&mut runs, &mut chain, &mut spare, observer)?;
            let first = runs.iter().flatten().next().expect("a child has runs");
            let numbers = runs.iter().zip(&whole).map(|(held, &whole)| {
                let runs = held.len() as u64;
                ChildPolicy {
                    step: Chance::of(runs, whole),
                    here: Chance::of(runs, self.settings.runs.get()).expect("at least one run"),
                }
            });
            children.push(Child {
                chain: chain.iter().map(|key| self.step(key)).collect(),
                leaf: first.snapshot.end().is_some(),
                shown: false,
                policies: numbers.collect(),
            });
        }
        let highest = |child: &Child| {
            let shares = child.policies.iter().filter_map(|p| p.step);
            shares.fold(0.0, |most, step| f64::max(most, step.share))
        };
        children.sort_by_cached_key(|child| {
            // The key of `total_cmp`, reversed: the highest first.
            let bits = highest(child).to_bits() as i64;
            (-bits, TreeStep::path_text(&child.chain))
        });
        let mut held = vec![0u64; policies];
        let mut shown = 0;
        let covered = |held: &[u64]| {
            let mut each = held.iter().zip(&whole);
            each.all(|(&held, &whole)| held as f64 >= self.settings.cover * whole as f64 - 1e-9)
        };
        for child in &mut children {
            if shown > 0 && (shown >= self.settings.most || covered(&held)) {
                break;
            }
            child.shown = true;
            shown += 1;
            for (held, numbers) in held.iter_mut().zip(&child.policies) {
                *held += numbers.here.runs;
            }
        }
        // A line of "1 other" would take as much room as the child itself.
        if children.len() == shown + 1 {
            children[shown].shown = true;
            shown += 1;
        }
        let others = Others {
            children: children.len() - shown,
            policies: (0..policies)
                .map(|index| {
                    let hidden = children.iter().filter(|child| !child.shown);
                    let runs = hidden.map(|child| child.policies[index].here.runs).sum();
                    OtherPolicy {
                        runs,
                        share: Chance::of(runs, whole[index]).map(|chance| chance.share),
                    }
                })
                .collect(),
        };
        Ok((children, others))
    }

    /// The numbers of a node, for each policy.
    fn numbers(&self, runs: &Runs) -> Vec<NodePolicy> {
        let info = self.info();
        let each = runs.iter().zip(&self.ends).zip(info.policies);
        each.map(|((held, ends), policy)| {
            let count = held.len() as u64;
            NodePolicy {
                policy,
                here: Chance::of(count, self.settings.runs.get()).expect("there are runs"),
                follows: (count > 0).then(|| self.follows(held, ends)),
                state: (count > 0).then(|| self.state(held)),
            }
        })
        .collect()
    }

    fn follows(&self, held: &[Live], ends: &Ends) -> Follows {
        let (model, layout) = (&self.model, &self.layout);
        let count = held.len() as u64;
        let width = model.end_metrics.len();
        let mut at = vec![0u64; layout.ends.len()];
        let mut outcomes = vec![0u64; layout.outcomes.len()];
        let mut metrics = vec![(Moments::default(), Clusters::default()); width];
        for live in held {
            let run = live.run as usize;
            let end = ends.ends[run] as usize;
            at[end] += 1;
            outcomes[layout.outcome_of[end]] += 1;
            let values = &ends.metrics[run * width..(run + 1) * width];
            for ((moments, clusters), &value) in metrics.iter_mut().zip(values) {
                moments.push(value, 1.0);
                clusters.push(value, 1.0);
            }
        }
        let share = |runs: u64| Chance::of(runs, count).expect("a node with runs");
        Follows {
            ends: layout
                .ends
                .iter()
                .zip(at)
                .enumerate()
                .map(|(index, (&node, runs))| {
                    let chance = share(runs);
                    EndShare {
                        node: model.name(node).1.to_string(),
                        outcome: layout.outcomes[layout.outcome_of[index]].clone(),
                        runs,
                        share: chance.share,
                        low: chance.low,
                        high: chance.high,
                    }
                })
                .collect(),
            outcomes: layout
                .outcomes
                .iter()
                .zip(outcomes)
                .map(|(outcome, runs)| {
                    let chance = share(runs);
                    OutcomeShare {
                        outcome: outcome.clone(),
                        runs,
                        share: chance.share,
                        low: chance.low,
                        high: chance.high,
                    }
                })
                .collect(),
            metrics: model
                .end_metrics
                .iter()
                .zip(metrics)
                .map(|(&index, (moments, clusters))| {
                    let metric = &model.metrics[index];
                    let variance = clusters.variance(count as f64);
                    let bounds = variance.map(|variance| normal(moments.mean, variance));
                    MetricMean {
                        metric: metric.name.clone(),
                        kind: metric.kind(),
                        mean: moments.mean,
                        low: bounds.map(|b| b.0),
                        high: bounds.map(|b| b.1),
                    }
                })
                .collect(),
        }
    }

    /// How each policy after the first differs from it at a node with these
    /// runs and numbers.
    fn gaps(&self, runs: &Runs, numbers: &[NodePolicy]) -> Vec<TreeGap> {
        let signals = self.model.signals.as_ref();
        let win = signals.and_then(|signals| Some(signals.win.as_ref()?.0));
        let progress = signals.and_then(|signals| {
            let wanted = signals.progress?;
            let metrics = &self.model.end_metrics;
            metrics.iter().position(|&metric| metric == wanted)
        });
        let Some(first) = numbers.first() else {
            return Vec::new();
        };
        let share = |chance: &Chance| (chance.share, chance.low, chance.high);
        let others = numbers.iter().enumerate().skip(1);
        others
            .map(|(index, own)| {
                let here = (own.here.runs > 0 || first.here.runs > 0).then(|| {
                    match phi(&runs[index], &runs[0], self.settings.runs.get()) {
                        // Every run got here under both or neither, so there
                        // is no difference to estimate.
                        None => Difference {
                            difference: 0.0,
                            low: Some(0.0),
                            high: Some(0.0),
                        },
                        Some(phi) => newcombe(phi, share(&own.here), share(&first.here)),
                    }
                });
                let follows = own.follows.as_ref().zip(first.follows.as_ref());
                let won = win.zip(follows).map(|(win, (own, first))| {
                    let share = |found: &Follows| {
                        let won = &found.outcomes[win];
                        (won.share, won.low, won.high)
                    };
                    // Those who get here differ, so they are independent.
                    newcombe(0.0, share(own), share(first))
                });
                let progress = progress.zip(follows).map(|(at, _)| {
                    let (mean, variance) = self.metric_mean(&runs[index], &self.ends[index], at);
                    let (other, its) = self.metric_mean(&runs[0], &self.ends[0], at);
                    let difference = mean - other;
                    let bounds = variance.zip(its).map(|(a, b)| normal(difference, a + b));
                    Difference {
                        difference,
                        low: bounds.map(|b| b.0),
                        high: bounds.map(|b| b.1),
                    }
                });
                TreeGap {
                    policy: own.policy.clone(),
                    other: first.policy.clone(),
                    here,
                    win: won,
                    progress,
                }
            })
            .collect()
    }

    /// The mean over some runs of the metric at `at` among those of `run_end`, and the variance of
    /// that estimate. One run does not give a variance.
    fn metric_mean(&self, held: &[Live], ends: &Ends, at: usize) -> (f64, Option<f64>) {
        let width = self.model.end_metrics.len();
        let (mut moments, mut clusters) = (Moments::default(), Clusters::default());
        for live in held {
            let value = ends.metrics[live.run as usize * width + at];
            moments.push(value, 1.0);
            clusters.push(value, 1.0);
        }
        (moments.mean, clusters.variance(held.len() as f64))
    }

    fn state(&self, held: &[Live]) -> StateHere {
        let model = &self.model;
        let count = held.len() as f64;
        let states = || held.iter().map(|live| live.snapshot.state());
        let first = held[0].snapshot.state();
        let variables = model.variable_names().enumerate().map(|(index, name)| {
            let value = |state: &State| state.variables[index];
            let value_of = |state: &State| model.variable(state, name).expect("its own variable");
            let spread = if states().all(|state| value(state) == value(first)) {
                let value = match value_of(first) {
                    Scalar::Number(number) => Value::Number(number),
                    Scalar::Boolean(boolean) => Value::Boolean(boolean),
                    Scalar::Text(text) => Value::Text(text),
                };
                Spread::Same { value }
            } else {
                match value_of(first) {
                    Scalar::Number(_) => {
                        let mut moments = Moments::default();
                        states().for_each(|state| moments.push(value(state), 1.0));
                        Spread::Numbers {
                            mean: moments.mean,
                            min: moments.min,
                            max: moments.max,
                        }
                    }
                    Scalar::Boolean(_) => Spread::Booleans {
                        share: states().filter(|state| value(state) != 0.0).count() as f64 / count,
                    },
                    Scalar::Text(_) => {
                        let mut counts: Vec<(f64, u64)> = Vec::new();
                        for state in states() {
                            let number = value(state);
                            match counts.iter_mut().find(|(known, _)| *known == number) {
                                Some((_, count)) => *count += 1,
                                None => counts.push((number, 1)),
                            }
                        }
                        counts.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.total_cmp(&b.0)));
                        let values = counts.into_iter().map(|(number, runs)| TextShare {
                            value: model.text(number).to_string(),
                            share: runs as f64 / count,
                        });
                        Spread::Texts {
                            values: values.collect(),
                        }
                    }
                }
            };
            VariableHere {
                variable: name.to_string(),
                spread,
            }
        });
        let collections = (0..first.collections.len()).map(|index| {
            let mut counts = vec![0u64; model.item_count()];
            let mut seen = vec![usize::MAX; model.item_count()];
            for (run, state) in states().enumerate() {
                for &item in &state.collections[index] {
                    if seen[item.0] != run {
                        seen[item.0] = run;
                        counts[item.0] += 1;
                    }
                }
            }
            let mut held: Vec<usize> = (0..counts.len()).filter(|&i| counts[i] > 0).collect();
            // Stable, so that items held alike stay in file order.
            held.sort_by_key(|&item| std::cmp::Reverse(counts[item]));
            CollectionHere {
                collection: model.collection_name(index).to_string(),
                items: held
                    .into_iter()
                    .map(|item| ItemShare {
                        item: model.item(ItemId(item)).name().to_string(),
                        share: counts[item] as f64 / count,
                    })
                    .collect(),
            }
        });
        let statuses = model
            .status_names()
            .enumerate()
            .filter_map(|(index, name)| {
                let holds = |state: &&State| {
                    let mut stacks = state.stacks.iter();
                    stacks.any(|stack| stack.status == index && !stack.ended)
                };
                let runs = states().filter(holds).count();
                (runs > 0).then(|| StatusHere {
                    status: name.to_string(),
                    share: runs as f64 / count,
                })
            });
        StateHere {
            variables: variables.collect(),
            collections: collections.collect(),
            statuses: statuses.collect(),
        }
    }
}

/// How alike two policies are in their arrival at a node. This is the correlation, over all `whole`
/// run numbers, of an arrival under one and under the other. `None` if the same runs arrive under
/// both. Each list is in the order of its runs.
fn phi(a: &[Live], b: &[Live], whole: u64) -> Option<f64> {
    let mut theirs = b.iter().map(|live| live.run).peekable();
    let both = a
        .iter()
        .filter(|live| {
            while theirs.next_if(|&run| run < live.run).is_some() {}
            theirs.next_if_eq(&live.run).is_some()
        })
        .count();
    if both == a.len() && both == b.len() {
        return None;
    }
    let (both, a, b, whole) = (
        both as i128,
        a.len() as i128,
        b.len() as i128,
        i128::from(whole),
    );
    let scale = ((a * (whole - a)) as f64 * (b * (whole - b)) as f64).sqrt();
    let phi = if scale > 0.0 {
        ((both * whole - a * b) as f64 / scale).clamp(-1.0, 1.0)
    } else {
        0.0
    };
    Some(phi)
}
