//! The exact numbers of the tree: for each policy at a node, a spread of the states that its runs
//! stand in there, and what follows from it. See `docs/RESULTS.md`.

use std::sync::{Arc, OnceLock};

use serde::Serialize;

use super::{ExactEnd, ExactOutcome, Layout, Totals, TreeStep};
use crate::runtime::{Expansion, Model, PolicyId, Rules, Snapshot, Spread, StepKey, Unsolved};

/// The end of the reason given when there are too many states. The command adds to it.
pub const HIGHER_LIMIT: &str = "or needs a higher limit";

/// The exact numbers of one policy at a node.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct ExactNode {
    pub basis: ExactBasis,
    /// The chance of arrival here, of all runs. Only with a basis from the start.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub here: Option<f64>,
    /// The chance, from here, of reaching the step limit before the next step. 0 without a spread.
    pub unfinished: f64,
    /// How the runs here end. `None` without a spread, or if it cannot be worked out.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub follows: Option<ExactFollows>,
    /// Why `follows` is missing, when there is a spread.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub unsolved: Option<String>,
}

/// What the exact numbers of a node follow from.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub enum ExactBasis {
    /// The start of a run, through every step of the path.
    Start {
        /// How many states the spread here has.
        states: usize,
    },
    /// A node of the path where all the runs were in one state.
    Shared {
        /// The path of that node.
        at: Vec<TreeStep>,
        /// Why the start does not work.
        why: String,
        /// The runs of that node.
        runs: u64,
        /// How many states the spread here has.
        states: usize,
    },
    /// There are no exact numbers.
    None { why: String },
}

/// How the runs of a node end, worked out exactly from its spread. The chances are of the runs
/// there.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct ExactFollows {
    /// Every `end` node of the start graph, in file order.
    pub ends: Vec<ExactEnd>,
    pub outcomes: Vec<ExactOutcome>,
    /// Each metric recorded at `run_end`.
    pub metrics: Vec<ExactMetric>,
    /// The chance of no finish within the step limit.
    pub unfinished: f64,
    /// How many states were followed.
    pub states: usize,
}

/// The exact mean of a metric over the runs of a node.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct ExactMetric {
    pub metric: String,
    /// `number` or `boolean`.
    #[serde(rename = "type")]
    #[cfg_attr(feature = "ts", ts(type = "\"number\" | \"boolean\""))]
    pub kind: &'static str,
    /// `None` if no run finishes.
    pub mean: Option<f64>,
}

/// The exact chance of a child, for one policy.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct ExactStep {
    /// The chance of the whole chain, of the parent's runs.
    pub step: f64,
    /// The chance of arrival there, of all runs. Only with a basis from the start.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub here: Option<f64>,
}

/// How a spread came to be, so that it can be worked out again with the numbers of steps apart.
#[derive(Clone, Default)]
struct Origin {
    policy: Option<PolicyId>,
    /// The shared state that it starts from, rather than the start of a run.
    shared: Option<Arc<Snapshot>>,
    /// Whether the runs in that state took different numbers of steps, of which it has the
    /// largest. The chance of each number is not known, so the steps cannot be kept apart.
    uneven: bool,
    /// The steps from there, and whether each is forced.
    path: Vec<(StepKey, bool)>,
}

impl Origin {
    /// The spread, with the numbers of steps apart.
    fn apart(&self, model: &Model, rules: &Arc<Rules>, most: usize) -> Result<Arc<Spread>, String> {
        if self.uneven {
            return Err(UNEVEN.to_string());
        }
        let told = |unsolved| told(&unsolved);
        let spread = match &self.shared {
            Some(state) => Spread {
                states: vec![(Snapshot::clone(state), 1.0)],
                apart: true,
                raised: false,
            },
            None => model
                .start_spread(rules, self.policy, most, true)
                .map_err(told)?,
        };
        let mut spread = Arc::new(spread);
        for (step, forced) in &self.path {
            if *forced {
                let found = model.force_spread(rules, &spread, step, most);
                spread = Arc::new(found.map_err(told)?.0);
                continue;
            }
            let found = model.advance(rules, &spread, most).map_err(told)?;
            let mut found = found.steps.into_iter();
            let next = found.find(|(key, _)| key == step);
            spread = next.map(|(_, next)| next).unwrap_or_else(|| {
                Arc::new(Spread {
                    apart: true,
                    ..Spread::default()
                })
            });
        }
        Ok(spread)
    }
}

/// The one state that all the runs of a node are in.
pub(super) struct Shared {
    /// With the largest number of steps that any of them took.
    pub state: Snapshot,
    pub runs: u64,
    /// Whether they took different numbers of steps.
    pub uneven: bool,
}

/// Why a shared state whose runs differ in their steps gives no numbers near the step limit.
const UNEVEN: &str =
    "its runs here took different numbers of steps, and some can reach the step limit";

/// A spread, and where it goes.
pub(super) struct Reached {
    pub spread: Arc<Spread>,
    pub next: Expansion,
    origin: Origin,
    /// What follows, or why it cannot be worked out, once asked for.
    follows: OnceLock<Result<ExactFollows, String>>,
}

/// The exact numbers of one policy at a node, as they are worked out.
#[derive(Clone, Default)]
pub(super) struct Exact {
    /// `None` without a spread.
    pub at: Option<Arc<Reached>>,
    /// Why the spread from the start does not work, once it does not.
    why: Option<Arc<str>>,
    /// Why this node has no spread, if it is its own that failed.
    failed: Option<Arc<str>>,
    /// Where a shared spread began: the length of the path there, and the runs there.
    shared: Option<(usize, u64)>,
}

/// A spread for a node that is not yet followed to its next steps.
#[derive(Default)]
pub(super) struct Candidate {
    pub spread: Option<Arc<Spread>>,
    why: Option<Arc<str>>,
    shared: Option<(usize, u64)>,
    origin: Origin,
}

impl Candidate {
    /// The candidate of the start of a run.
    pub fn start(model: &Model, rules: &Arc<Rules>, policy: Option<PolicyId>, most: usize) -> Self {
        let origin = Origin {
            policy,
            ..Origin::default()
        };
        match model.start_spread(rules, policy, most, false) {
            Ok(spread) => Self {
                spread: Some(Arc::new(spread)),
                origin,
                ..Self::default()
            },
            Err(unsolved) => Self {
                why: Some(told(&unsolved).into()),
                origin,
                ..Self::default()
            },
        }
    }
}

impl Exact {
    /// The candidate of the child that takes `step`.
    pub fn step(&self, step: &StepKey) -> Candidate {
        let spread = self.at.as_ref().map(|at| {
            let found = at.next.steps.iter().find(|(key, _)| key == step);
            found.map_or_else(Arc::default, |(_, spread)| Arc::clone(spread))
        });
        let origin = self.at.as_ref().map(|at| {
            let mut origin = at.origin.clone();
            origin.path.push((step.clone(), false));
            origin
        });
        Candidate {
            spread,
            why: self.why.clone(),
            shared: self.shared,
            origin: origin.unwrap_or_default(),
        }
    }

    /// The candidate of the node after `step` is forced: the states here that can take it, each
    /// taken on to the next stop.
    pub fn force(
        &self,
        model: &Model,
        rules: &Arc<Rules>,
        most: usize,
        step: &StepKey,
    ) -> Candidate {
        let mut candidate = Candidate {
            spread: None,
            why: self.why.clone(),
            shared: self.shared,
            origin: Origin::default(),
        };
        let Some(at) = &self.at else {
            return candidate;
        };
        candidate.origin = at.origin.clone();
        candidate.origin.path.push((step.clone(), true));
        let found = model.force_spread(rules, &at.spread, step, most);
        let spread = found
            .map_err(|unsolved| told(&unsolved))
            .and_then(|(spread, unfinished)| {
                // The step limit is in reach, and merged states do not say how near.
                if unfinished > 0.0 && spread.raised {
                    candidate.origin.apart(model, rules, most)
                } else {
                    Ok(Arc::new(spread))
                }
            });
        match spread {
            Ok(spread) => candidate.spread = Some(spread),
            Err(why) => {
                candidate.why.get_or_insert_with(|| why.into());
            }
        }
        candidate
    }

    /// Follows a candidate to its next steps. If that fails, or there is none, a new spread starts
    /// from the state that all the runs of the node share, if `shared` gives one with their number.
    /// `depth` is the length of the path to the node.
    pub fn settle(
        model: &Model,
        rules: &Arc<Rules>,
        most: usize,
        candidate: &Candidate,
        depth: usize,
        shared: impl FnOnce() -> Option<Shared>,
    ) -> Self {
        let mut why = candidate.why.clone();
        let mut failed = None;
        let advance = |spread: &Arc<Spread>, origin: &Origin| {
            let mut spread = Arc::clone(spread);
            let failed = |unsolved| told(&unsolved);
            let mut next = model.advance(rules, &spread, most).map_err(failed)?;
            // The step limit is in reach, and merged states do not say how near.
            if next.unfinished > 0.0 && next.raised {
                spread = origin.apart(model, rules, most)?;
                next = model.advance(rules, &spread, most).map_err(failed)?;
            }
            // With uneven steps, no way to any end may reach the limit either.
            let near = origin.uneven
                && model
                    .solve_spread(&spread.states, most)
                    .is_ok_and(|found| found.unfinished > 0.0);
            if near {
                return Err(UNEVEN.to_string());
            }
            Ok::<_, String>(Arc::new(Reached {
                spread,
                next,
                origin: origin.clone(),
                follows: OnceLock::new(),
            }))
        };
        if let Some(spread) = &candidate.spread {
            match advance(spread, &candidate.origin) {
                Ok(at) => {
                    return Self {
                        at: Some(at),
                        why,
                        failed: None,
                        shared: candidate.shared,
                    };
                }
                Err(reason) => {
                    let text: Arc<str> = reason.into();
                    why.get_or_insert_with(|| Arc::clone(&text));
                    failed = Some(text);
                }
            }
        }
        if let Some(Shared {
            state,
            runs,
            uneven,
        }) = shared()
        {
            // The same state on its own would only fail again.
            let tried = candidate.spread.as_ref().is_some_and(
                |spread| matches!(&spread.states[..], [(one, _)] if one.alike(&state)),
            );
            if !tried {
                let origin = Origin {
                    shared: Some(Arc::new(state.clone())),
                    uneven,
                    ..Origin::default()
                };
                let spread = Arc::new(Spread {
                    states: vec![(state, 1.0)],
                    raised: uneven,
                    ..Spread::default()
                });
                match advance(&spread, &origin) {
                    Ok(at) => {
                        return Self {
                            at: Some(at),
                            why,
                            failed: None,
                            shared: Some((depth, runs)),
                        };
                    }
                    Err(reason) => failed = Some(reason.into()),
                }
            }
        }
        Self {
            at: None,
            why,
            failed,
            shared: None,
        }
    }

    /// The exact chance of a child that takes `step`, with what it has of the parent's runs.
    pub fn child(&self, step: &StepKey) -> Option<ExactStep> {
        let at = self.at.as_ref()?;
        let total = at.spread.total();
        if total == 0.0 {
            return None;
        }
        let found = at.next.steps.iter().find(|(key, _)| key == step);
        let chance = found.map_or(0.0, |(_, spread)| spread.total());
        Some(ExactStep {
            step: chance / total,
            here: self.shared.is_none().then_some(chance),
        })
    }

    /// The only next step of the whole spread, if it has one. `Err` if there is no spread, or it
    /// is empty, and so it says nothing.
    pub fn only_step(&self) -> Result<Option<&StepKey>, ()> {
        let at = self.at.as_ref().filter(|at| !at.spread.states.is_empty());
        let at = at.ok_or(())?;
        let done = at.spread.states.iter().any(|(s, _)| s.end().is_some());
        Ok(match &at.next.steps[..] {
            [(step, _)] if at.next.unfinished == 0.0 && !done => Some(step),
            _ => None,
        })
    }

    /// About the memory that it takes.
    pub fn size(&self) -> usize {
        let at = self.at.as_ref();
        at.map_or(0, |at| at.spread.size() + at.next.size())
    }

    /// The numbers to show. `path` is that of the node, and `distinct` counts the states that its
    /// runs are in, if it is asked for.
    pub fn numbers(
        &self,
        model: &Model,
        rules: &Arc<Rules>,
        layout: &Layout,
        most: usize,
        path: &[TreeStep],
        distinct: impl FnOnce() -> usize,
    ) -> ExactNode {
        let Some(at) = &self.at else {
            let why = match (&self.failed, &self.why) {
                (Some(failed), _) => failed.to_string(),
                (None, why) => {
                    let why = why.as_deref().unwrap_or("there is no spread");
                    match distinct() {
                        states @ 2.. => format!("{why}; its runs here are in {states} states"),
                        _ => why.to_string(),
                    }
                }
            };
            return ExactNode {
                basis: ExactBasis::None { why },
                here: None,
                unfinished: 0.0,
                follows: None,
                unsolved: None,
            };
        };
        let states = at.spread.states.len();
        let total = at.spread.total();
        let (basis, here) = match self.shared {
            None => (ExactBasis::Start { states }, Some(total)),
            Some((depth, runs)) => {
                let why = self.why.as_deref().unwrap_or("there is no spread");
                let basis = ExactBasis::Shared {
                    at: path[..depth].to_vec(),
                    why: why.to_string(),
                    runs,
                    states,
                };
                (basis, None)
            }
        };
        let (follows, unsolved) = if total == 0.0 {
            (None, Some("no run can get here".to_string()))
        } else {
            let found = at
                .follows
                .get_or_init(|| follows(model, rules, layout, at, most));
            match found {
                Ok(follows) => (Some(follows.clone()), None),
                Err(why) => (None, Some(why.clone())),
            }
        };
        let unfinished = if total > 0.0 {
            at.next.unfinished / total
        } else {
            0.0
        };
        ExactNode {
            basis,
            here,
            unfinished,
            follows,
            unsolved,
        }
    }
}

/// Why there is no solution, as the tree says it. The limit of states has digit groups here, and
/// the message of the solver stays as it is.
fn told(unsolved: &Unsolved) -> String {
    let Unsolved::TooLarge { most } = unsolved else {
        return unsolved.to_string();
    };
    let digits = most.to_string();
    let mut grouped = String::new();
    for (place, digit) in digits.chars().enumerate() {
        if place > 0 && (digits.len() - place) % 3 == 0 {
            grouped.push(',');
        }
        grouped.push(digit);
    }
    format!(
        "there are more than {grouped} states to follow, \
         so the project can only be simulated, {HIGHER_LIMIT}"
    )
}

/// Solves the spread of a node to the end.
fn follows(
    model: &Model,
    rules: &Arc<Rules>,
    layout: &Layout,
    at: &Reached,
    most: usize,
) -> Result<ExactFollows, String> {
    let spread = &at.spread;
    let solve = |spread: &Spread| {
        let solution = model.solve_spread(&spread.states, most);
        solution.map_err(|unsolved| told(&unsolved))
    };
    let mut solution = solve(spread)?;
    // As for a step: merged states do not say how near the step limit is.
    if spread.raised && solution.unfinished > 0.0 {
        solution = solve(&*at.origin.apart(model, rules, most)?)?;
    }
    let totals = Totals::new(model, layout, &solution.ends);
    let totals = totals.map_err(|unsolved| told(&unsolved))?;
    let total = spread.total();
    Ok(ExactFollows {
        ends: layout
            .ends
            .iter()
            .zip(totals.ends)
            .enumerate()
            .map(|(at, (&node, chance))| ExactEnd {
                node: model.name(node).1.to_string(),
                outcome: layout.outcomes[layout.outcome_of[at]].clone(),
                share: chance / total,
            })
            .collect(),
        outcomes: layout
            .outcomes
            .iter()
            .zip(totals.outcomes)
            .map(|(outcome, chance)| ExactOutcome {
                outcome: outcome.clone(),
                share: chance / total,
            })
            .collect(),
        metrics: totals
            .metrics
            .iter()
            .map(|(index, recorded)| {
                let metric = &model.metrics[*index];
                let moments = &recorded.cells[0].moments;
                ExactMetric {
                    metric: metric.name.clone(),
                    kind: metric.kind(),
                    mean: (moments.weight > 0.0).then_some(moments.mean),
                }
            })
            .collect(),
        unfinished: solution.unfinished / total,
        states: solution.states,
    })
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::num::NonZeroU64;

    use super::*;
    use crate::module::{EffectCall, Input, Module, Use};
    use crate::report::TreeSettings;
    use crate::runtime::Walker;
    use crate::{Registry, load};

    /// A call that takes a step more on one way than on the other, then a step, then an end.
    const MAIN: &str = "  c: { type: call, graph: sub, next: { hi: g } }
  g: { type: chance, outcomes: { u: { weight: 1, next: k }, v: { weight: 1, next: k } } }
  k: { type: effect, do: [], next: z }
  z: { type: end, outcome: win }
";

    const SUB: &str = "  s:
    type: chance
    outcomes:
      direct: { weight: 1, next: h }
      detour: { weight: 3, next: p }
  p: { type: effect, do: [], next: h }
  h: { type: end, outcome: hi }
";

    fn built(limit: u32) -> Model {
        project(&Registry::default(), MAIN, SUB, limit)
    }

    /// A project whose start graph enters `c`, with the graphs `sub` and `rare`.
    fn project(registry: &Registry, nodes: &str, sub: &str, limit: u32) -> Model {
        let main = format!(
            "version: 1\nstart: main\nevents: [tick]\nlimits: {{ steps: {limit} }}\n\
             include: {{ state: state.yaml, graphs: [main.yaml, sub.yaml, rare.yaml], \
             policies: policies.yaml }}\n"
        );
        let graph = |id: &str, entry: &str, nodes: &str| {
            format!("id: {id}\nentry: {entry}\nnodes:\n{nodes}")
        };
        let loaded = load(registry, |file| {
            Ok(match file {
                "project.yaml" => main.clone(),
                "state.yaml" => "variables:\n  x: { type: number, start: 0 }\n  \
                                 n: { type: number, start: 0 }\n"
                    .to_string(),
                "policies.yaml" => "random: { type: random }\n".to_string(),
                "sub.yaml" => graph("sub", "s", sub),
                "rare.yaml" => graph("rare", "s", RARE),
                _ => graph("main", "c", nodes),
            })
        });
        let project = loaded.into_project().unwrap();
        Model::new(&project, registry).unwrap()
    }

    /// The chance of each next step, and that of no next step.
    fn chances(model: &Model, rules: &Rules, next: &Expansion) -> (BTreeMap<String, f64>, f64) {
        let steps = next.steps.iter().map(|(step, spread)| {
            let (node, way) = model.step_names(rules, step);
            (format!("{node}: {way}"), spread.total())
        });
        (steps.collect(), next.unfinished)
    }

    fn close(one: f64, other: f64) {
        assert!((one - other).abs() < 1e-12, "{one} against {other}");
    }

    fn same(one: &(BTreeMap<String, f64>, f64), other: &(BTreeMap<String, f64>, f64)) {
        assert!(one.0.keys().eq(other.0.keys()), "{one:?} against {other:?}");
        for (one, other) in one.0.values().zip(other.0.values()) {
            close(*one, *other);
        }
        close(one.1, other.1);
    }

    #[test]
    fn merged_states_give_the_same_chances_in_fewer_states() {
        let model = built(1000);
        let rules = Arc::new(Rules::new(&model, &[]).unwrap());
        let policy = model.policy("random");
        let mut merged = model.start_spread(&rules, policy, 100, false).unwrap();
        let mut apart = model.start_spread(&rules, policy, 100, true).unwrap();
        let next = model.advance(&rules, &merged, 100).unwrap();
        let kept = model.advance(&rules, &apart, 100).unwrap();
        same(
            &chances(&model, &rules, &next),
            &chances(&model, &rules, &kept),
        );
        merged = Arc::into_inner(next.steps.into_iter().next().unwrap().1).unwrap();
        apart = Arc::into_inner(kept.steps.into_iter().next().unwrap().1).unwrap();
        assert_eq!((merged.states.len(), apart.states.len()), (1, 2));
        assert!(merged.raised && !apart.raised);
        close(merged.total(), apart.total());
        let next = model.advance(&rules, &merged, 100).unwrap();
        let kept = model.advance(&rules, &apart, 100).unwrap();
        same(
            &chances(&model, &rules, &next),
            &chances(&model, &rules, &kept),
        );
    }

    #[test]
    fn a_spread_is_worked_out_again_where_the_step_limit_is_in_reach() {
        // How often the merged states alone would have been wrong.
        let mut wrong = 0;
        for limit in 1..=12 {
            let model = built(limit);
            let layout = Layout::new(&model);
            let rules = Arc::new(Rules::new(&model, &[]).unwrap());
            let policy = model.policy("random");
            let candidate = Candidate::start(&model, &rules, policy, 100);
            let mut exact = Exact::settle(&model, &rules, 100, &candidate, 0, || None);
            let mut apart = model.start_spread(&rules, policy, 100, true).unwrap();
            let mut merged = model.start_spread(&rules, policy, 100, false).unwrap();
            loop {
                let at = exact.at.as_ref().unwrap();
                let kept = model.advance(&rules, &apart, 100).unwrap();
                let truth = chances(&model, &rules, &kept);
                same(&chances(&model, &rules, &at.next), &truth);

                let naive = model.advance(&rules, &merged, 100).unwrap();
                let found = chances(&model, &rules, &naive);
                wrong += u32::from((found.1 - truth.1).abs() > 1e-12);

                if apart.total() > 0.0 {
                    let follows = follows(&model, &rules, &layout, at, 100).unwrap();
                    let solved = model.solve_spread(&apart.states, 100).unwrap();
                    close(follows.unfinished, solved.unfinished / apart.total());
                }

                let Some((step, _)) = kept.steps.first() else {
                    break;
                };
                let step = step.clone();
                let next = |found: Expansion| {
                    let mut steps = found.steps.into_iter();
                    let spread = steps.find(|(key, _)| *key == step);
                    spread.and_then(|(_, spread)| Arc::into_inner(spread))
                };
                apart = next(kept).unwrap();
                merged = next(naive).unwrap_or_default();
                exact = Exact::settle(&model, &rules, 100, &exact.step(&step), 0, || None);
            }
        }
        assert!(wrong > 0);
    }

    /// A module effect that rolls its own dice, and changes nothing.
    struct Roll;

    impl Module for Roll {
        fn inputs(&self) -> Vec<Input> {
            Vec::new()
        }

        fn uses(&self) -> Vec<Use> {
            vec![Use::Effects]
        }

        fn effects(&self, call: &mut EffectCall) -> Result<(), String> {
            call.random();
            Ok(())
        }
    }

    /// Ends after 1 round almost always, and after 21 at the most.
    const RARE: &str = "  s:
    type: chance
    outcomes:
      out: { weight: 999999, next: d }
      again: { weight: \"if(n < 20, 1, 0)\", next: i }
  i: { type: effect, do: [{ add: n, by: 1 }], next: s }
  d: { type: end, outcome: ok }
";

    /// [`SUB`], with a way that is never taken, so that the call of it is a step.
    const EITHER: &str = "  s:
    type: chance
    outcomes:
      direct: { weight: 1, next: h }
      detour: { weight: 1, next: p }
      never: { weight: 0, next: l }
  p: { type: effect, do: [], next: h }
  h: { type: end, outcome: hi }
  l: { type: end, outcome: lo }
";

    #[test]
    fn a_shared_state_of_uneven_steps_is_exact_only_away_from_the_limit() {
        // The rare loop is on the way to the next step, so the advance gets near the limit.
        let at_once = "  c: { type: call, graph: sub, next: { hi: r, lo: y } }
  r: { type: effect, do: [{ module: roll }], next: g }
  g: { type: chance, outcomes: { u: { weight: 1, next: k }, v: { weight: 1, next: j } } }
  k: { type: call, graph: rare, next: { ok: z } }
  j: { type: call, graph: rare, next: { ok: y } }
  z: { type: end, outcome: win }
  y: { type: end, outcome: loss }
";
        // A step comes before the loop, so only what follows gets near it.
        let later = "  c: { type: call, graph: sub, next: { hi: r, lo: y } }
  r: { type: effect, do: [{ module: roll }], next: g }
  g: { type: chance, outcomes: { u: { weight: 1, next: h }, v: { weight: 1, next: i } } }
  h: { type: chance, outcomes: { only: { weight: 1, next: k } } }
  i: { type: chance, outcomes: { only: { weight: 1, next: j } } }
  k: { type: call, graph: rare, next: { ok: z } }
  j: { type: call, graph: rare, next: { ok: y } }
  z: { type: end, outcome: win }
  y: { type: end, outcome: loss }
";
        let mut registry = Registry::default();
        registry.register_module("roll", Roll);
        for nodes in [at_once, later] {
            for (limit, shared) in [(1000, true), (30, false)] {
                let model = Arc::new(project(&registry, nodes, EITHER, limit));
                let policy = model.policy("random");
                let settings = TreeSettings {
                    runs: NonZeroU64::new(500).unwrap(),
                    ..TreeSettings::new(vec![policy])
                };
                let tree = model.tree(settings, |_| {}).unwrap();
                let node = tree.open(&[], |_| {}).unwrap();
                let exact = &node.policies[0].exact;
                if !shared {
                    let why = UNEVEN.to_string();
                    assert_eq!(exact.basis, ExactBasis::None { why }, "{nodes}");
                    let children = node.children.iter();
                    assert!(children.clone().all(|c| c.policies[0].exact.is_none()));
                    continue;
                }
                assert!(
                    matches!(exact.basis, ExactBasis::Shared { states: 1, .. }),
                    "{:?}",
                    exact.basis
                );
                let rules = Arc::new(Rules::new(&model, &[]).unwrap());
                let mut walker = Walker::new(&model, &rules);
                // The state that the runs share is the one after the call.
                walker.start(policy, 1, 0).unwrap();
                walker.advance().unwrap();
                let solved = model.solve(walker.snapshot().clone(), 1000).unwrap();
                let wins = solved.ends.iter();
                let wins = wins.filter(|end| model.outcome(end.node) == Some("win"));
                let follows = exact.follows.as_ref().unwrap();
                let mut shares = follows.outcomes.iter();
                let win = shares.find(|o| o.outcome.as_deref() == Some("win"));
                close(win.unwrap().share, wins.map(|end| end.chance).sum());
                assert_eq!(follows.unfinished, 0.0);
                let children = node.children.iter();
                let sum: f64 = children.map(|c| c.policies[0].exact.unwrap().step).sum();
                close(sum, 1.0);
            }
        }
    }
}
