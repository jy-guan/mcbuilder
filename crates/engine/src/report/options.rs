//! What each option of the choices is worth: every one is tried at moments of
//! many runs. See `docs/RESULTS.md`.

use std::fmt;

use serde::Serialize;

use super::choices::Counts;
use super::signals::{Difference, interval, newcombe};
use super::stats::{Clusters, normal};
use super::{Lent, PolicyError, ReportError};
use crate::error::Error;
use crate::runtime::{Failure, Halt, Model, Moments, NodeId, Observer, Plan, PolicyId, Run, Tried};

/// What every option of the choices is worth.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct OptionsReport {
    /// The project's name, if it has one.
    pub project: Option<String>,
    pub seed: u64,
    /// Runs of each policy.
    pub runs: u64,
    pub campaign: u64,
    /// The `progress` of the signals, if given. It is one of the measures.
    pub progress: Option<String>,
    /// The order of every `results` and `own`.
    pub measures: Vec<Measure>,
    pub policies: Vec<OptionsPolicy>,
}

/// Something that is measured of how a run ends.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct Measure {
    /// `win`, or the name of a metric.
    pub measure: String,
    /// `outcome` for `win`, and `metric` for a metric.
    #[cfg_attr(feature = "ts", ts(type = "\"outcome\" | \"metric\""))]
    pub of: &'static str,
    /// `number` or `boolean`. `win` is boolean.
    #[serde(rename = "type")]
    #[cfg_attr(feature = "ts", ts(type = "\"number\" | \"boolean\""))]
    pub kind: &'static str,
}

/// The choices of one policy.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct OptionsPolicy {
    pub policy: Option<String>,
    pub choices: Vec<TestedChoice>,
}

/// A `choice` node, as in a [`ChoiceReport`](super::ChoiceReport), with its
/// tests.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct TestedChoice {
    pub node: String,
    pub runs: u64,
    pub visits: u64,
    pub open: u64,
    /// Runs with an open visit, each of which was tested once.
    pub tests: u64,
    /// What the own choice of the policy gives, over all tests, for each measure. It is empty
    /// without tests.
    pub own: Vec<Mean>,
    pub options: Vec<TestedOption>,
}

/// A mean, or for `win` a share, with its 95% interval.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct Mean {
    pub mean: f64,
    /// `None`, as is `high`, for a metric if only one player had a test.
    pub low: Option<f64>,
    pub high: Option<f64>,
}

/// One option of a `choice` node, and what it gave.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct TestedOption {
    /// `None` for a pass.
    pub option: Option<String>,
    pub available: u64,
    pub taken: u64,
    /// The tests in which it was available.
    pub tests: u64,
    /// The share of these in which it was the policy's own choice.
    pub own: Option<f64>,
    /// For each measure. It is empty if no test had it.
    pub results: Vec<OptionResult>,
}

/// What an option gave of one measure.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct OptionResult {
    pub mean: f64,
    pub low: Option<f64>,
    pub high: Option<f64>,
    /// From the policy's own choice at the same moments.
    pub difference: Difference,
    /// The share of the tests in which this option alone gave the highest.
    pub highest: f64,
}

/// A run that failed after an option was tried at one of its moments.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrialError {
    pub policy: Option<PolicyId>,
    /// The policy's name.
    pub name: Option<String>,
    pub run: u64,
    /// The graph and name of the node.
    pub node: String,
    /// Which visit of the node in the run, from 1.
    pub visit: u32,
    /// The tried option. `None` for a pass.
    pub option: Option<String>,
    pub error: Error,
}

impl fmt::Display for TrialError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "run {}", self.run)?;
        if let Some(name) = &self.name {
            write!(f, " under policy '{name}'")?;
        }
        let option = match &self.option {
            Some(option) => format!("'{option}'"),
            None => "passing".to_string(),
        };
        let (node, visit) = (&self.node, self.visit);
        write!(
            f,
            " failed after trying {option} at visit {visit} of {node}: {}",
            self.error
        )
    }
}

impl std::error::Error for TrialError {}

/// Why there is no report of options.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OptionsError {
    /// As for a report of the same runs.
    Run(Box<PolicyError>),
    Trial(Box<TrialError>),
    /// The project has neither `win` among its signals nor a metric recorded at
    /// `run_end`.
    NothingToMeasure,
}

impl fmt::Display for OptionsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Run(error) => error.fmt(f),
            Self::Trial(error) => error.fmt(f),
            Self::NothingToMeasure => f.write_str(
                "there is nothing to measure: add a metric recorded at run_end to the metrics, \
                 or `signals` with `win` to project.yaml",
            ),
        }
    }
}

impl std::error::Error for OptionsError {}

/// What went wrong in one run.
enum Broke {
    /// In the run itself.
    Run(Error),
    Trial {
        node: NodeId,
        visit: u32,
        option: usize,
        error: Error,
    },
}

/// Sums over tests, and how they are spread over players.
#[derive(Debug, Clone, Copy, Default)]
struct Sum {
    total: f64,
    players: Clusters,
    /// That of the current player.
    current: f64,
}

impl Sum {
    fn add(&mut self, value: f64) {
        self.total += value;
        self.current += value;
    }

    fn next_player(&mut self, tests: u64) {
        self.players.push(self.current, tests as f64);
        self.current = 0.0;
    }

    fn merge(&mut self, other: &Sum) {
        self.total += other.total;
        self.players.merge(&other.players);
    }
}

/// One option against the policy's own choice, in one measure.
#[derive(Debug, Clone, Default)]
struct Compared {
    value: Sum,
    own: Sum,
    difference: Sum,
    highest: u64,
}

#[derive(Debug, Clone)]
struct OptionTally {
    tests: u64,
    /// Those of the current player.
    current: u64,
    /// Tests in which it was the policy's own choice.
    own: u64,
    measures: Vec<Compared>,
}

#[derive(Debug, Clone)]
struct NodeTally {
    tests: u64,
    current: u64,
    own: Vec<Sum>,
    options: Vec<OptionTally>,
}

/// What a chunk of a simulation has seen.
struct Tally {
    counts: Counts,
    nodes: Vec<NodeTally>,
}

impl Tally {
    fn new(model: &Model, measures: usize) -> Self {
        let nodes = model.choice_nodes().map(|node| NodeTally {
            tests: 0,
            current: 0,
            own: vec![Sum::default(); measures],
            options: vec![
                OptionTally {
                    tests: 0,
                    current: 0,
                    own: 0,
                    measures: vec![Compared::default(); measures],
                };
                node.width
            ],
        });
        Self {
            counts: Counts::new(model),
            nodes: nodes.collect(),
        }
    }

    /// Adds a test of node `index`: `values` holds the measures of each option
    /// in turn.
    fn test(&mut self, index: usize, tried: &Tried, values: &[f64]) {
        let node = &mut self.nodes[index];
        let measures = node.own.len();
        let of = |option: usize| &values[option * measures..(option + 1) * measures];
        let own = of(tried.own);
        node.tests += 1;
        node.current += 1;
        for (sum, &value) in node.own.iter_mut().zip(own) {
            sum.add(value);
        }
        for (position, &(option, _)) in tried.options.iter().enumerate() {
            let tally = &mut node.options[option];
            tally.tests += 1;
            tally.current += 1;
            tally.own += u64::from(position == tried.own);
            for (measure, compared) in tally.measures.iter_mut().enumerate() {
                let value = of(position)[measure];
                compared.value.add(value);
                compared.own.add(own[measure]);
                compared.difference.add(value - own[measure]);
                let mut others = (0..tried.options.len()).filter(|&other| other != position);
                compared.highest += u64::from(others.all(|other| of(other)[measure] < value));
            }
        }
    }

    fn next_player(&mut self) {
        for node in &mut self.nodes {
            if node.current == 0 {
                continue;
            }
            for sum in &mut node.own {
                sum.next_player(node.current);
            }
            node.current = 0;
            for option in node.options.iter_mut().filter(|o| o.current > 0) {
                for compared in &mut option.measures {
                    compared.value.next_player(option.current);
                    compared.own.next_player(option.current);
                    compared.difference.next_player(option.current);
                }
                option.current = 0;
            }
        }
    }

    fn merge(&mut self, other: Tally) {
        self.counts.merge(&other.counts);
        for (mine, theirs) in self.nodes.iter_mut().zip(other.nodes) {
            mine.tests += theirs.tests;
            for (sum, other) in mine.own.iter_mut().zip(&theirs.own) {
                sum.merge(other);
            }
            for (option, other) in mine.options.iter_mut().zip(theirs.options) {
                option.tests += other.tests;
                option.own += other.own;
                for (compared, other) in option.measures.iter_mut().zip(other.measures) {
                    compared.value.merge(&other.value);
                    compared.own.merge(&other.own);
                    compared.difference.merge(&other.difference);
                    compared.highest += other.highest;
                }
            }
        }
    }
}

/// What is measured of a finished run.
#[derive(Debug, Clone, Copy)]
pub(super) enum Source<'g> {
    /// 1 if the run ended with this outcome, and 0 if not.
    Win(&'g str),
    /// A metric recorded at `run_end`.
    Metric(usize),
}

impl Source<'_> {
    pub fn value(self, model: &Model, run: &Run) -> f64 {
        match self {
            Self::Win(outcome) => {
                let end = run.snapshot().end().expect("a finished run");
                f64::from(u8::from(model.outcome(end) == Some(outcome)))
            }
            Self::Metric(metric) => {
                // Those recorded at `run_end` come last.
                let record = run.records().iter().rev().find(|r| r.metric == metric);
                record.expect("recorded in every finished run").value
            }
        }
    }
}

/// What is needed to summarize the tests of one measure.
#[derive(Debug, Clone, Copy)]
struct Sample {
    /// Whether it is a share of runs won.
    win: bool,
    players: u64,
    campaign: u64,
}

impl Sample {
    /// The mean, or share, of a sum over `tests` tests.
    fn mean(self, sum: &Sum, tests: u64) -> Mean {
        let mean = sum.total / tests as f64;
        let variance = sum.players.variance(self.players as f64);
        let bounds = if self.win {
            let seen = (sum.total as u64, tests);
            let with = sum.players.count();
            Some(interval(seen, with, self.players, self.campaign, variance))
        } else {
            variance.map(|variance| normal(mean, variance))
        };
        Mean {
            mean,
            low: bounds.map(|b| b.0),
            high: bounds.map(|b| b.1),
        }
    }

    fn result(self, option: &OptionTally, compared: &Compared) -> OptionResult {
        let tests = option.tests;
        let value = self.mean(&compared.value, tests);
        let difference = if option.own == tests {
            // It is what the policy does, so there is nothing to estimate.
            Difference {
                difference: 0.0,
                low: Some(0.0),
                high: Some(0.0),
            }
        } else if self.win {
            let own = self.mean(&compared.own, tests);
            let share = |m: &Mean| {
                let bound = |b: Option<f64>| b.expect("a share has bounds");
                (m.mean, bound(m.low), bound(m.high))
            };
            newcombe(phi(compared), share(&value), share(&own))
        } else {
            let mean = self.mean(&compared.difference, tests);
            Difference {
                difference: mean.mean,
                low: mean.low,
                high: mean.high,
            }
        };
        OptionResult {
            mean: value.mean,
            low: value.low,
            high: value.high,
            difference,
            highest: compared.highest as f64 / tests as f64,
        }
    }
}

/// How alike an option and the policy's own choice are, player by player. The
/// residuals of their difference are the differences of theirs, which gives the
/// sum of their products.
fn phi(compared: &Compared) -> f64 {
    let residual = |sum: &Sum| {
        let found = sum.players.residual();
        // What rounding leaves of nothing would look like anything.
        if found <= 1e-12 * sum.players.squares() {
            0.0
        } else {
            found
        }
    };
    let (a, b) = (residual(&compared.value), residual(&compared.own));
    let apart = compared.difference.players.residual();
    let scale = (a * b).sqrt();
    if scale > 0.0 {
        ((a + b - apart) / 2.0 / scale).clamp(-1.0, 1.0)
    } else {
        0.0
    }
}

impl Model {
    /// Whether a run ends in anything that the options can be compared by.
    pub fn measures_options(&self) -> bool {
        !self.sources().is_empty()
    }

    /// What is measured: `win`, then every metric recorded at `run_end`.
    pub(super) fn sources(&self) -> Vec<(Measure, Source<'_>)> {
        let win = self.signals.as_ref().and_then(|s| s.win.as_ref());
        let win = win.map(|(_, outcome)| {
            let measure = Measure {
                measure: "win".to_string(),
                of: "outcome",
                kind: "boolean",
            };
            (measure, Source::Win(outcome))
        });
        let metrics = self.end_metrics.iter().map(|&index| {
            let measure = Measure {
                measure: self.metrics[index].name.clone(),
                of: "metric",
                kind: self.metrics[index].kind(),
            };
            (measure, Source::Metric(index))
        });
        win.into_iter().chain(metrics).collect()
    }

    /// Plays the runs of `plan` under each of `policies`, as [`Model::report_policies`] does. From
    /// each run it tries every option at one open visit to each choice node, if there was one.
    ///
    /// The observer is told of the runs played, not of those that try options,
    /// but can stop between any of them.
    pub fn options_report(
        &self,
        plan: &Plan,
        policies: &[Option<PolicyId>],
        observer: impl Observer,
    ) -> Result<OptionsReport, OptionsError> {
        let sources = self.sources();
        if sources.is_empty() {
            return Err(OptionsError::NothingToMeasure);
        }
        let name = |policy: Option<PolicyId>| policy.map(|id| self.policy_name(id).to_string());
        let failed = |policy: Option<PolicyId>, error| {
            OptionsError::Run(Box::new(PolicyError {
                policy,
                name: name(policy),
                error,
            }))
        };
        let runs = plan.runs();
        let runs = runs.ok_or_else(|| failed(None, ReportError::TooManyRuns))?;
        let mut reports = Vec::with_capacity(policies.len());
        for &policy in policies {
            let plan = Plan { policy, ..*plan };
            let tally = self.test(&plan, &sources, Lent(&observer));
            let tally = tally.map_err(|broke| match broke {
                None => failed(policy, ReportError::Stopped),
                Some((run, Broke::Run(error))) => {
                    failed(policy, ReportError::Failed(Failure { run, error }))
                }
                Some((
                    run,
                    Broke::Trial {
                        node,
                        visit,
                        option,
                        error,
                    },
                )) => {
                    let choice = self.choice_nodes().find(|c| c.id == node);
                    let choice = choice.expect("a choice node");
                    let (graph, node) = self.name(node);
                    OptionsError::Trial(Box::new(TrialError {
                        policy,
                        name: name(policy),
                        run,
                        node: format!("{graph}.{node}"),
                        visit,
                        option: self.option_name(&choice, option).map(str::to_string),
                        error,
                    }))
                }
            })?;
            reports.push(OptionsPolicy {
                policy: name(policy),
                choices: self.tested(&tally, &sources, &plan),
            });
        }
        let progress = self.signals.as_ref().and_then(|s| s.progress);
        Ok(OptionsReport {
            project: self.name.clone(),
            seed: plan.seed,
            runs,
            campaign: plan.campaign.get(),
            progress: progress.map(|index| self.metrics[index].name.clone()),
            measures: sources.into_iter().map(|(measure, _)| measure).collect(),
            policies: reports,
        })
    }

    /// Plays the runs of a plan, and tests their moments.
    fn test<'g>(
        &'g self,
        plan: &Plan,
        sources: &[(Measure, Source<'g>)],
        observer: impl Observer,
    ) -> Result<Tally, Option<(u64, Broke)>> {
        let campaign = plan.campaign.get();
        let nodes: Vec<NodeId> = self.choice_nodes().map(|node| node.id).collect();
        let worker = || {
            let moments = Moments::new(self, plan.policy, plan.seed);
            (moments, Vec::new())
        };
        let play = |(moments, values): &mut (Moments<'g>, Vec<f64>),
                    run: &mut Run<'g>,
                    tally: &mut Tally| {
            let broke = |error| Halt::Failed(Broke::Run(error));
            moments.play(run).map_err(broke)?;
            for (index, &node) in nodes.iter().enumerate() {
                let Some(tried) = moments.tried(index).map_err(broke)? else {
                    continue;
                };
                values.clear();
                for &(option, place) in &tried.options {
                    if observer.stopped() {
                        return Err(Halt::Stopped);
                    }
                    let end = moments.take(index, place).map_err(|error| {
                        Halt::Failed(Broke::Trial {
                            node,
                            visit: tried.visit,
                            option,
                            error,
                        })
                    })?;
                    values.extend(sources.iter().map(|(_, source)| source.value(self, end)));
                }
                tally.test(index, &tried, values);
            }
            tally.counts.add(self, run);
            if run.snapshot().run() % campaign == campaign - 1 {
                tally.next_player();
            }
            Ok(())
        };
        self.simulate_with(
            plan,
            || Tally::new(self, sources.len()),
            worker,
            play,
            Tally::merge,
            Lent(&observer),
        )
    }

    fn tested(
        &self,
        tally: &Tally,
        sources: &[(Measure, Source)],
        plan: &Plan,
    ) -> Vec<TestedChoice> {
        let samples: Vec<Sample> = sources
            .iter()
            .map(|(_, source)| Sample {
                win: matches!(source, Source::Win(_)),
                players: plan.players,
                campaign: plan.campaign.get(),
            })
            .collect();
        let counts = tally.counts.report(self);
        counts
            .into_iter()
            .zip(&tally.nodes)
            .map(|((counted, listed), node)| {
                let own = samples.iter().zip(&node.own);
                let options = counted.options.into_iter().zip(listed);
                let options = options.map(|(count, index)| {
                    let option = &node.options[index];
                    let tests = option.tests;
                    let results = samples.iter().zip(&option.measures);
                    TestedOption {
                        option: count.option,
                        available: count.available,
                        taken: count.taken,
                        tests,
                        own: (tests > 0).then_some(option.own as f64 / tests as f64),
                        results: results
                            .filter(|_| tests > 0)
                            .map(|(sample, compared)| sample.result(option, compared))
                            .collect(),
                    }
                });
                TestedChoice {
                    node: counted.node,
                    runs: counted.runs,
                    visits: counted.visits,
                    open: counted.open,
                    tests: node.tests,
                    own: own
                        .filter(|_| node.tests > 0)
                        .map(|(sample, sum)| sample.mean(sum, node.tests))
                        .collect(),
                    options: options.collect(),
                }
            })
            .collect()
    }
}

#[cfg(test)]
mod tests;
