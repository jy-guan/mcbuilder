//! The statistics of many runs, or their exact values. See `docs/RESULTS.md`
//! for what each part means. Serialized, a report is the JSON described there.

mod bins;
mod choices;
mod combos;
mod exact;
mod options;
mod signals;
mod stats;
mod tree;

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use serde::Serialize;

pub use self::bins::Bins;
use self::choices::Counts;
pub use self::choices::{ChoiceReport, OptionCount};
pub use self::combos::{
    Combo, ComboRunError, ComboSettings, CombosError, CombosPolicy, CombosReport, CouldMiss, Held,
};
pub use self::exact::{ExactBasis, ExactFollows, ExactMetric, ExactNode, ExactStep, HIGHER_LIMIT};
pub use self::options::{
    Mean, Measure, OptionResult, OptionsError, OptionsPolicy, OptionsReport, TestedChoice,
    TestedOption, TrialError,
};
pub use self::signals::{Difference, Gap, Losses, Near, PolicySignals, Signals, Waits, WallRow};
use self::stats::{Clusters, Dist, Moments, effective, key, normal, value_of, wilson};
pub use self::tree::{
    Chance, Child, ChildPolicy, CollectionHere, Follows, Found, FoundPath, HeldIn, ItemShare,
    Matched, MetricMean, NodePolicy, Opened, OtherPaths, OtherPolicy, Others, Search, Searched,
    Spread, StateHere, StatusHere, TextShare, Tree, TreeError, TreeGap, TreeInfo, TreeSettings,
    TreeStep, Untaken, VariableHere, WhatIf,
};
use crate::error::Error;
pub use crate::runtime::Value;
use crate::runtime::{
    End, Failure, Metric, Model, NodeId, Observer, Plan, PolicyId, Record, Run, SimulateError,
    Unsolved, env, problem,
};

/// The most groups a metric may have.
const GROUPS: usize = 1000;

/// The most different values whose shares are given.
const VALUES: usize = 50;

/// The statistics of a simulation.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct Report {
    /// The project's name, if it has one.
    pub project: Option<String>,
    pub seed: u64,
    /// Runs of each policy.
    pub runs: u64,
    pub campaign: u64,
    /// `None` if the project has none.
    pub signals: Option<Signals>,
    /// Between each pair of policies. It is empty if there are none to give.
    pub gaps: Vec<Gap>,
    pub policies: Vec<PolicyReport>,
}

/// What one policy did.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct PolicyReport {
    /// `None` if the project has no policies.
    pub policy: Option<String>,
    /// In the order of the start graph's file.
    pub outcomes: Vec<OutcomeShare>,
    /// Every `end` node of the start graph, in file order.
    pub ends: Vec<EndShare>,
    /// Empty without campaigns.
    pub first: Vec<First>,
    pub metrics: Vec<MetricReport<Summary>>,
    /// Each `choice` node, in the order of the files.
    pub choices: Vec<ChoiceReport>,
    /// `None` if the project has no signals.
    pub signals: Option<PolicySignals>,
}

/// The runs that ended with an outcome.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct OutcomeShare {
    /// `None` for `end` nodes without one.
    pub outcome: Option<String>,
    pub runs: u64,
    pub share: f64,
    /// The 95% interval of the share.
    pub low: f64,
    pub high: f64,
}

/// The runs that ended at a node.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct EndShare {
    pub node: String,
    pub outcome: Option<String>,
    pub runs: u64,
    pub share: f64,
    pub low: f64,
    pub high: f64,
}

/// How long players take to see an outcome.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct First {
    pub outcome: Option<String>,
    pub players: u64,
    /// The share of players who saw it at all.
    pub reached: f64,
    pub low: f64,
    pub high: f64,
    /// Runs until the first one, which the number includes. `None` if beyond the campaign.
    pub quantiles: Quantiles<Option<u64>>,
}

/// The values at 5%, 25%, 50%, 75% and 95%.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct Quantiles<T> {
    #[serde(rename = "0.05")]
    pub p5: T,
    #[serde(rename = "0.25")]
    pub p25: T,
    #[serde(rename = "0.5")]
    pub p50: T,
    #[serde(rename = "0.75")]
    pub p75: T,
    #[serde(rename = "0.95")]
    pub p95: T,
}

impl<T> Quantiles<T> {
    /// Each made from its percentage.
    fn from_percent(of: impl Fn(u8) -> T) -> Self {
        Self {
            p5: of(5),
            p25: of(25),
            p50: of(50),
            p75: of(75),
            p95: of(95),
        }
    }
}

/// One metric, summarized as a whole and in parts.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts", ts(concrete(S = Summary)))]
pub struct MetricReport<S> {
    pub metric: String,
    /// The event it is recorded at, or `run_end`.
    pub at: String,
    /// `number` or `boolean`.
    #[serde(rename = "type")]
    #[cfg_attr(feature = "ts", ts(type = "\"number\" | \"boolean\""))]
    pub kind: &'static str,
    pub all: S,
    /// For each value of `by`, in order.
    pub by: Vec<ByGroup<S>>,
    /// For each outcome, if recorded at `run_end`.
    pub outcomes: Vec<ByOutcome<S>>,
}

/// The recordings with one value of `by`.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts", ts(concrete(S = Summary)))]
pub struct ByGroup<S> {
    pub group: Value,
    /// In an exact report, the chance it covers.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub share: Option<f64>,
    #[serde(flatten)]
    pub summary: S,
}

/// The recordings of runs with one outcome.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts", ts(concrete(S = Summary)))]
pub struct ByOutcome<S> {
    pub outcome: Option<String>,
    /// In an exact report, the chance it covers.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub share: Option<f64>,
    #[serde(flatten)]
    pub summary: S,
}

/// Sampled recordings. Without any, only `count` and `values` say something.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct Summary {
    pub count: u64,
    pub mean: Option<f64>,
    /// The 95% interval of the mean. `None` if only one player has records.
    pub low: Option<f64>,
    pub high: Option<f64>,
    /// The sample standard deviation.
    pub sd: Option<f64>,
    pub min: Option<f64>,
    pub max: Option<f64>,
    pub quantiles: Quantiles<Option<f64>>,
    /// `None` if there are more than 50 different values.
    pub values: Option<Vec<ValueShare>>,
    /// `None` if every policy has at most 50 different values here, or if this one has no records.
    /// Also `None` if the numbers are too extreme for finite edges.
    pub bins: Option<Bins>,
}

/// The exact distribution of what is recorded.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ExactSummary {
    pub mean: Option<f64>,
    /// The population standard deviation.
    pub sd: Option<f64>,
    pub min: Option<f64>,
    pub max: Option<f64>,
    pub quantiles: Quantiles<Option<f64>>,
    pub values: Option<Vec<ValueShare>>,
}

/// How often a value was recorded.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct ValueShare {
    pub value: f64,
    /// Of the recordings summarized.
    pub share: f64,
}

/// The exact chances of a project.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ExactReport {
    pub project: Option<String>,
    pub policies: Vec<ExactPolicy>,
}

/// The exact chances under one policy, for the first run of a new player.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ExactPolicy {
    pub policy: Option<String>,
    /// How many states were followed.
    pub states: usize,
    /// The chance of a run beyond the step limit.
    pub unfinished: f64,
    pub outcomes: Vec<ExactOutcome>,
    pub ends: Vec<ExactEnd>,
    /// Only those recorded at `run_end`.
    pub metrics: Vec<MetricReport<ExactSummary>>,
}

/// The chance of an outcome.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct ExactOutcome {
    pub outcome: Option<String>,
    pub share: f64,
}

/// The chance of an end at a node.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct ExactEnd {
    pub node: String,
    pub outcome: Option<String>,
    pub share: f64,
}

/// Why there is no report.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReportError {
    /// A run failed.
    Failed(Failure),
    /// A metric has too many groups.
    Groups(Error),
    /// The runs are too many to number.
    TooManyRuns,
    /// The observer asked to stop.
    Stopped,
}

impl fmt::Display for ReportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Failed(failure) => failure.fmt(f),
            Self::Groups(error) => error.fmt(f),
            Self::TooManyRuns => f.write_str("there are too many runs to number"),
            Self::Stopped => SimulateError::Stopped.fmt(f),
        }
    }
}

impl std::error::Error for ReportError {}

/// Why there is no report of several policies.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PolicyError {
    /// The policy being simulated.
    pub policy: Option<PolicyId>,
    /// Its name.
    pub name: Option<String>,
    pub error: ReportError,
}

/// A failed run is named along with its policy.
impl fmt::Display for PolicyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let ReportError::Failed(failure) = &self.error else {
            return self.error.fmt(f);
        };
        write!(f, "run {}", failure.run)?;
        if let Some(name) = &self.name {
            write!(f, " under policy '{name}'")?;
        }
        write!(f, " failed: {}", failure.error)
    }
}

impl std::error::Error for PolicyError {}

/// Lends an observer to one of several simulations.
struct Lent<'a, O>(&'a O);

impl<O: Observer> Observer for Lent<'_, O> {
    fn progress(&self, runs: u64) {
        self.0.progress(runs);
    }

    fn stopped(&self) -> bool {
        self.0.stopped()
    }
}

/// Why there is no exact report.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExactError {
    /// The project could not be solved, or a metric could not be worked out.
    Unsolved(Unsolved),
    /// A metric has too many groups.
    Groups(Error),
}

impl fmt::Display for ExactError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unsolved(unsolved) => unsolved.fmt(f),
            Self::Groups(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for ExactError {}

/// The ways a run of a model can end.
struct Layout {
    /// The `end` nodes of the start graph.
    ends: Vec<NodeId>,
    /// Their outcomes, in order of first appearance.
    outcomes: Vec<Option<String>>,
    /// The outcome of each end.
    outcome_of: Vec<usize>,
    /// The position in `ends` of each node that is one.
    end_at: Vec<usize>,
}

impl Layout {
    fn new(model: &Model) -> Self {
        let ends: Vec<NodeId> = model.ends().collect();
        let mut outcomes: Vec<Option<String>> = Vec::new();
        let mut outcome_of = Vec::with_capacity(ends.len());
        let mut end_at = vec![usize::MAX; model.node_count()];
        for (index, &end) in ends.iter().enumerate() {
            let outcome = model.outcome(end).map(str::to_string);
            let found = outcomes.iter().position(|known| *known == outcome);
            outcome_of.push(found.unwrap_or_else(|| {
                outcomes.push(outcome);
                outcomes.len() - 1
            }));
            end_at[end.0] = index;
        }
        Self {
            ends,
            outcomes,
            outcome_of,
            end_at,
        }
    }
}

/// What the ends of a solution add up to.
struct Totals {
    /// The chance of each `end` node of the layout.
    ends: Vec<f64>,
    /// The chance of each outcome of the layout.
    outcomes: Vec<f64>,
    /// Each metric recorded at `run_end`, with its position among the metrics.
    metrics: Vec<(usize, Recorded)>,
}

impl Totals {
    fn new(model: &Model, layout: &Layout, solved: &[End]) -> Result<Self, Unsolved> {
        let count = layout.outcomes.len();
        let mut ends = vec![0.0; layout.ends.len()];
        let mut outcomes = vec![0.0; count];
        let mut metrics: Vec<(usize, Recorded)> = model
            .end_metrics
            .iter()
            .map(|&index| (index, Recorded::new(count)))
            .collect();
        for end in solved {
            let at = layout.end_at[end.node.0];
            let outcome = layout.outcome_of[at];
            ends[at] += end.chance;
            outcomes[outcome] += end.chance;
            if end.chance == 0.0 {
                continue;
            }
            for (index, recorded) in &mut metrics {
                let metric = &model.metrics[*index];
                let env = env(&end.state);
                let value = |formula: &crate::runtime::Formula| {
                    let value = formula.code.eval(&env);
                    let value = value.map_err(|fault| fault.at(&formula.origin));
                    value.map(|value| value + 0.0).map_err(Unsolved::Failed)
                };
                let recording = value(&metric.value)?;
                let group = match &metric.by {
                    Some(by) => recorded.group(key(value(by)?)),
                    None => None,
                };
                for cell in [Some(0), Some(1 + outcome), group].into_iter().flatten() {
                    recorded.cells[cell].add(recording, end.chance);
                }
            }
        }
        Ok(Self {
            ends,
            outcomes,
            metrics,
        })
    }
}

/// The recordings of one metric, or of a part of them.
#[derive(Debug, Clone, Default)]
struct Cell {
    moments: Moments,
    dist: Dist,
    clusters: Clusters,
    /// The sum and number of the current player's recordings.
    sum: f64,
    count: f64,
    /// Chosen once every policy has been simulated.
    bins: Option<Bins>,
}

impl Cell {
    fn add(&mut self, value: f64, weight: f64) {
        self.moments.push(value, weight);
        self.dist.add(value, weight);
    }

    fn merge(&mut self, other: Cell) {
        self.moments.merge(&other.moments);
        self.dist.merge(other.dist);
        self.clusters.merge(&other.clusters);
    }

    /// Mean, sd, min, max, quantiles and values. `slack` and `sample` are 0 and
    /// 1 for samples, and tiny and 0 for exact chances.
    fn spread(&self, slack: f64, sample: f64) -> ExactSummary {
        let moments = &self.moments;
        let total = moments.weight;
        let some = total > 0.0;
        let range = (moments.min, moments.max);
        let values = self.dist.values(VALUES);
        ExactSummary {
            mean: some.then_some(moments.mean),
            sd: (total > sample).then(|| (moments.m2 / (total - sample)).sqrt()),
            min: some.then_some(moments.min),
            max: some.then_some(moments.max),
            quantiles: Quantiles::from_percent(|percent| {
                self.dist.quantile(f64::from(percent), total, slack, range)
            }),
            values: values.map(|values| {
                let shares = values.map(|(value, weight)| ValueShare {
                    value,
                    share: weight / total,
                });
                shares.collect()
            }),
        }
    }

    fn summary(&self, players: u64) -> Summary {
        let spread = self.spread(0.0, 1.0);
        let interval = self
            .clusters
            .variance(players as f64)
            .map(|variance| normal(self.moments.mean, variance));
        Summary {
            count: self.moments.weight as u64,
            mean: spread.mean,
            low: interval.map(|(low, _)| low),
            high: interval.map(|(_, high)| high),
            sd: spread.sd,
            min: spread.min,
            max: spread.max,
            quantiles: spread.quantiles,
            values: spread.values,
            bins: self.bins.clone(),
        }
    }
}

/// The recordings of one metric.
#[derive(Debug, Clone)]
struct Recorded {
    /// All of them, then those of each outcome if it is recorded at the end,
    /// then each group.
    cells: Vec<Cell>,
    /// The cell of each value of `by`, by its key.
    groups: BTreeMap<i64, usize>,
    /// Whether there were more groups than the limit. In that case the report does not keep them.
    too_many: bool,
}

impl Recorded {
    fn new(outcomes: usize) -> Self {
        Self {
            cells: vec![Cell::default(); 1 + outcomes],
            groups: BTreeMap::new(),
            too_many: false,
        }
    }

    /// The cell of a group, unless that makes too many.
    fn group(&mut self, by: i64) -> Option<usize> {
        if let Some(&cell) = self.groups.get(&by) {
            return Some(cell);
        }
        self.too_many |= self.groups.len() == GROUPS;
        if self.too_many {
            return None;
        }
        self.groups.insert(by, self.cells.len());
        self.cells.push(Cell::default());
        Some(self.cells.len() - 1)
    }

    fn merge(&mut self, mut other: Recorded) {
        let fixed = self.cells.len() - self.groups.len();
        for (mine, theirs) in self.cells.iter_mut().zip(other.cells.drain(..fixed)) {
            mine.merge(theirs);
        }
        self.too_many |= other.too_many;
        for (by, cell) in other.groups {
            if let Some(mine) = self.group(by) {
                self.cells[mine].merge(std::mem::take(&mut other.cells[cell - fixed]));
            }
        }
    }
}

/// The runs that ended one way.
#[derive(Debug, Clone, Default)]
struct Seen {
    runs: u64,
    /// Those of the current player.
    current: u64,
    /// How many of their runs ended so, over the players with any.
    players: Moments,
}

/// What a chunk of a simulation has seen.
struct Tally {
    /// For each end, then each outcome.
    seen: Vec<Seen>,
    /// The entries of `seen` that the current player has touched.
    touched: Vec<usize>,
    /// The current player's run, from 1, that first had each outcome, or 0.
    first: Vec<u64>,
    /// For each outcome, how many players first had it at each run.
    firsts: Vec<BTreeMap<u64, u64>>,
    metrics: Vec<Recorded>,
    choices: Counts,
    /// The metric and cell of those the current player has touched.
    cells: Vec<(usize, usize)>,
    /// `None` if the project has no signals.
    signals: Option<Box<signals::Tally>>,
}

impl Tally {
    fn new(model: &Model, layout: &Layout, plan: &Plan, compared: bool) -> Self {
        let campaign = plan.campaign.get();
        let signals = signals::Tally::new(model, plan.players, campaign, compared);
        let outcomes = layout.outcomes.len();
        let metrics = model.metrics.iter().map(|metric| {
            let at_end = metric.at == "run_end";
            Recorded::new(if at_end { outcomes } else { 0 })
        });
        Self {
            seen: vec![Seen::default(); layout.ends.len() + outcomes],
            touched: Vec::new(),
            first: vec![0; outcomes],
            firsts: vec![BTreeMap::new(); outcomes],
            metrics: metrics.collect(),
            choices: Counts::new(model),
            cells: Vec::new(),
            signals: signals.map(Box::new),
        }
    }

    fn add(&mut self, model: &Model, layout: &Layout, run: &Run, campaign: u64) {
        self.choices.add(model, run);
        let snapshot = run.snapshot();
        let node = snapshot.end().expect("a finished run");
        let end = layout.end_at[node.0];
        let outcome = layout.outcome_of[end];
        for index in [end, layout.ends.len() + outcome] {
            let seen = &mut self.seen[index];
            seen.runs += 1;
            if campaign > 1 {
                if seen.current == 0 {
                    self.touched.push(index);
                }
                seen.current += 1;
            }
        }
        let index = snapshot.run() % campaign;
        if campaign > 1 && self.first[outcome] == 0 {
            self.first[outcome] = index + 1;
        }
        for &record in run.records() {
            self.record(outcome, record);
        }
        if let Some(signals) = &mut self.signals {
            signals.add(run, outcome);
        }
        if index + 1 == campaign {
            if let Some(signals) = &mut self.signals {
                signals.next_player(snapshot.run() / campaign);
            }
            self.next_player();
        }
    }

    fn record(&mut self, outcome: usize, record: Record) {
        let Record { metric, value, by } = record;
        let recorded = &mut self.metrics[metric];
        let fixed = recorded.cells.len() - recorded.groups.len();
        let by_outcome = (fixed > 1).then_some(1 + outcome);
        let group = by.and_then(|by| recorded.group(key(by)));
        for cell in [Some(0), by_outcome, group].into_iter().flatten() {
            let held = &mut recorded.cells[cell];
            held.add(value, 1.0);
            if held.count == 0.0 {
                self.cells.push((metric, cell));
            }
            held.sum += value;
            held.count += 1.0;
        }
    }

    fn next_player(&mut self) {
        for index in self.touched.drain(..) {
            let seen = &mut self.seen[index];
            seen.players.push(seen.current as f64, 1.0);
            seen.current = 0;
        }
        for (first, players) in self.first.iter_mut().zip(&mut self.firsts) {
            if *first != 0 {
                *players.entry(*first).or_insert(0) += 1;
                *first = 0;
            }
        }
        for (metric, cell) in self.cells.drain(..) {
            let cell = &mut self.metrics[metric].cells[cell];
            cell.clusters.push(cell.sum, cell.count);
            cell.sum = 0.0;
            cell.count = 0.0;
        }
    }

    fn merge(&mut self, other: Tally) {
        for (mine, theirs) in self.seen.iter_mut().zip(other.seen) {
            mine.runs += theirs.runs;
            mine.players.merge(&theirs.players);
        }
        for (mine, theirs) in self.firsts.iter_mut().zip(other.firsts) {
            for (run, players) in theirs {
                *mine.entry(run).or_insert(0) += players;
            }
        }
        for (mine, theirs) in self.metrics.iter_mut().zip(other.metrics) {
            mine.merge(theirs);
        }
        self.choices.merge(&other.choices);
        if let (Some(mine), Some(theirs)) = (&mut self.signals, other.signals) {
            mine.merge(*theirs);
        }
    }
}

fn first(outcome: Option<String>, seen: &BTreeMap<u64, u64>, players: u64) -> First {
    let saw: u64 = seen.values().sum();
    let reached = saw as f64 / players as f64;
    let (low, high) = wilson(reached, players as f64);
    let quantiles = Quantiles::from_percent(|percent| {
        let needed = u128::from(percent) * u128::from(players);
        let mut below = 0;
        seen.iter()
            .find(|&(_, &count)| {
                below += u128::from(count);
                below * 100 >= needed
            })
            .map(|(&run, _)| run)
    });
    First {
        outcome,
        players,
        reached,
        low,
        high,
        quantiles,
    }
}

/// The groups of a metric in order, or what is wrong with them.
fn groups<S>(
    model: &Model,
    metric: usize,
    recorded: &Recorded,
    summarize: impl Fn(&Cell) -> (Option<f64>, S),
) -> Result<Vec<ByGroup<S>>, Error> {
    let metric = &model.metrics[metric];
    let Some(by) = &metric.by else {
        return Ok(Vec::new());
    };
    if recorded.too_many {
        let message = format!("the metric has more than {GROUPS} groups");
        return Err(problem(&by.origin, message));
    }
    let mut groups: Vec<ByGroup<S>> = recorded
        .groups
        .iter()
        .map(|(&group, &cell)| {
            let (share, summary) = summarize(&recorded.cells[cell]);
            ByGroup {
                group: by.result(value_of(group)),
                share,
                summary,
            }
        })
        .collect();
    // Numbers and booleans are in order already.
    groups.sort_by(|a, b| match (&a.group, &b.group) {
        (Value::Text(a), Value::Text(b)) => a.cmp(b),
        _ => std::cmp::Ordering::Equal,
    });
    Ok(groups)
}

/// Chooses the bins of every part of every metric, from the tallies of all the
/// policies.
fn choose_bins(tallies: &mut [Tally]) {
    let metrics = tallies.first().map_or(0, |tally| tally.metrics.len());
    for metric in 0..metrics {
        let recorded: Vec<&Recorded> = tallies.iter().map(|t| &t.metrics[metric]).collect();
        // The cell of each policy that has a part: all, each outcome, each group.
        let fixed = recorded[0].cells.len() - recorded[0].groups.len();
        let mut parts: Vec<Vec<(usize, usize)>> = (0..fixed)
            .map(|cell| (0..recorded.len()).map(|p| (p, cell)).collect())
            .collect();
        let groups: BTreeSet<i64> = recorded
            .iter()
            .flat_map(|r| r.groups.keys().copied())
            .collect();
        parts.extend(groups.iter().map(|by| {
            let cells = recorded.iter().enumerate();
            cells
                .filter_map(|(p, r)| Some((p, *r.groups.get(by)?)))
                .collect()
        }));
        for part in parts {
            let mut held: Vec<Option<&mut Cell>> = Vec::new();
            for (p, tally) in tallies.iter_mut().enumerate() {
                let cell = part.iter().find(|&&(policy, _)| policy == p);
                held.push(cell.map(|&(_, cell)| &mut tally.metrics[metric].cells[cell]));
            }
            share_bins(held.into_iter().flatten().collect());
        }
    }
    let losses = tallies
        .iter_mut()
        .filter_map(|t| t.signals.as_mut()?.losses());
    share_bins(losses.collect());
}

/// Gives the same part of each policy the same bins.
fn share_bins(cells: Vec<&mut Cell>) {
    let held: Vec<_> = cells.iter().map(|c| (&c.dist, &c.moments)).collect();
    let chosen = bins::choose(&held, VALUES);
    for (cell, bins) in cells.into_iter().zip(chosen) {
        cell.bins = bins;
    }
}

/// The report of one metric.
fn metric_report<S>(
    model: &Model,
    layout: &Layout,
    index: usize,
    recorded: &Recorded,
    summarize: impl Fn(&Cell) -> (Option<f64>, S),
) -> Result<MetricReport<S>, Error> {
    let metric = &model.metrics[index];
    let fixed = recorded.cells.len() - recorded.groups.len();
    let outcomes = layout.outcomes.iter().zip(&recorded.cells[1..fixed]);
    Ok(MetricReport {
        metric: metric.name.clone(),
        at: metric.at.clone(),
        kind: metric.kind(),
        all: summarize(&recorded.cells[0]).1,
        by: groups(model, index, recorded, &summarize)?,
        outcomes: outcomes
            .map(|(outcome, cell)| {
                let (share, summary) = summarize(cell);
                ByOutcome {
                    outcome: outcome.clone(),
                    share,
                    summary,
                }
            })
            .collect(),
    })
}

impl Metric {
    /// `number` or `boolean`, as reports name it.
    fn kind(&self) -> &'static str {
        match self.value.result(0.0) {
            Value::Boolean(_) => "boolean",
            _ => "number",
        }
    }
}

impl Model {
    /// Simulates a plan and reports its statistics. See [`Model::simulate`]. The report holds the
    /// one policy of the plan.
    pub fn report(&self, plan: &Plan, observer: impl Observer) -> Result<Report, ReportError> {
        self.report_policies(plan, &[plan.policy], observer)
            .map_err(|error| error.error)
    }

    /// One report of several policies, each simulated as [`Model::report`] does
    /// with `plan`, whose own policy is not used. The observer's progress adds
    /// up over all of them.
    pub fn report_policies(
        &self,
        plan: &Plan,
        policies: &[Option<PolicyId>],
        observer: impl Observer,
    ) -> Result<Report, Box<PolicyError>> {
        let failed = |policy: Option<PolicyId>, error| {
            Box::new(PolicyError {
                policy,
                name: policy.map(|id| self.policy_name(id).to_string()),
                error,
            })
        };
        let runs = plan.runs();
        let runs = runs.ok_or_else(|| failed(None, ReportError::TooManyRuns))?;
        let layout = Layout::new(self);
        let mut tallies = Vec::with_capacity(policies.len());
        for &policy in policies {
            let plan = Plan { policy, ..*plan };
            let compared = policies.len() > 1;
            let tally = self.tally(&layout, &plan, compared, Lent(&observer));
            tallies.push(tally.map_err(|error| failed(policy, error))?);
        }
        choose_bins(&mut tallies);
        let mut reports = Vec::with_capacity(policies.len());
        for (&policy, tally) in policies.iter().zip(&tallies) {
            let plan = Plan { policy, ..*plan };
            let report = self.summarize(&layout, &plan, runs, tally);
            reports.push(report.map_err(|error| failed(policy, ReportError::Groups(error)))?);
        }
        let seen: Vec<&signals::Tally> = tallies
            .iter()
            .filter_map(|tally| tally.signals.as_deref())
            .collect();
        let of_policies = signals::reports(&seen, plan.players, plan.campaign.get(), runs);
        for (report, signals) in reports.iter_mut().zip(of_policies) {
            report.signals = Some(signals);
        }
        Ok(Report {
            project: self.name.clone(),
            seed: plan.seed,
            runs,
            campaign: plan.campaign.get(),
            signals: signals::names(self),
            gaps: signals::gaps(&seen, &reports),
            policies: reports,
        })
    }

    /// Everything seen in the runs of a plan.
    fn tally(
        &self,
        layout: &Layout,
        plan: &Plan,
        compared: bool,
        observer: impl Observer,
    ) -> Result<Tally, ReportError> {
        let campaign = plan.campaign.get();
        let tally = self
            .simulate(
                plan,
                || Tally::new(self, layout, plan, compared),
                |tally, run| tally.add(self, layout, run, campaign),
                Tally::merge,
                observer,
            )
            .map_err(|error| match error {
                SimulateError::Failed(failure) => ReportError::Failed(failure),
                SimulateError::Stopped => ReportError::Stopped,
            })?;
        // Found now, before any later policy is simulated.
        for (index, recorded) in tally.metrics.iter().enumerate() {
            if recorded.too_many {
                groups(self, index, recorded, |_| (None, ())).map_err(ReportError::Groups)?;
            }
        }
        Ok(tally)
    }

    /// The report of one policy, from what its runs showed.
    fn summarize(
        &self,
        layout: &Layout,
        plan: &Plan,
        runs: u64,
        tally: &Tally,
    ) -> Result<PolicyReport, Error> {
        let campaign = plan.campaign.get();
        let players = plan.players;
        let share = |index: usize| {
            let seen = &tally.seen[index];
            let share = seen.runs as f64 / runs as f64;
            let independent = if campaign > 1 {
                effective(share, runs as f64, players as f64, &seen.players)
            } else {
                runs as f64
            };
            let (low, high) = wilson(share, independent);
            (seen.runs, share, low, high)
        };
        let outcomes = layout.outcomes.iter().enumerate().map(|(index, outcome)| {
            let (runs, share, low, high) = share(layout.ends.len() + index);
            OutcomeShare {
                outcome: outcome.clone(),
                runs,
                share,
                low,
                high,
            }
        });
        let ends = layout.ends.iter().enumerate().map(|(index, &node)| {
            let (runs, share, low, high) = share(index);
            EndShare {
                node: self.name(node).1.to_string(),
                outcome: layout.outcomes[layout.outcome_of[index]].clone(),
                runs,
                share,
                low,
                high,
            }
        });
        let firsts = layout.outcomes.iter().zip(&tally.firsts);
        let metrics = tally.metrics.iter().enumerate().map(|(index, recorded)| {
            metric_report(self, layout, index, recorded, |cell| {
                (None, cell.summary(players))
            })
        });
        Ok(PolicyReport {
            policy: plan.policy.map(|id| self.policy_name(id).to_string()),
            outcomes: outcomes.collect(),
            ends: ends.collect(),
            first: firsts
                .filter(|_| campaign > 1)
                .map(|(outcome, seen)| first(outcome.clone(), seen, players))
                .collect(),
            metrics: metrics.collect::<Result<_, _>>()?,
            choices: tally
                .choices
                .report(self)
                .into_iter()
                .map(|(node, _)| node)
                .collect(),
            signals: None,
        })
    }

    /// The exact chances under one policy, for the first run of a new player. See [`Model::solve`],
    /// which also explains `most` and `progress`.
    pub fn report_exact(
        &self,
        policy: Option<PolicyId>,
        most: usize,
        progress: impl FnMut(usize),
    ) -> Result<ExactReport, ExactError> {
        let start = self.start(policy, 0, 0).into_snapshot();
        let solution = self
            .solve_with(start, most, progress)
            .map_err(ExactError::Unsolved)?;
        let layout = Layout::new(self);
        let totals = Totals::new(self, &layout, &solution.ends).map_err(ExactError::Unsolved)?;
        let Totals {
            ends,
            outcomes: shares,
            metrics,
        } = totals;
        let metrics = metrics.iter().map(|(index, recorded)| {
            metric_report(self, &layout, *index, recorded, |cell| {
                (Some(cell.moments.weight), cell.spread(1e-12, 0.0))
            })
        });
        let policy = ExactPolicy {
            policy: policy.map(|id| self.policy_name(id).to_string()),
            states: solution.states,
            unfinished: solution.unfinished,
            outcomes: layout
                .outcomes
                .iter()
                .zip(shares)
                .map(|(outcome, share)| ExactOutcome {
                    outcome: outcome.clone(),
                    share,
                })
                .collect(),
            ends: layout
                .ends
                .iter()
                .zip(ends)
                .enumerate()
                .map(|(at, (&node, share))| ExactEnd {
                    node: self.name(node).1.to_string(),
                    outcome: layout.outcomes[layout.outcome_of[at]].clone(),
                    share,
                })
                .collect(),
            metrics: metrics
                .collect::<Result<_, _>>()
                .map_err(ExactError::Groups)?,
        };
        Ok(ExactReport {
            project: self.name.clone(),
            policies: vec![policy],
        })
    }
}
