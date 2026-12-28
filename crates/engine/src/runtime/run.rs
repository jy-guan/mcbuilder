//! One run, node by node.

use std::mem::size_of;

use super::random::Stream;
use super::{Action, Effect, Game, NodeId, Outcome, Return};
use crate::error::Error;
use crate::formula::{Env, State};

/// Everything about a run at one moment, so that it can be saved and resumed.
///
/// A snapshot belongs to the [`Game`] that made it: with another one its
/// contents mean nothing, and using it may panic.
#[derive(Debug, Clone, PartialEq)]
pub struct Snapshot {
    pub(super) seed: u64,
    pub(super) run: u64,
    pub(super) state: State,
    /// The node about to run, or the one the run ended at.
    pub(super) node: NodeId,
    pub(super) finished: bool,
    /// The `call` nodes still to return to, innermost last.
    pub(super) calls: Vec<NodeId>,
    /// How often each node has run.
    pub(super) visits: Vec<u32>,
    pub(super) steps: u32,
}

impl Snapshot {
    /// The seed of the run.
    pub fn seed(&self) -> u64 {
        self.seed
    }

    /// The number of the run.
    pub fn run(&self) -> u64 {
        self.run
    }

    /// The node about to run, or `None` once the run is finished.
    pub fn position(&self) -> Option<NodeId> {
        (!self.finished).then_some(self.node)
    }

    /// The `end` node of the start graph that the run reached, once finished.
    pub fn end(&self) -> Option<NodeId> {
        self.finished.then_some(self.node)
    }

    /// Nodes run so far.
    pub fn steps(&self) -> u32 {
        self.steps
    }

    /// The variables and collections.
    pub fn state(&self) -> &State {
        &self.state
    }

    /// The same position and state, with the randomness of another run from
    /// here on. With the same seed and run number, nothing changes.
    pub fn with_run(mut self, seed: u64, run: u64) -> Self {
        self.seed = seed;
        self.run = run;
        self
    }
}

/// At least the size of a cache line, in bytes.
const LINE: usize = 128;

/// A run in progress.
pub struct Run<'g> {
    game: &'g Game,
    pub(super) snapshot: Snapshot,
    /// Room to work out the weights of a `chance` node.
    pub(super) weights: Vec<f64>,
}

impl Game {
    /// Starts run number `run`.
    pub fn start(&self, seed: u64, run: u64) -> Run<'_> {
        self.resume(Snapshot {
            seed,
            run,
            state: self.start.clone(),
            node: self.entry,
            finished: false,
            calls: Vec::new(),
            visits: vec![0; self.nodes.len()],
            steps: 0,
        })
    }

    /// Carries on from a snapshot that this game made.
    pub fn resume(&self, snapshot: Snapshot) -> Run<'_> {
        Run {
            game: self,
            snapshot,
            weights: Vec::new(),
        }
    }
}

impl<'g> Run<'g> {
    /// The run as it is now.
    pub fn snapshot(&self) -> &Snapshot {
        &self.snapshot
    }

    /// Gives up the run, keeping where it got to.
    pub fn into_snapshot(self) -> Snapshot {
        self.snapshot
    }

    /// Sets aside spare memory after each buffer that a step writes to, so that
    /// the buffers of two threads never share a cache line. Sharing one made
    /// ten threads less than half as fast.
    pub(super) fn keep_apart(&mut self) {
        fn spare<T>(buffer: &mut Vec<T>) {
            buffer.reserve(LINE / size_of::<T>());
        }
        let snapshot = &mut self.snapshot;
        spare(&mut snapshot.state.variables);
        spare(&mut snapshot.state.collections);
        spare(&mut snapshot.calls);
        spare(&mut snapshot.visits);
        spare(&mut self.weights);
    }

    /// Starts again as another run, keeping the memory already set aside.
    pub(super) fn restart(&mut self, seed: u64, run: u64) {
        let game = self.game;
        let snapshot = &mut self.snapshot;
        snapshot.seed = seed;
        snapshot.run = run;
        snapshot.state.variables.clone_from(&game.start.variables);
        snapshot
            .state
            .collections
            .clone_from(&game.start.collections);
        snapshot.node = game.entry;
        snapshot.finished = false;
        snapshot.calls.clear();
        snapshot.visits.fill(0);
        snapshot.steps = 0;
    }

    /// Runs one node, including `call` and `end` nodes. Returns `false`, having
    /// done nothing, if the run was already finished.
    ///
    /// After an error the state of the run is unspecified.
    pub fn step(&mut self) -> Result<bool, Error> {
        if self.snapshot.finished {
            return Ok(false);
        }
        let game = self.game;
        let id = self.snapshot.node;
        let node = &game.nodes[id.0];
        if self.snapshot.steps >= game.limit {
            return Err(Error {
                file: node.origin.file.to_string(),
                path: node.origin.path.clone(),
                line: Some(node.origin.line).filter(|&line| line > 0),
                message: format!("the run passed the limit of {} steps", game.limit),
            });
        }
        self.snapshot.steps += 1;
        let visit = self.snapshot.visits[id.0];
        self.snapshot.visits[id.0] += 1;

        if let Some((outcomes, total)) = self.act(id)? {
            let snapshot = &self.snapshot;
            let mut stream = Stream::new(snapshot.seed, snapshot.run, node.identity, visit);
            let picked = pick(&self.weights, total, stream.next_f64());
            self.take(&outcomes[picked])?;
        }
        Ok(true)
    }

    /// Runs node `id`, where the run is. A `chance` node is left for the caller
    /// to choose from: its weights are put in `weights`, and its outcomes and
    /// their total are returned, one of which to pass to [`Run::take`].
    ///
    /// Steps and visits are not counted here.
    // This and what it calls are inlined: without that, simulating is slower.
    #[inline(always)]
    pub(super) fn act(&mut self, id: NodeId) -> Result<Option<(&'g [Outcome], f64)>, Error> {
        let game = self.game;
        match &game.nodes[id.0].action {
            Action::Effect { effects, next } => {
                self.apply(effects)?;
                self.snapshot.node = *next;
            }
            Action::Check { cases, otherwise } => {
                let mut next = *otherwise;
                for (condition, target) in cases {
                    let env = env(&self.snapshot.state);
                    let holds = condition.code.eval(&env);
                    if holds.map_err(|fault| fault.at(&condition.origin))? != 0.0 {
                        next = *target;
                        break;
                    }
                }
                self.snapshot.node = next;
            }
            Action::Chance { outcomes } => {
                let total = self.weigh(id, outcomes)?;
                return Ok(Some((outcomes, total)));
            }
            Action::Call { entry, .. } => {
                self.snapshot.calls.push(id);
                self.snapshot.node = *entry;
            }
            Action::End { outcome, effects } => {
                self.apply(effects)?;
                let Some(caller) = self.snapshot.calls.pop() else {
                    self.snapshot.finished = true;
                    return Ok(None);
                };
                let Action::Call { next, .. } = &game.nodes[caller.0].action else {
                    unreachable!("only call nodes are returned to");
                };
                self.snapshot.node = match next {
                    Return::One(next) => *next,
                    Return::ByOutcome(targets) => {
                        let outcome = outcome.as_ref().expect("checked when the game was built");
                        targets[outcome.index]
                    }
                };
            }
        }
        Ok(None)
    }

    /// Steps to the end of the run and returns the `end` node reached.
    ///
    /// After an error the state of the run is unspecified.
    pub fn finish(&mut self) -> Result<NodeId, Error> {
        while self.step()? {}
        Ok(self.snapshot.node)
    }

    /// Applies effects in order, each seeing the changes of those before.
    #[inline(always)]
    fn apply(&mut self, effects: &[Effect]) -> Result<(), Error> {
        for effect in effects {
            let formula = &effect.value;
            let value = formula.code.eval(&env(&self.snapshot.state));
            let mut value = value.map_err(|fault| fault.at(&formula.origin))?;
            let stored = &mut self.snapshot.state.variables[effect.variable];
            if effect.add {
                value += *stored;
                if !value.is_finite() {
                    return Err(problem(formula, "the result is too large to represent"));
                }
            }
            // Turns -0 into 0, so that states which are equal also look the
            // same when the exact solver merges them.
            *stored = value + 0.0;
        }
        Ok(())
    }

    /// Fills `weights` for a `chance` node and returns their total.
    #[inline(always)]
    fn weigh(&mut self, node: NodeId, outcomes: &[Outcome]) -> Result<f64, Error> {
        self.weights.clear();
        let mut total = 0.0;
        for outcome in outcomes {
            let formula = &outcome.weight;
            let weight = formula.code.eval(&env(&self.snapshot.state));
            let weight = weight.map_err(|fault| fault.at(&formula.origin))?;
            if weight < 0.0 {
                let message = format!("a weight cannot be negative: {weight}");
                return Err(problem(formula, message));
            }
            self.weights.push(weight);
            total += weight;
        }
        let message = if total == 0.0 {
            "the weights are all zero"
        } else if !total.is_finite() {
            "the weights are too large to add up"
        } else {
            return Ok(total);
        };
        let origin = &self.game.nodes[node.0].origin;
        Err(Error {
            file: origin.file.to_string(),
            path: origin.path.clone(),
            line: Some(origin.line).filter(|&line| line > 0),
            message: message.to_string(),
        })
    }

    /// Applies an outcome and moves to its target.
    #[inline(always)]
    pub(super) fn take(&mut self, outcome: &Outcome) -> Result<(), Error> {
        self.apply(&outcome.effects)?;
        self.snapshot.node = outcome.next;
        Ok(())
    }
}

fn env(state: &State) -> Env<'_> {
    Env { state, item: None }
}

/// A problem with the formula's result.
fn problem(formula: &super::Formula, message: impl Into<String>) -> Error {
    Error {
        file: formula.origin.file.to_string(),
        path: formula.origin.path.clone(),
        line: Some(formula.origin.line).filter(|&line| line > 0),
        message: message.into(),
    }
}

/// The position picked by `uniform`, from 0 up to 1, among weights that add up
/// to `total`. A zero weight is never picked.
fn pick(weights: &[f64], total: f64, uniform: f64) -> usize {
    let mut left = uniform * total;
    let mut last = 0;
    for (index, &weight) in weights.iter().enumerate() {
        if weight > 0.0 {
            if left < weight {
                return index;
            }
            left -= weight;
            last = index;
        }
    }
    // Rounding can leave a sliver beyond the last weight.
    last
}

#[cfg(test)]
mod tests {
    use super::pick;

    /// The largest number below 1.
    const ALMOST_ONE: f64 = 1.0 - f64::EPSILON / 2.0;

    #[test]
    fn picks_in_proportion() {
        let weights = [1.0, 3.0];
        assert_eq!(pick(&weights, 4.0, 0.0), 0);
        assert_eq!(pick(&weights, 4.0, 0.2499), 0);
        assert_eq!(pick(&weights, 4.0, 0.25), 1);
        assert_eq!(pick(&weights, 4.0, ALMOST_ONE), 1);
    }

    #[test]
    fn never_picks_a_zero_weight() {
        let weights = [0.0, 0.1, 0.0, 0.2, 0.3, 0.0];
        let total = weights.iter().sum();
        assert_eq!(pick(&weights, total, 0.0), 1);
        assert_eq!(pick(&weights, total, ALMOST_ONE), 4);
        // So small that `uniform * total` rounds up to the total.
        let tiny = f64::from_bits(1);
        assert_eq!(pick(&[0.0, tiny, 0.0], tiny, ALMOST_ONE), 1);
    }
}
