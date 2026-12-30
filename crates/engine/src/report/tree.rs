//! The tree of the runs: the paths they took, opened a node at a time. See
//! `docs/RESULTS.md`.
//!
//! The engine plays the runs once, and keeps how each ended. A node is the runs whose steps begin
//! with its path. The seed and the number of a run fix it. So to open a node, the engine plays its
//! runs again up to their next steps. It keeps snapshots of them, from where they stop, within a
//! limit of memory.
//!
//! A later open of a child continues from there.
//!
//! Beside the numbers of the runs, a node has exact ones where they can be worked out. See
//! [`super::exact`].

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::mem::size_of;
use std::num::{NonZeroU64, NonZeroUsize};
use std::ops::Range;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::{panic, thread};

use serde::Serialize;

use super::exact::{Candidate, Exact, ExactNode, ExactStep, Shared};
use super::signals::{Difference, newcombe};
use super::stats::{Clusters, Moments, normal, wilson};
use super::{EndShare, Layout, Lent, OutcomeShare, PolicyError, ReportError};
use crate::error::suggestion;
use crate::formula::{ItemId, State};
use crate::project::Scalar;
use crate::runtime::{
    Failure, Model, NO_WAY, NodeId, Observer, Plan, PolicyId, Position, Rules, SimulateError,
    Snapshot, StepKey, Value, Walker, Way,
};

mod search;

pub use self::search::{Found, FoundPath, HeldIn, Matched, OtherPaths, Search, Searched};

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
    /// The memory, in bytes, for the snapshots and spreads of opened nodes.
    pub memory: usize,
    /// The most states of one policy that the exact numbers hold at once, in a spread, on the way
    /// to the next step, or in the solve of what follows.
    pub states: usize,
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
            states: 200_000,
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
/// Two steps are equal if their node and way are, and whether they are forced.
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
    /// Whether the way is forced on the runs, whatever their policy takes. A path writes it as
    /// `force graph.node: way`.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts", ts(as = "Option<bool>", optional))]
    pub forced: bool,
}

impl PartialEq for TreeStep {
    fn eq(&self, other: &Self) -> bool {
        self.node == other.node && self.way == other.way && self.forced == other.forced
    }
}

impl Eq for TreeStep {}

impl TreeStep {
    /// Reads a path written as `graph.node: way > force graph.node: way`, where `force` marks a
    /// forced step. An empty text is the empty path.
    pub fn parse_path(text: &str) -> Result<Vec<TreeStep>, String> {
        if text.trim().is_empty() {
            return Ok(Vec::new());
        }
        let step = |part: &str| {
            let step = part.split_once(':').map(|(node, way)| {
                // Node names have no spaces.
                let node = node.trim();
                let forced = node.strip_prefix("force ");
                Self {
                    node: forced.unwrap_or(node).trim().to_string(),
                    way: way.trim().to_string(),
                    graph: None,
                    forced: forced.is_some(),
                }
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
        let force = if self.forced { "force " } else { "" };
        write!(f, "{force}{}: {}", self.node, self.way)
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
    /// The options and items of a choice that a policy did not take, on the way to each child or
    /// at this node. Each is a node of its own, which a path can open. Those of the children come
    /// first, in their order, and then those of this node.
    pub untaken: Vec<Untaken>,
}

/// A way of a choice that a policy did not take.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct Untaken {
    /// From the start: the steps to the choice, then the forced step.
    pub path: Vec<TreeStep>,
    /// The child whose chain it branches from, by its place in `children`. `None` where it
    /// branches at this node, or for the root, in the chain before it.
    pub child: Option<usize>,
    /// For each policy: the runs that stood at the choice and could take it.
    pub policies: Vec<u64>,
}

/// How a forced step changes the runs that took it: each run forced, against the same run as the
/// ends before the force have it.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct WhatIf {
    /// The runs that could take it, of those that stood there.
    pub runs: u64,
    pub stood: u64,
    /// In the share of won runs. `None` without `win`.
    pub win: Option<Difference>,
    /// In the mean of `progress`. `None` without `progress`. It has no bounds with a single run,
    /// unless no run changed.
    pub progress: Option<Difference>,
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
    pub exact: ExactNode,
    /// What the force changes, at a node whose last step is forced, for a policy with runs there.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub what_if: Option<WhatIf>,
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
    /// The exact chances, where the policy has a spread at the parent.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub exact: Option<ExactStep>,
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
    /// The exact share of those not shown, where the policy has a spread at the node.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub exact: Option<f64>,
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
    /// A forced step is at a node that is not a `choice`.
    NotChoice(TreeStep),
    /// A forced step names a way that its node does not have. `hint` suggests one that it has.
    UnknownWay {
        step: TreeStep,
        hint: String,
    },
    /// No run takes the path, and no spread reaches it. This is the longest start of it that any
    /// run takes or spread reaches.
    Untaken {
        taken: Vec<TreeStep>,
    },
    TooManyRuns,
    /// A name that nothing has, or a formula that does not compile.
    Search(String),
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
            Self::NotChoice(step) => write!(
                f,
                "'{}' is not a choice: only the option or item of a choice can be forced",
                step.node
            ),
            Self::UnknownWay { step, hint } => {
                write!(f, "'{}' has no way '{}'{hint}", step.node, step.way)
            }
            Self::Untaken { taken } if taken.is_empty() => {
                f.write_str("no run takes this path, not even its first step")
            }
            Self::Untaken { taken } => write!(
                f,
                "no run takes this path; the longest part of it that runs take is: {}",
                TreeStep::path_text(taken)
            ),
            Self::TooManyRuns => f.write_str("there are too many runs to keep"),
            Self::Search(message) => f.write_str(message),
            Self::Stopped => SimulateError::Stopped.fmt(f),
        }
    }
}

impl std::error::Error for TreeError {}

/// How the runs of one policy ended: the position of each one's `end` node,
/// and its value of each metric recorded at `run_end`.
#[derive(Default, Clone)]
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
    /// The `choice` node of the step, if it is one, and the ways that the run could take there.
    choice: Option<NodeId>,
    ways: Vec<u32>,
}

/// A step of a path, as the tree follows it.
#[derive(Clone, PartialEq, Eq)]
struct At {
    key: StepKey,
    forced: bool,
}

impl At {
    fn natural(key: StepKey) -> Self {
        Self { key, forced: false }
    }
}

/// The ways of the choices at one step of some runs: for each policy, the runs that could take it
/// and those that did.
#[derive(Default)]
struct Choices(HashMap<(NodeId, u32), Vec<(u64, u64)>>);

impl Choices {
    fn add(&mut self, index: usize, policies: usize, moved: &Moved) {
        let Some(node) = moved.choice else { return };
        let taken = match &moved.step {
            Some((at, Way::Index(way))) if *at == node => Some(*way),
            _ => None,
        };
        for &way in &moved.ways {
            let each = self
                .0
                .entry((node, way))
                .or_insert_with(|| vec![(0, 0); policies]);
            each[index].0 += 1;
            each[index].1 += u64::from(taken == Some(way));
        }
    }

    /// Adds those that some policy could take and never did, as ways after `after` steps.
    fn untaken(self, after: usize, found: &mut Vec<Left>) {
        for ((node, way), each) in self.0 {
            if each.iter().any(|&(could, took)| could > 0 && took == 0) {
                found.push(Left {
                    after,
                    short: 0,
                    step: (node, Way::Index(way)),
                    could: each.iter().map(|&(could, _)| could).collect(),
                });
            }
        }
    }
}

/// An [`Untaken`] to be. It branches off `short` steps before the end of the node's path and
/// chain, or `after` steps along the chain of a child.
#[derive(Clone)]
struct Left {
    after: usize,
    short: usize,
    step: StepKey,
    could: Vec<u64>,
}

/// A child, the steps of its chain, and the ways not taken on it.
type Branched = (Child, Vec<StepKey>, Vec<Left>);

/// The runs at an opened node, and the exact numbers of each policy there.
#[derive(Clone)]
struct Kept {
    runs: Arc<Runs>,
    exact: Arc<Vec<Exact>>,
    /// The ends of the runs, for each policy, where a forced step on the way changes them. Else
    /// they are those of the tree.
    ends: Option<Arc<Vec<Ends>>>,
}

impl Kept {
    /// About the memory that it takes.
    fn size(&self) -> usize {
        let runs = self.runs.iter().flatten();
        let runs: usize = runs
            .map(|live| size_of::<u64>() + live.snapshot.size())
            .sum();
        let ends = self.ends.iter().flat_map(|ends| ends.iter());
        let ends: usize = ends
            .map(|held| size_of::<u32>() * held.ends.len() + size_of::<f64>() * held.metrics.len())
            .sum();
        runs + ends + self.exact.iter().map(Exact::size).sum::<usize>()
    }
}

/// Whether the runs that get to a node are all in one state, as they are seen one at a time.
#[derive(Default)]
struct Alike {
    first: OnceLock<Snapshot>,
    differ: AtomicBool,
    /// The most steps that any of them has taken.
    steps: AtomicU32,
    /// Whether they have taken different numbers of steps.
    uneven: AtomicBool,
    runs: AtomicU64,
}

impl Alike {
    fn see(&self, snapshot: &Snapshot) {
        self.runs.fetch_add(1, Ordering::Relaxed);
        if self.differ.load(Ordering::Relaxed) {
            return;
        }
        let first = self.first.get_or_init(|| snapshot.clone());
        if first.alike(snapshot) {
            if first.steps() != snapshot.steps() {
                self.uneven.store(true, Ordering::Relaxed);
            }
            self.steps.fetch_max(snapshot.steps(), Ordering::Relaxed);
        } else {
            self.differ.store(true, Ordering::Relaxed);
        }
    }

    /// The state that all of them are in, and how many they are.
    fn shared(&self) -> Option<Shared> {
        let first = self.first.get()?;
        if self.differ.load(Ordering::Relaxed) {
            return None;
        }
        let state = first.bare(self.steps.load(Ordering::Relaxed));
        Some(Shared {
            state,
            runs: self.runs.load(Ordering::Relaxed),
            uneven: self.uneven.load(Ordering::Relaxed),
        })
    }
}

/// The state that all of these runs are in, and how many they are.
fn shared(held: &[Live]) -> Option<Shared> {
    let first = &held.first()?.snapshot;
    let (mut steps, mut uneven) = (0, false);
    for live in held {
        if !first.alike(&live.snapshot) {
            return None;
        }
        uneven |= live.snapshot.steps() != first.steps();
        steps = steps.max(live.snapshot.steps());
    }
    Some(Shared {
        state: first.bare(steps),
        runs: held.len() as u64,
        uneven,
    })
}

/// How many different states these runs are in.
fn distinct(held: &[Live]) -> usize {
    let states = held.iter().map(|live| Position(&live.snapshot));
    states.collect::<HashSet<_>>().len()
}

/// The exact numbers of one policy at the end of a chain: worked out, or yet to be.
enum Stage {
    Open(Candidate),
    Settled(Exact),
}

impl Stage {
    /// The spread there, if there is one.
    fn spread(&self) -> Option<&[(Snapshot, f64)]> {
        let spread = match self {
            Self::Open(candidate) => candidate.spread.as_ref()?,
            Self::Settled(exact) => &exact.at.as_ref()?.spread,
        };
        Some(&spread.states)
    }
}

/// A child of a node on the way to being listed.
struct Branch {
    /// The step it begins with.
    step: StepKey,
    runs: Runs,
}

/// The runs and exact numbers of an opened node, kept.
struct Entry {
    at: Vec<At>,
    held: Kept,
    bytes: usize,
    used: u64,
}

#[derive(Default)]
struct Cache {
    entries: Vec<Entry>,
    bytes: usize,
    tick: u64,
    /// The chain of the root, and the ways not taken on it.
    root: Option<(Vec<At>, Arc<Vec<Left>>)>,
}

impl Cache {
    /// The runs of the longest node kept that is on the way to `path`, and how
    /// long it is.
    fn on_the_way(&mut self, path: &[At]) -> Option<(usize, Kept)> {
        self.tick += 1;
        let entry = self
            .entries
            .iter_mut()
            .filter(|entry| path.starts_with(&entry.at))
            .max_by_key(|entry| entry.at.len())?;
        entry.used = self.tick;
        Some((entry.at.len(), entry.held.clone()))
    }

    /// Keeps the runs of a node, if they fit, and drops those least recently
    /// used until all fit.
    fn keep(&mut self, at: Vec<At>, held: &Kept, limit: usize) {
        if self.entries.iter().any(|entry| entry.at == at) {
            return;
        }
        let bytes = held.size();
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
            held: held.clone(),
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
        let keys: Vec<At> = path
            .iter()
            .map(|step| self.at(step))
            .collect::<Result<_, _>>()?;
        // The node before a forced last step, which the force is compared with.
        let parent = match keys.split_last() {
            Some((last, before)) if last.forced => Some(self.node(before, &observer)?),
            _ => None,
        };
        let (held, chain, chain_left) = if keys.is_empty() {
            self.root(&observer)?
        } else {
            (self.node(&keys, &observer)?, Vec::new(), Arc::default())
        };
        let steps = |keys: &[At]| -> Vec<TreeStep> {
            keys.iter()
                .map(|at| self.step_at(&at.key, at.forced))
                .collect()
        };
        let at: Vec<At> = keys.iter().chain(&chain).cloned().collect();
        let (children, others, below) = self.children(&held, at.len(), &observer)?;
        let mut policies = self.numbers(&held, &steps(&at));
        if let (Some(parent), Some(last)) = (&parent, keys.last()) {
            let each = policies.iter_mut().enumerate();
            for (index, numbers) in each.filter(|(_, numbers)| numbers.here.runs > 0) {
                let stood = parent.runs[index]
                    .iter()
                    .filter(|live| live.snapshot.position() == Some(last.key.0))
                    .count() as u64;
                let before = &self.ends_of(parent)[index];
                let after = &self.ends_of(&held)[index];
                numbers.what_if = Some(self.what_if(stood, &held.runs[index], before, after));
            }
        }
        let gaps = self.gaps(&held, &policies);
        if observer.stopped() {
            return Err(TreeError::Stopped);
        }
        let untaken_at = |before: &[StepKey], left: &Left, child: Option<usize>| {
            let mut path = steps(&at);
            path.truncate(path.len() - left.short);
            path.extend(before.iter().map(|key| self.step(key)));
            path.push(self.step_at(&left.step, true));
            Untaken {
                path,
                child,
                policies: left.could.clone(),
            }
        };
        let mut untaken = Vec::new();
        for (index, (_, chain, left)) in children.iter().enumerate() {
            let first = untaken.len();
            let each = left
                .iter()
                .map(|one| untaken_at(&chain[..one.after], one, Some(index)));
            untaken.extend(each);
            untaken[first..].sort_by_cached_key(|one| TreeStep::path_text(&one.path));
        }
        let each = chain_left.iter().chain(&below);
        let mut here: Vec<Untaken> = each.map(|one| untaken_at(&[], one, None)).collect();
        here.sort_by_cached_key(|one| TreeStep::path_text(&one.path));
        untaken.append(&mut here);
        let children = children.into_iter().map(|(child, ..)| child).collect();
        Ok(Opened {
            path: steps(&keys),
            chain: steps(&chain),
            policies,
            children,
            others,
            gaps,
            untaken,
        })
    }

    /// A step of a path as the tree follows it.
    fn at(&self, step: &TreeStep) -> Result<At, TreeError> {
        let found = self.model.step_key(&self.rules, &step.node, &step.way);
        let key = found.ok_or_else(|| TreeError::UnknownNode(step.clone()))?;
        if step.forced {
            let ways = self.model.choice_ways(key.0);
            let ways = ways.ok_or_else(|| TreeError::NotChoice(step.clone()))?;
            if key.1 == NO_WAY {
                return Err(TreeError::UnknownWay {
                    step: step.clone(),
                    hint: suggestion(&step.way, ways),
                });
            }
        }
        Ok(At {
            key,
            forced: step.forced,
        })
    }

    fn step(&self, key: &StepKey) -> TreeStep {
        self.step_at(key, false)
    }

    fn step_at(&self, key: &StepKey, forced: bool) -> TreeStep {
        let (node, way) = self.model.step_names(&self.rules, key);
        let graph = self.model.step_graph(&self.rules, key);
        TreeStep {
            node,
            way,
            graph,
            forced,
        }
    }

    fn ends_of<'a>(&'a self, held: &'a Kept) -> &'a [Ends] {
        held.ends.as_deref().unwrap_or(&self.ends)
    }

    /// The exact numbers of policy `index` at the start of a run.
    fn start_exact(&self, index: usize, shared: Option<Shared>) -> Exact {
        let (model, most) = (&self.model, self.settings.states);
        let policy = self.settings.policies[index];
        let candidate = Candidate::start(model, &self.rules, policy, most);
        Exact::settle(model, &self.rules, most, &candidate, 0, || shared)
    }

    /// Works out the states that are still open, at a node `depth` steps down with these runs.
    fn settle(&self, states: Vec<Stage>, runs: &Runs, depth: usize) -> Vec<Exact> {
        let each = states.into_iter().zip(runs);
        let settled = each.map(|(state, held)| match state {
            Stage::Settled(exact) => exact,
            Stage::Open(candidate) => Exact::settle(
                &self.model,
                &self.rules,
                self.settings.states,
                &candidate,
                depth,
                || shared(held),
            ),
        });
        settled.collect()
    }

    /// The node after the steps that every run begins with, those steps, and the ways not taken
    /// on them.
    #[allow(clippy::type_complexity)]
    fn root(&self, observer: &impl Observer) -> Result<(Kept, Vec<At>, Arc<Vec<Left>>), TreeError> {
        {
            let mut cache = lock(&self.cache);
            if let Some((chain, left)) = cache.root.clone()
                && let Some((length, held)) = cache.on_the_way(&chain)
                && length == chain.len()
            {
                return Ok((held, chain, left));
            }
        }
        let (mut runs, alike) = self.replay(&[], 0, None, observer)?;
        let states = alike.iter().enumerate();
        let states = states
            .map(|(index, alike)| Stage::Settled(self.start_exact(index, alike[0].shared())))
            .collect();
        let mut chain = Vec::new();
        let mut left = Vec::new();
        let states = self.extend(
            &mut runs,
            &mut chain,
            0,
            states,
            &mut Vec::new(),
            &mut left,
            observer,
        )?;
        let exact = self.settle(states, &runs, chain.len());
        // The ways on the root's chain branch off before its end.
        for one in &mut left {
            one.short = chain.len() - one.after;
        }
        let chain: Vec<At> = chain.into_iter().map(At::natural).collect();
        let left = Arc::new(left);
        let held = Kept {
            runs: Arc::new(runs),
            exact: Arc::new(exact),
            ends: None,
        };
        let mut cache = lock(&self.cache);
        cache.keep(chain.clone(), &held, self.settings.memory);
        cache.root = Some((chain.clone(), Arc::clone(&left)));
        Ok((held, chain, left))
    }

    /// The node of a path.
    fn node(&self, path: &[At], observer: &impl Observer) -> Result<Kept, TreeError> {
        let kept = lock(&self.cache).on_the_way(path);
        let (done, from) = match kept {
            Some((length, held)) if length == path.len() => return Ok(held),
            Some((length, held)) => (length, Some(held)),
            None => (0, None),
        };
        let runs_from = from.as_ref().map(|held| &*held.runs);
        let (runs, alike) = self.replay(path, done, runs_from, observer)?;
        let mut exact: Vec<Exact> = match &from {
            Some(held) => held.exact.to_vec(),
            None => (0..runs.len())
                .map(|index| self.start_exact(index, alike[index][0].shared()))
                .collect(),
        };
        let (model, rules, most) = (&self.model, &self.rules, self.settings.states);
        // The length of the longest start of the path that a spread reaches.
        let mut reached = done;
        for (taken, at) in path.iter().enumerate().skip(done) {
            for (exact, alike) in exact.iter_mut().zip(&alike) {
                let candidate = if at.forced {
                    exact.force(model, rules, most, &at.key)
                } else {
                    exact.step(&at.key)
                };
                let reaches = if at.forced {
                    candidate
                        .spread
                        .as_ref()
                        .is_some_and(|spread| spread.total() > 0.0)
                } else {
                    exact.child(&at.key).is_some_and(|chance| chance.step > 0.0)
                };
                if reaches {
                    reached = taken + 1;
                }
                *exact = Exact::settle(model, rules, most, &candidate, taken + 1, || {
                    alike[taken + 1].shared()
                });
            }
            if observer.stopped() {
                return Err(TreeError::Stopped);
            }
        }
        if runs.iter().all(Vec::is_empty) && reached < path.len() {
            // The runs seen at each place say how far any of them got.
            let seen = |taken: &usize| {
                let mut each = alike.iter().map(|alike| &alike[*taken]);
                each.any(|alike| alike.runs.load(Ordering::Relaxed) > 0)
            };
            let taken = (done + 1..=path.len()).rev().find(seen).unwrap_or(done);
            let taken = &path[..taken.max(reached)];
            let taken = taken
                .iter()
                .map(|at| self.step_at(&at.key, at.forced))
                .collect();
            return Err(TreeError::Untaken { taken });
        }
        let mut ends = from.as_ref().and_then(|held| held.ends.clone());
        // The ends of the runs change with a force, and are played again.
        if path[done..].iter().any(|at| at.forced) {
            let before = ends.as_deref().unwrap_or(&self.ends);
            ends = Some(Arc::new(self.play_on(&runs, before, observer)?));
        }
        let held = Kept {
            runs: Arc::new(runs),
            exact: Arc::new(exact),
            ends,
        };
        lock(&self.cache).keep(path.to_vec(), &held, self.settings.memory);
        Ok(held)
    }

    /// The ends `before`, with those of `runs` played on from where each stands.
    fn play_on(
        &self,
        runs: &Runs,
        before: &[Ends],
        observer: &impl Observer,
    ) -> Result<Vec<Ends>, TreeError> {
        let width = self.model.end_metrics.len();
        let mut after = before.to_vec();
        for ((held, ends), &policy) in runs.iter().zip(&mut after).zip(&self.settings.policies) {
            let mut found: Vec<Option<(NodeId, Vec<f64>)>> =
                (0..held.len()).map(|_| None).collect();
            self.each(&mut found, observer, |_, place, found| {
                let live = &held[place];
                let end = self.model.finish(live.snapshot.clone());
                let failed = |error| {
                    let failure = Failure {
                        run: live.run,
                        error,
                    };
                    self.model.tree_failed(policy, failure)
                };
                *found = Some(end.map_err(failed)?);
                Ok(())
            })?;
            for (live, found) in held.iter().zip(found) {
                let (end, values) = found.expect("every run was played");
                let run = live.run as usize;
                ends.ends[run] = self.layout.end_at[end.0] as u32;
                ends.metrics[run * width..(run + 1) * width].copy_from_slice(&values);
            }
        }
        Ok(after)
    }

    /// Takes runs along `path`, of which `done` steps are behind those `from`, or else from their
    /// start, and keeps those that follow it all. Also gives, for each policy, what the runs are
    /// seen in after each number of steps.
    fn replay(
        &self,
        path: &[At],
        done: usize,
        from: Option<&Runs>,
        observer: &impl Observer,
    ) -> Result<(Runs, Vec<Vec<Alike>>), TreeError> {
        let mut runs = Vec::with_capacity(self.settings.policies.len());
        let mut seen = Vec::with_capacity(self.settings.policies.len());
        for (index, &policy) in self.settings.policies.iter().enumerate() {
            let from = from.map(|runs| &runs[index]);
            let count = from.map_or(self.settings.runs.get() as usize, Vec::len);
            let alike: Vec<Alike> = (0..=path.len()).map(|_| Alike::default()).collect();
            let mut found: Vec<Option<Live>> = (0..count).map(|_| None).collect();
            self.each(&mut found, observer, |walker, place, found| {
                let run = from.map_or(place as u64, |from| from[place].run);
                let failed = |error| self.model.tree_failed(policy, Failure { run, error });
                match from {
                    Some(from) => walker.load(&from[place].snapshot),
                    None => {
                        walker
                            .start(policy, self.settings.seed, run)
                            .map_err(failed)?;
                        alike[0].see(walker.snapshot());
                    }
                }
                for (taken, expected) in path.iter().enumerate().skip(done) {
                    let step = if expected.forced {
                        walker.force(&expected.key)
                    } else {
                        walker.advance()
                    };
                    if step.map_err(failed)?.as_ref() != Some(&expected.key) {
                        return Ok(());
                    }
                    alike[taken + 1].see(walker.snapshot());
                }
                *found = Some(Live {
                    run,
                    snapshot: walker.snapshot().clone(),
                });
                Ok(())
            })?;
            runs.push(found.into_iter().flatten().collect::<Vec<_>>());
            seen.push(alike);
        }
        Ok((runs, seen))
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

    /// While every one of `runs`, and the whole spread of every policy with one, take the same
    /// next step, takes it and adds it to `chain`. A spread with no runs behind it takes it too.
    /// The node of `chain` is `base` steps down, plus the chain. `spare` is room for the runs a step
    /// on. Ways of a choice on the chain that are never taken go into `left`.
    #[allow(clippy::too_many_arguments)]
    fn extend(
        &self,
        runs: &mut Runs,
        chain: &mut Vec<StepKey>,
        base: usize,
        mut states: Vec<Stage>,
        spare: &mut Vec<Option<Moved>>,
        left: &mut Vec<Left>,
        observer: &impl Observer,
    ) -> Result<Vec<Stage>, TreeError> {
        let total: usize = runs.iter().map(Vec::len).sum();
        loop {
            let mut expected = None;
            if total > 0 {
                // What the first run does, which the others have to match.
                let first = runs.iter().flatten().next().expect("there are runs");
                let mut walker = Walker::new(&self.model, &self.rules);
                walker.load(&first.snapshot);
                let policy = first.snapshot.policy();
                let run = first.run;
                let step = walker
                    .advance()
                    .map_err(|error| self.model.tree_failed(policy, Failure { run, error }))?;
                let Some(step) = step else {
                    return Ok(states);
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
                        if slot.as_ref().expect("just moved").step.as_ref() != Some(&step) {
                            differ.store(true, Ordering::Relaxed);
                        }
                        Ok(())
                    })?;
                    if differ.load(Ordering::Relaxed) {
                        return Ok(states);
                    }
                }
                expected = Some(step);
            }
            let exact = self.settle(states, runs, base + chain.len());
            if observer.stopped() {
                return Err(TreeError::Stopped);
            }
            let mut split = false;
            for exact in &exact {
                match exact.only_step() {
                    Err(()) => {}
                    Ok(Some(step)) if expected.as_ref().is_none_or(|e| e == step) => {
                        expected = Some(step.clone());
                    }
                    Ok(_) => split = true,
                }
            }
            let Some(expected) = expected.filter(|_| !split) else {
                return Ok(exact.into_iter().map(Stage::Settled).collect());
            };
            if total > 0 {
                let mut choices = Choices::default();
                let mut moved = spare.iter();
                for (index, held) in runs.iter().enumerate() {
                    for moved in moved.by_ref().take(held.len()) {
                        let moved = moved.as_ref().expect("every run was moved");
                        choices.add(index, runs.len(), moved);
                    }
                }
                choices.untaken(chain.len(), left);
                for (live, moved) in runs.iter_mut().flatten().zip(spare.iter_mut()) {
                    let moved = moved.as_mut().expect("every run was moved");
                    std::mem::swap(&mut live.snapshot, &mut moved.snapshot);
                }
            }
            states = exact
                .iter()
                .map(|exact| Stage::Open(exact.step(&expected)))
                .collect();
            chain.push(expected);
        }
    }

    /// Puts into `slot` what `live` is a step on, and what it could take in that step.
    fn move_on(
        &self,
        walker: &mut Walker<'_>,
        live: &Live,
        slot: &mut Option<Moved>,
    ) -> Result<(), TreeError> {
        walker.load(&live.snapshot);
        let failed = |error| {
            let failure = Failure {
                run: live.run,
                error,
            };
            self.model.tree_failed(live.snapshot.policy(), failure)
        };
        let moved = slot.get_or_insert_with(|| Moved {
            step: None,
            snapshot: live.snapshot.clone(),
            choice: None,
            ways: Vec::new(),
        });
        moved.choice = walker.offered(&mut moved.ways).map_err(failed)?;
        moved.step = walker.advance().map_err(failed)?;
        moved.snapshot.copy_from(walker.snapshot());
        Ok(())
    }

    /// The children of a node `depth` steps down, each with its steps and the ways not taken
    /// on its chain, those not shown, and the ways not taken at the node itself.
    #[allow(clippy::type_complexity)]
    fn children(
        &self,
        node: &Kept,
        depth: usize,
        observer: &impl Observer,
    ) -> Result<(Vec<Branched>, Others, Vec<Left>), TreeError> {
        let policies = node.runs.len();
        let mut groups: Vec<Branch> = Vec::new();
        let mut found: HashMap<StepKey, usize> = HashMap::new();
        let mut group = |step: StepKey, groups: &mut Vec<Branch>| {
            *found.entry(step).or_insert_with_key(|step| {
                groups.push(Branch {
                    step: step.clone(),
                    runs: (0..policies).map(|_| Vec::new()).collect(),
                });
                groups.len() - 1
            })
        };
        let mut choices = Choices::default();
        for (index, held) in node.runs.iter().enumerate() {
            let mut moved: Vec<Option<Moved>> = (0..held.len()).map(|_| None).collect();
            self.each(&mut moved, observer, |walker, place, slot| {
                self.move_on(walker, &held[place], slot)
            })?;
            for (live, moved) in held.iter().zip(moved) {
                let moved = moved.expect("every run was moved");
                choices.add(index, policies, &moved);
                let Moved { step, snapshot, .. } = moved;
                let Some(step) = step else { continue };
                let at = group(step, &mut groups);
                groups[at].runs[index].push(Live {
                    run: live.run,
                    snapshot,
                });
            }
        }
        // Those that only a spread reaches.
        for exact in node.exact.iter() {
            let steps = exact.at.iter().flat_map(|at| &at.next.steps);
            for (step, spread) in steps {
                if spread.total() > 0.0 {
                    group(step.clone(), &mut groups);
                }
            }
        }
        let whole: Vec<u64> = node.runs.iter().map(|held| held.len() as u64).collect();
        let mut spare = Vec::new();
        let mut children = Vec::with_capacity(groups.len());
        for Branch { step, mut runs } in groups {
            let states = node.exact.iter();
            let states = states.map(|exact| Stage::Open(exact.step(&step))).collect();
            let exact: Vec<Option<ExactStep>> =
                node.exact.iter().map(|exact| exact.child(&step)).collect();
            let mut chain = vec![step];
            let mut left = Vec::new();
            let states = self.extend(
                &mut runs, &mut chain, depth, states, &mut spare, &mut left, observer,
            )?;
            let leaf = match runs.iter().flatten().next() {
                Some(first) => first.snapshot.end().is_some(),
                None => {
                    let mut left = states.iter().filter_map(Stage::spread).flatten();
                    left.all(|(snapshot, _)| snapshot.end().is_some())
                }
            };
            let numbers = runs
                .iter()
                .zip(&whole)
                .zip(exact)
                .map(|((held, &whole), exact)| {
                    let runs = held.len() as u64;
                    ChildPolicy {
                        step: Chance::of(runs, whole),
                        here: Chance::of(runs, self.settings.runs.get()).expect("at least one run"),
                        exact,
                    }
                });
            let child = Child {
                chain: chain.iter().map(|key| self.step(key)).collect(),
                leaf,
                shown: false,
                policies: numbers.collect(),
            };
            children.push((child, chain, left));
        }
        let sampled = |policy: &ChildPolicy| policy.step.map_or(0.0, |step| step.share);
        let highest = |child: &Child, of: &dyn Fn(&ChildPolicy) -> f64| {
            let shares = child.policies.iter().map(of);
            shares.fold(0.0, f64::max)
        };
        children.sort_by_cached_key(|(child, ..)| {
            let chance = highest(child, &|p| p.exact.map_or_else(|| sampled(p), |e| e.step));
            // Chances that differ only by rounding are alike, and then the runs decide.
            let chance = (chance * 1e12).round() as i64;
            // The key of `total_cmp`.
            let runs = highest(child, &sampled).to_bits() as i64;
            (-chance, -runs, TreeStep::path_text(&child.chain))
        });
        let mut held = vec![0u64; policies];
        let mut shown = 0;
        let covered = |held: &[u64]| {
            let mut each = held.iter().zip(&whole);
            each.all(|(&held, &whole)| held as f64 >= self.settings.cover * whole as f64 - 1e-9)
        };
        for (child, ..) in &mut children {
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
            children[shown].0.shown = true;
            shown += 1;
        }
        let others = Others {
            children: children.len() - shown,
            policies: (0..policies)
                .map(|index| {
                    let hidden = || {
                        let each = children.iter().map(|(child, ..)| child);
                        each.filter(|child| !child.shown)
                    };
                    let runs = hidden().map(|child| child.policies[index].here.runs).sum();
                    let spread = node.exact[index].at.as_ref();
                    let exact = spread.filter(|at| at.spread.total() > 0.0).map(|_| {
                        let steps = hidden().filter_map(|child| child.policies[index].exact);
                        steps.fold(0.0, |total, exact| total + exact.step)
                    });
                    OtherPolicy {
                        runs,
                        share: Chance::of(runs, whole[index]).map(|chance| chance.share),
                        exact,
                    }
                })
                .collect(),
        };
        let mut here = Vec::new();
        choices.untaken(0, &mut here);
        Ok((children, others, here))
    }

    /// The numbers of a node with this path, for each policy.
    fn numbers(&self, node: &Kept, path: &[TreeStep]) -> Vec<NodePolicy> {
        let info = self.info();
        let exact = |index: usize| {
            let held = &node.runs[index];
            node.exact[index].numbers(
                &self.model,
                &self.rules,
                &self.layout,
                self.settings.states,
                path,
                || distinct(held),
            )
        };
        // Solving what follows can take a while, so each policy has a thread of its own.
        let count = node.runs.len();
        let exact: Vec<ExactNode> = if self.settings.threads.get() > 1 && count > 1 {
            thread::scope(|scope| {
                let exact = &exact;
                let handles: Vec<_> = (0..count)
                    .map(|index| scope.spawn(move || exact(index)))
                    .collect();
                let joined = handles.into_iter().map(|handle| handle.join());
                joined
                    .map(|found| found.unwrap_or_else(|e| panic::resume_unwind(e)))
                    .collect()
            })
        } else {
            (0..count).map(exact).collect()
        };
        let each = node.runs.iter().zip(self.ends_of(node)).zip(info.policies);
        each.zip(exact)
            .map(|(((held, ends), policy), exact)| {
                let count = held.len() as u64;
                NodePolicy {
                    policy,
                    here: Chance::of(count, self.settings.runs.get()).expect("there are runs"),
                    follows: (count > 0).then(|| self.follows(held, ends)),
                    state: (count > 0).then(|| self.state(held)),
                    exact,
                    what_if: None,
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

    /// The position of `win` among the outcomes, and that of `progress` among the metrics of
    /// `run_end`, if the project names them.
    fn signal_places(&self) -> (Option<usize>, Option<usize>) {
        let signals = self.model.signals.as_ref();
        let win = signals.and_then(|signals| Some(signals.win.as_ref()?.0));
        let progress = signals.and_then(|signals| {
            let wanted = signals.progress?;
            let metrics = &self.model.end_metrics;
            metrics.iter().position(|&metric| metric == wanted)
        });
        (win, progress)
    }

    /// What a force changes for the runs `held` that took it, of the `stood` at its node, with
    /// the ends before it and after it.
    fn what_if(&self, stood: u64, held: &[Live], before: &Ends, after: &Ends) -> WhatIf {
        let (win, progress) = self.signal_places();
        let runs = held.len() as u64;
        let exactly_alike = || Difference {
            difference: 0.0,
            low: Some(0.0),
            high: Some(0.0),
        };
        let win = win.map(|win| {
            let won = |ends: &Ends, live: &Live| {
                self.layout.outcome_of[ends.ends[live.run as usize] as usize] == win
            };
            let (mut forced, mut natural, mut both, mut changed) = (0u64, 0u64, 0u64, false);
            for live in held {
                let (now, then) = (won(after, live), won(before, live));
                forced += u64::from(now);
                natural += u64::from(then);
                both += u64::from(now && then);
                changed |= now != then;
            }
            if !changed {
                return exactly_alike();
            }
            let share = |count: u64| {
                let chance = Chance::of(count, runs).expect("some run changed");
                (chance.share, chance.low, chance.high)
            };
            let phi = correlation(both, forced, natural, runs);
            newcombe(phi, share(forced), share(natural))
        });
        let progress = progress.map(|at| {
            let width = self.model.end_metrics.len();
            let (mut moments, mut clusters) = (Moments::default(), Clusters::default());
            let mut changed = false;
            for live in held {
                let place = live.run as usize * width + at;
                let difference = after.metrics[place] - before.metrics[place];
                changed |= difference != 0.0;
                moments.push(difference, 1.0);
                clusters.push(difference, 1.0);
            }
            if !changed {
                return exactly_alike();
            }
            let variance = clusters.variance(runs as f64);
            let bounds = variance.map(|variance| normal(moments.mean, variance));
            Difference {
                difference: moments.mean,
                low: bounds.map(|b| b.0),
                high: bounds.map(|b| b.1),
            }
        });
        WhatIf {
            runs,
            stood,
            win,
            progress,
        }
    }

    /// How each policy after the first differs from it at a node with these
    /// runs and numbers.
    fn gaps(&self, node: &Kept, numbers: &[NodePolicy]) -> Vec<TreeGap> {
        let runs = &node.runs;
        let ends = self.ends_of(node);
        let (win, progress) = self.signal_places();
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
                    let (mean, variance) = self.metric_mean(&runs[index], &ends[index], at);
                    let (other, its) = self.metric_mean(&runs[0], &ends[0], at);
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
    Some(correlation(
        both as u64,
        a.len() as u64,
        b.len() as u64,
        whole,
    ))
}

/// The correlation, over `whole` pairs, of two yes-or-no values: `a` of the first are yes, `b` of
/// the second, and `both` of both. It is 0 where one of them never changes.
fn correlation(both: u64, a: u64, b: u64, whole: u64) -> f64 {
    let (both, a, b, whole) = (
        i128::from(both),
        i128::from(a),
        i128::from(b),
        i128::from(whole),
    );
    let scale = ((a * (whole - a)) as f64 * (b * (whole - b)) as f64).sqrt();
    if scale > 0.0 {
        ((both * whole - a * b) as f64 / scale).clamp(-1.0, 1.0)
    } else {
        0.0
    }
}

/// Tests that need the spreads themselves. Those of the public numbers are in `tests/tree.rs`.
#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;
    use crate::report::{ExactBasis, ExactFollows, Totals};
    use crate::{Registry, load};

    fn example(name: &str) -> Arc<Model> {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../examples")
            .join(name);
        let registry = Registry::default();
        let loaded = load(&registry, |file| {
            std::fs::read_to_string(folder.join(file)).map_err(|error| error.to_string())
        });
        Arc::new(Model::new(&loaded.into_project().unwrap(), &registry).unwrap())
    }

    fn tree(model: &Arc<Model>, runs: u64) -> Tree {
        let policies = match model.policies().next() {
            Some(_) => model.policies().map(|name| model.policy(name)).collect(),
            None => vec![None],
        };
        let settings = TreeSettings {
            runs: NonZeroU64::new(runs).unwrap(),
            threads: NonZeroUsize::new(4).unwrap(),
            ..TreeSettings::new(policies)
        };
        model.tree(settings, |_| {}).unwrap()
    }

    /// The node of a path, with the spreads there.
    fn held(tree: &Tree, path: &[TreeStep]) -> Kept {
        let keys: Vec<At> = path.iter().map(|s| tree.at(s).unwrap()).collect();
        match keys.is_empty() {
            true => tree.root(&|_| {}).unwrap().0,
            false => tree.node(&keys, &|_| {}).unwrap(),
        }
    }

    fn close(found: f64, expected: f64) {
        assert!(
            (found - expected).abs() < 1e-9,
            "{found} against {expected}"
        );
    }

    /// What follows from each state of a spread on its own, weighted by its chance. This solves
    /// each state by itself, and not all of them at once as the tree does.
    fn each_solved(model: &Model, spread: &[(Snapshot, f64)], follows: &ExactFollows) {
        let total: f64 = spread.iter().map(|(_, c)| c).sum();
        let mut ends = vec![0.0; follows.ends.len()];
        for (snapshot, chance) in spread {
            let solution = model.solve(snapshot.clone(), 5_000_000).unwrap();
            for end in &solution.ends {
                let name = model.name(end.node).1;
                let at = follows.ends.iter().position(|e| e.node == name).unwrap();
                ends[at] += chance / total * end.chance;
            }
        }
        for (end, expected) in follows.ends.iter().zip(ends) {
            close(end.share, expected);
        }
    }

    #[test]
    fn every_node_of_coinflip_is_exact_from_the_start() {
        let model = example("coinflip");
        let tree = tree(&model, 2000);
        let mut open = vec![Vec::new()];
        let mut won = 0.0;
        let mut nodes = 0;
        while let Some(path) = open.pop() {
            let node = tree.open(&path, |_| {}).unwrap();
            let start = [&node.path[..], &node.chain].concat();
            let exact = &node.policies[0].exact;
            assert!(matches!(exact.basis, ExactBasis::Start { .. }));
            let follows = exact.follows.as_ref().unwrap();
            let kept = held(&tree, &path);
            let spread = &kept.exact[0].at.as_ref().unwrap().spread;
            each_solved(&model, &spread.states, follows);
            nodes += 1;
            let mut sum = exact.unfinished;
            for child in node.children {
                let found = child.policies[0].exact.unwrap();
                sum += found.step;
                close(found.here.unwrap(), exact.here.unwrap() * found.step);
                let path = [&start[..], &child.chain].concat();
                if child.leaf {
                    let end = path.last().unwrap();
                    if end.way == "win" {
                        won += found.here.unwrap();
                    }
                } else {
                    open.push(path);
                }
            }
            close(sum, 1.0);
        }
        assert!(nodes > 5);
        close(won, 0.68256);
    }

    #[test]
    fn the_exact_steps_of_tower_add_up_at_three_levels() {
        let model = example("tower");
        let tree = tree(&model, 1000);
        let mut open = vec![(Vec::new(), 0)];
        while let Some((path, level)) = open.pop() {
            let node = tree.open(&path, |_| {}).unwrap();
            let start = [&node.path[..], &node.chain].concat();
            for (index, held) in node.policies.iter().enumerate() {
                let exact = &held.exact;
                assert!(matches!(exact.basis, ExactBasis::Start { .. }), "{path:?}");
                let steps = node.children.iter().map(|c| c.policies[index].exact);
                let mut sum = exact.unfinished;
                for found in steps.flatten() {
                    sum += found.step;
                    close(found.here.unwrap(), exact.here.unwrap() * found.step);
                }
                if exact.here.unwrap() > 0.0 {
                    close(sum, 1.0);
                }
            }
            for child in node.children.iter().filter(|c| c.shown && !c.leaf) {
                if level < 2 {
                    open.push(([&start[..], &child.chain].concat(), level + 1));
                }
            }
        }
    }

    #[test]
    fn what_follows_is_what_the_solver_says_from_each_state_of_shop() {
        let model = example("shop");
        let tree = tree(&model, 1000);
        let mut open = vec![(Vec::new(), 0)];
        let (mut alone, mut several) = (0, 0);
        while let Some((path, level)) = open.pop() {
            let node = tree.open(&path, |_| {}).unwrap();
            let kept = held(&tree, &path);
            for (found, exact) in node.policies.iter().zip(kept.exact.iter()) {
                if let Some(follows) = &found.exact.follows {
                    let states = &exact.at.as_ref().unwrap().spread.states;
                    each_solved(&model, states, follows);
                    match states.len() {
                        1 => alone += 1,
                        _ => several += 1,
                    }
                }
            }
            let start = [&node.path[..], &node.chain].concat();
            for child in node.children.iter().filter(|c| c.shown && !c.leaf) {
                if level < 2 {
                    open.push(([&start[..], &child.chain].concat(), level + 1));
                }
            }
        }
        assert!(alone > 0 && several > 0, "{alone} {several}");
    }

    const CHOICE: &str = "climb.fight: cleared > climb.at_top: between";
    const BETWEEN: &str = "climb.between";

    fn parsed(text: &str) -> Vec<TreeStep> {
        TreeStep::parse_path(text).unwrap()
    }

    fn big_spender(model: &Arc<Model>, runs: u64) -> Tree {
        let settings = TreeSettings {
            runs: NonZeroU64::new(runs).unwrap(),
            threads: NonZeroUsize::new(4).unwrap(),
            // What follows a forced option needs more states than the usual limit.
            states: 5_000_000,
            ..TreeSettings::new(vec![model.policy("big_spender")])
        };
        model.tree(settings, |_| {}).unwrap()
    }

    #[test]
    fn what_follows_a_forced_option_is_what_the_solver_says_of_it_taken_by_hand() {
        let model = example("tower");
        let tree = big_spender(&model, 10_000);
        let before = held(&tree, &parsed(CHOICE));
        let states = &before.exact[0].at.as_ref().unwrap().spread.states;
        // The second option of `climb.between` is `train`.
        let by_hand: Vec<(Snapshot, f64)> = states
            .iter()
            .map(|(state, chance)| (model.taken_by_hand(state.clone(), 1), *chance))
            .collect();
        let solved = model.solve_spread(&by_hand, 5_000_000).unwrap();
        let layout = Layout::new(&model);
        let totals = Totals::new(&model, &layout, &solved.ends).unwrap();
        let total: f64 = by_hand.iter().map(|(_, chance)| chance).sum();

        let path = parsed(&format!("{CHOICE} > force {BETWEEN}: train"));
        let node = tree.open(&path, |_| {}).unwrap();
        let found = &node.policies[0];
        let follows = found.exact.follows.as_ref().unwrap();
        println!("{} states", states.len());
        for (at, outcome) in follows.outcomes.iter().enumerate() {
            close(outcome.share, totals.outcomes[at] / total);
        }
        for (metric, (index, recorded)) in follows.metrics.iter().zip(&totals.metrics) {
            assert_eq!(metric.metric, model.metrics[*index].name);
            close(metric.mean.unwrap(), recorded.cells[0].moments.mean);
        }
        let sampled = found.follows.as_ref().unwrap();
        for (sampled, exact) in sampled.outcomes.iter().zip(&follows.outcomes) {
            assert!(sampled.low <= exact.share && exact.share <= sampled.high);
            println!(
                "{:?}: exact {} sampled {} ({}, {})",
                exact.outcome, exact.share, sampled.share, sampled.low, sampled.high
            );
        }
        for (sampled, exact) in sampled.metrics.iter().zip(&follows.metrics) {
            let mean = exact.mean.unwrap();
            println!(
                "{}: exact {mean} sampled {} ({:?}, {:?})",
                exact.metric, sampled.mean, sampled.low, sampled.high
            );
            assert!(sampled.low.unwrap() <= mean && mean <= sampled.high.unwrap());
        }
        println!("{:?}", found.what_if);
    }

    #[test]
    fn forced_interval_holds_the_exact_share_about_as_often_as_it_should() {
        let model = example("tower");
        let path = parsed(&format!("{CHOICE} > force {BETWEEN}: train"));
        let won = |outcome: &Option<String>| outcome.as_deref() == Some("win");
        let node = big_spender(&model, 1000).open(&path, |_| {}).unwrap();
        let follows = node.policies[0].exact.follows.clone().unwrap();
        let exact = follows.outcomes.iter().find(|o| won(&o.outcome)).unwrap();
        let mut held = 0;
        for seed in 0..200 {
            let settings = TreeSettings {
                seed,
                runs: NonZeroU64::new(2000).unwrap(),
                threads: NonZeroUsize::new(4).unwrap(),
                // The exact numbers are not looked at.
                states: 1000,
                ..TreeSettings::new(vec![model.policy("big_spender")])
            };
            let tree = model.tree(settings, |_| {}).unwrap();
            let node = tree.open(&path, |_| {}).unwrap();
            let follows = node.policies[0].follows.as_ref().unwrap();
            let found = follows.outcomes.iter().find(|o| won(&o.outcome)).unwrap();
            held += u32::from(found.low <= exact.share && exact.share <= found.high);
        }
        println!("held {held} of 200, exact {}", exact.share);
        assert!((185..=200).contains(&held), "{held}");
    }

    #[test]
    fn a_policy_forced_to_its_own_way_makes_the_same_run() {
        let model = example("tower");
        for name in ["big_spender", "random"] {
            let policy = model.policy(name);
            let rules = Arc::new(Rules::new(&model, &["shop".to_string()]).unwrap());
            let mut walker = Walker::new(&model, &rules);
            let mut forced_steps = 0;
            for run in 0..300 {
                walker.start(policy, 1, run).unwrap();
                let plain = walker.snapshot().clone();
                let mut natural = Walker::new(&model, &rules);
                natural.load(&plain);
                loop {
                    let mut ways = Vec::new();
                    let choice = natural.offered(&mut ways).unwrap();
                    let before = natural.snapshot().clone();
                    let Some(step) = natural.advance().unwrap() else {
                        break;
                    };
                    if choice.is_some() {
                        walker.load(&before);
                        assert_eq!(walker.force(&step).unwrap(), Some(step));
                        assert_eq!(walker.snapshot(), natural.snapshot(), "{name}, run {run}");
                        forced_steps += 1;
                    }
                }
                let mut whole = model.start(policy, 1, run);
                whole.finish().unwrap();
                let (end, metrics) = model.finish(plain).unwrap();
                assert_eq!(Some(end), whole.snapshot().end());
                let records = whole.records();
                let records = &records[records.len() - metrics.len()..];
                assert!(records.iter().map(|r| r.value).eq(metrics));
            }
            assert!(forced_steps > 300);
        }
    }

    #[test]
    fn two_forces_give_the_numbers_of_both_taken_by_hand() {
        let model = example("tower");
        let runs = 2000;
        let tree = big_spender(&model, runs);
        let train = format!("{CHOICE} > force {BETWEEN}: train");
        let path = parsed(&format!("{train} > {train}"));
        let node = tree.open(&path, |_| {}).unwrap();
        let found = &node.policies[0];

        let between = |snapshot: &Snapshot| {
            let node = snapshot.position();
            node.is_some_and(|node| model.name(node).1 == "between")
        };
        let policy = model.policy("big_spender");
        let (mut arrived, mut won, mut floors) = (0u64, 0u64, 0.0);
        for number in 0..runs {
            let mut snapshot = model.start(policy, 1, number).into_snapshot();
            let mut forced = 0;
            loop {
                if forced < 2 && between(&snapshot) {
                    snapshot = model.taken_by_hand(snapshot, 1);
                    forced += 1;
                    continue;
                }
                let mut run = model.resume(snapshot);
                if !run.step().unwrap() {
                    snapshot = run.into_snapshot();
                    break;
                }
                snapshot = run.into_snapshot();
                if snapshot.end().is_some() {
                    break;
                }
            }
            if forced < 2 {
                continue;
            }
            arrived += 1;
            let end = snapshot.end().unwrap();
            won += u64::from(model.outcome(end) == Some("win"));
            let (_, values) = model.finish(snapshot.clone()).unwrap();
            let at = model.end_metrics.iter().position(|&m| {
                let metric = &model.metrics[m];
                metric.name == "floor_reached"
            });
            floors += values[at.unwrap()];
        }
        assert_eq!(found.here.runs, arrived);
        let follows = found.follows.as_ref().unwrap();
        let wins = follows.outcomes.iter();
        let mut wins = wins.filter(|o| o.outcome.as_deref() == Some("win"));
        assert_eq!(wins.next().unwrap().runs, won);
        let mean = follows.metrics.iter().find(|m| m.metric == "floor_reached");
        close(mean.unwrap().mean, floors / arrived as f64);

        // A forced and a natural path are kept apart.
        let natural = parsed(&format!("{CHOICE} > {BETWEEN}: shop"));
        let forced = parsed(&format!("{CHOICE} > force {BETWEEN}: shop"));
        tree.open(&forced, |_| {}).unwrap();
        let after = tree.open(&natural, |_| {}).unwrap();
        let fresh = big_spender(&model, runs).open(&natural, |_| {}).unwrap();
        assert_eq!(after, fresh);
        assert!(after.policies[0].what_if.is_none());
    }
}
