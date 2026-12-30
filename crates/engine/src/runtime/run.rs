//! One run, node by node.

use std::mem::size_of;

use super::random::{Dice, Stream};
use super::trace::Log;
use super::trail::Trail;
use super::{Action, Draw, Effect, Formula, Model, NodeId, Outcome, Pick, PolicyId, Return, Spot};
use crate::error::Error;
use crate::formula::{Env, ItemId, State};
use crate::module::StackView;
use crate::project::Origin;

/// Everything about a run at one moment, so that it can be saved and resumed.
///
/// A snapshot belongs to the [`Model`] that made it: with another one its
/// contents mean nothing, and using it may panic.
#[derive(Debug, Clone, PartialEq)]
pub struct Snapshot {
    pub(super) policy: Option<PolicyId>,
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
    /// Becomes a copy of `other`, and keeps the memory that is already set aside.
    pub(crate) fn copy_from(&mut self, other: &Snapshot) {
        self.policy = other.policy;
        self.seed = other.seed;
        self.run = other.run;
        let (state, from) = (&mut self.state, &other.state);
        state.variables.clone_from(&from.variables);
        state.collections.clone_from(&from.collections);
        state.stacks.clone_from(&from.stacks);
        state.counters.clone_from(&from.counters);
        state.stride = from.stride;
        self.node = other.node;
        self.finished = other.finished;
        self.calls.clone_from(&other.calls);
        self.visits.clone_from(&other.visits);
        self.steps = other.steps;
    }

    /// The same position and state after `steps` steps, without what does not decide how the run
    /// goes on.
    pub(crate) fn bare(&self, steps: u32) -> Self {
        Self {
            seed: 0,
            run: 0,
            visits: Vec::new(),
            steps,
            ..self.clone()
        }
    }

    /// The policy that makes the run's choices.
    pub fn policy(&self) -> Option<PolicyId> {
        self.policy
    }

    /// The same position and state, with another policy for the choices from here on.
    pub fn with_policy(mut self, policy: Option<PolicyId>) -> Self {
        self.policy = policy;
        self
    }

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

    /// The variables, collections and stacks.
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

/// One record of a metric.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Record {
    /// The metric, by its position among [`Model::metrics`].
    pub metric: usize,
    /// Its value. A boolean is 0 or 1.
    pub value: f64,
    /// The value of its `by` formula, if it has one. A text is a number that
    /// stands for it.
    pub by: Option<f64>,
}

/// At least the size of a cache line, in bytes.
const LINE: usize = 128;

/// Where the picked copy is, followed as it moves.
#[derive(Clone, Copy, Default)]
pub(super) struct Place {
    /// The collection it is in, and its position there.
    pub at: (usize, usize),
    /// The collection it was last put in by name, which is where `move: item`
    /// looks for it.
    pub home: usize,
}

/// A run in progress.
pub struct Run<'g> {
    pub(super) model: &'g Model,
    pub(super) snapshot: Snapshot,
    /// Room to work out the weights of a `chance` node.
    pub(super) weights: Vec<f64>,
    /// Where a module's random numbers come from in the node being run.
    pub(super) dice: Dice,
    /// Room for the statuses that an event has counted.
    pub(super) counted: Vec<usize>,
    /// Room for the stacks that a stacking module sees.
    pub(super) views: Vec<StackView>,
    /// Where the picked copy is.
    pub(super) place: Place,
    /// The copy that `item` means, set wherever it is given a meaning.
    pub(super) spot: Spot,
    /// Room for the entries of a chance module.
    pub(super) values: Vec<f64>,
    /// What the metrics have recorded in this run.
    pub(super) records: Vec<Record>,
    /// What happened at the choice nodes. See [`ChoiceNode`](super::ChoiceNode).
    pub(super) notes: Vec<usize>,
    /// Whether to record and to note. The exact solver does neither.
    pub(super) recording: bool,
    /// What happens, if the run is being traced.
    pub(super) log: Option<Box<Log>>,
    /// The steps taken, if they are wanted for a tree.
    pub(super) trail: Option<Box<Trail>>,
}

/// What a node leaves to chance, for the caller of [`Run::act`] to settle.
pub(super) enum Open<'g> {
    Nothing,
    /// Outcomes or options whose weights are in `weights`, and their total.
    /// One is to be passed to [`Run::take`].
    Outcomes(&'g [Outcome], f64),
    /// The same for the options of a `choice` node, under a random policy.
    Choice(&'g [Outcome], f64),
    /// A draw whose item weights are in `weights`.
    Draw(&'g Draw),
    /// A pick with its weights in `weights`, and their total. There is one weight for each place in
    /// its collection and then one for a pass. Pass a position to [`Run::take_pick`].
    Pick(&'g Pick, f64),
}

impl Model {
    /// Starts run number `run`. `policy` makes its choices. Without one, a run that reaches a
    /// choice fails. It must be one of this model's.
    pub fn start(&self, policy: Option<PolicyId>, seed: u64, run: u64) -> Run<'_> {
        self.resume(Snapshot {
            policy,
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

    /// Carries on from a snapshot that this model made.
    pub fn resume(&self, snapshot: Snapshot) -> Run<'_> {
        Run {
            model: self,
            snapshot,
            weights: Vec::new(),
            dice: Dice::Unused,
            counted: Vec::new(),
            views: Vec::new(),
            place: Place::default(),
            spot: Spot::New,
            values: Vec::new(),
            records: Vec::new(),
            notes: Vec::new(),
            recording: true,
            log: None,
            trail: None,
        }
    }
}

impl<'g> Run<'g> {
    /// The run as it is now.
    pub fn snapshot(&self) -> &Snapshot {
        &self.snapshot
    }

    /// What the metrics have recorded since this `Run` started on the run, in
    /// order. A [`Snapshot`] does not keep them.
    pub fn records(&self) -> &[Record] {
        &self.records
    }

    /// What happened at the choice nodes since this `Run` started on the run.
    pub(crate) fn notes(&self) -> &[usize] {
        &self.notes
    }

    /// Gives up the run, and keeps where it got to.
    pub fn into_snapshot(self) -> Snapshot {
        self.snapshot
    }

    /// Sets spare memory aside after each buffer that a step writes to, so that the buffers of two
    /// threads never share a cache line. A shared line made ten threads less than half as fast.
    pub(super) fn keep_apart(&mut self) {
        fn spare<T>(buffer: &mut Vec<T>) {
            buffer.reserve(LINE / size_of::<T>());
        }
        let snapshot = &mut self.snapshot;
        spare(&mut snapshot.state.variables);
        spare(&mut snapshot.state.collections);
        snapshot.state.collections.iter_mut().for_each(spare);
        snapshot.state.counters.iter_mut().for_each(spare);
        spare(&mut snapshot.state.stacks);
        spare(&mut snapshot.calls);
        spare(&mut snapshot.visits);
        spare(&mut self.weights);
        spare(&mut self.counted);
        spare(&mut self.views);
        spare(&mut self.values);
        spare(&mut self.records);
        spare(&mut self.notes);
    }

    /// Starts again as another run, and keeps the memory that is already set aside.
    pub(super) fn restart(&mut self, seed: u64, run: u64) {
        let model = self.model;
        let snapshot = &mut self.snapshot;
        snapshot.seed = seed;
        snapshot.run = run;
        snapshot.state.variables.clone_from(&model.start.variables);
        snapshot
            .state
            .collections
            .clone_from(&model.start.collections);
        if model.start.stride > 0 {
            snapshot.state.counters.clone_from(&model.start.counters);
        }
        snapshot.state.stacks.clone_from(&model.start.stacks);
        self.rewind();
    }

    /// Starts the next run of the same campaign: only what lasts a campaign is
    /// kept.
    pub(super) fn carry_on(&mut self, seed: u64, run: u64) {
        let model = self.model;
        let snapshot = &mut self.snapshot;
        snapshot.seed = seed;
        snapshot.run = run;
        let state = &mut snapshot.state;
        let variables = state.variables.iter_mut().zip(&model.start.variables);
        for ((value, &start), &lasting) in variables.zip(&model.lasting_variables) {
            if !lasting {
                *value = start;
            }
        }
        let collections = state.collections.iter_mut().zip(&model.start.collections);
        for ((held, start), &lasting) in collections.zip(&model.lasting_collections) {
            if !lasting {
                held.clone_from(start);
            }
        }
        let counters = state.counters.iter_mut().zip(&model.start.counters);
        for ((held, start), &lasting) in counters.zip(&model.lasting_collections) {
            if !lasting {
                held.clone_from(start);
            }
        }
        state.stacks.clone_from(&model.start.stacks);
        self.rewind();
    }

    /// Goes back to the first node.
    fn rewind(&mut self) {
        let snapshot = &mut self.snapshot;
        snapshot.node = self.model.entry;
        snapshot.finished = false;
        snapshot.calls.clear();
        snapshot.visits.fill(0);
        snapshot.steps = 0;
        self.records.clear();
        self.notes.clear();
    }

    /// Runs one node, `call` and `end` nodes too. Returns `false`, and does nothing, if the run was
    /// already finished.
    ///
    /// After an error the state of the run is unspecified.
    pub fn step(&mut self) -> Result<bool, Error> {
        if self.snapshot.finished {
            return Ok(false);
        }
        let model = self.model;
        let id = self.snapshot.node;
        let node = &model.nodes[id.0];
        let visit = self.enter(id)?;

        let open = self.act(id)?;
        if matches!(open, Open::Nothing) {
            // This is here and not in `act`: there it made the simulation slower, even without
            // metrics.
            if self.snapshot.finished && !model.end_metrics.is_empty() {
                self.record(&model.end_metrics)?;
            }
            if self.trail.is_some() {
                self.trail_moved(id);
            }
            return Ok(true);
        }
        let snapshot = &self.snapshot;
        // A chance module that has rolled leaves its stream to be carried on.
        let mut stream = match std::mem::replace(&mut self.dice, Dice::Unused) {
            Dice::Seeded(stream) => stream,
            _ => Stream::new(snapshot.seed, snapshot.run, node.identity, visit),
        };
        let choice = matches!(open, Open::Choice(..));
        match open {
            Open::Nothing => {}
            Open::Outcomes(outcomes, total) | Open::Choice(outcomes, total) => {
                let picked = pick(&self.weights, total, stream.next_f64());
                if self.log.is_some() {
                    self.log_outcome(id, total, picked);
                }
                if choice && self.recording {
                    self.note_taken(id, picked);
                }
                if self.trail.is_some() {
                    self.trail_way(id, picked);
                }
                // A module among the outcome's effects carries on from here.
                self.dice = Dice::Seeded(stream);
                self.take(&outcomes[picked])?;
            }
            Open::Draw(draw) => {
                let kept = self.snapshot.state.collections[draw.into].len();
                self.draw(draw, &mut stream);
                if self.log.is_some() {
                    self.log_draw(draw, kept);
                }
                if self.trail.is_some() {
                    self.trail_drawn(id, draw, kept);
                }
            }
            Open::Pick(choice, total) => {
                let picked = pick(&self.weights, total, stream.next_f64());
                if self.log.is_some() {
                    self.log_pick(choice, total, picked);
                }
                if self.recording {
                    self.note_picked(id, choice, picked);
                }
                if self.trail.is_some() {
                    self.trail_picked(id, choice.from, picked);
                }
                self.dice = Dice::Seeded(stream);
                self.take_pick(choice, picked)?;
            }
        }
        Ok(true)
    }

    /// Counts the step and the visit to the current node of the run, if the limit allows one more.
    /// Returns the earlier number of visits.
    #[inline(always)]
    pub(super) fn enter(&mut self, id: NodeId) -> Result<u32, Error> {
        let model = self.model;
        if self.snapshot.steps >= model.limit {
            let message = format!("the run passed the limit of {} steps", model.limit);
            return Err(problem(&model.nodes[id.0].origin, message));
        }
        self.snapshot.steps += 1;
        let visit = self.snapshot.visits[id.0];
        self.snapshot.visits[id.0] += 1;
        self.dice = Dice::Unused;
        Ok(visit)
    }

    /// Draws from the items whose weights are in `weights`.
    #[inline(never)]
    fn draw(&mut self, draw: &Draw, stream: &mut Stream) {
        if let Some(from) = draw.from {
            return self.draw_from(draw, from, stream);
        }
        for _ in 0..self.room(draw) {
            // Added up afresh, so that rounding does not build up.
            let total: f64 = self.weights.iter().sum();
            if total == 0.0 {
                break;
            }
            let picked = pick(&self.weights, total, stream.next_f64());
            self.weights[picked] = 0.0;
            let counters = &self.model.new_counters[picked];
            self.snapshot
                .state
                .push(draw.into, ItemId(picked), counters);
        }
        self.snapshot.node = draw.next;
    }

    /// Draws from the copies in collection `from`, whose weights are in
    /// `weights`, and takes them out of it.
    fn draw_from(&mut self, draw: &Draw, from: usize, stream: &mut Stream) {
        let kept = self.snapshot.state.collections[draw.into].len();
        for _ in 0..self.room(draw) {
            let total: f64 = self.weights.iter().sum();
            if total == 0.0 {
                break;
            }
            let picked = pick(&self.weights, total, stream.next_f64());
            self.weights[picked] = 0.0;
            self.snapshot.state.duplicate(from, picked, draw.into);
        }
        // Removed afterwards, so that `weights` still matches the places.
        let state = &mut self.snapshot.state;
        for index in kept..state.collections[draw.into].len() {
            let item = state.collections[draw.into][index];
            let found = state.first_like(from, item, state.counters_at(draw.into, index));
            state.remove(from, found.expect("a copy of the item"));
        }
        self.snapshot.node = draw.next;
    }

    /// How many items a draw may add: fewer than it asks for only if it keeps
    /// what is there and that leaves too little room.
    pub(super) fn room(&self, draw: &Draw) -> u32 {
        let held = self.snapshot.state.collections[draw.into].len();
        match self.model.capacities[draw.into] {
            Some(capacity) => draw.count.min(capacity.saturating_sub(held as u32)),
            None => draw.count,
        }
    }

    /// Runs node `id`, where the run is, up to what is left to chance.
    ///
    /// Steps and visits are not counted here.
    // The compiler inlines this and what it calls: without that, the simulation is slower.
    #[inline(always)]
    pub(super) fn act(&mut self, id: NodeId) -> Result<Open<'g>, Error> {
        let model = self.model;
        match &model.nodes[id.0].action {
            Action::Effect { effects, next } => {
                self.apply(effects, None, 0)?;
                self.snapshot.node = *next;
            }
            Action::Check { cases, otherwise } => {
                let mut next = *otherwise;
                for (condition, target) in cases {
                    if self.value(condition, None)? != 0.0 {
                        next = *target;
                        break;
                    }
                }
                self.snapshot.node = next;
            }
            Action::Chance { weights, outcomes } => {
                let total = self.weigh(id, weights)?;
                return Ok(Open::Outcomes(outcomes, total));
            }
            Action::Module(chance) => {
                let total = self.weigh_by_module(chance)?;
                return Ok(Open::Outcomes(&chance.outcomes, total));
            }
            Action::Choice {
                conditions,
                options,
            } => return self.choose(id, conditions, options),
            Action::Pick(choice) => return self.choose_item(id, choice),
            Action::Draw(draw) => {
                self.weigh_items(id, draw)?;
                return Ok(Open::Draw(draw));
            }
            Action::Call { entry, .. } => {
                self.snapshot.calls.push(id);
                self.snapshot.node = *entry;
            }
            Action::End { outcome, effects } => {
                self.apply(effects, None, 0)?;
                let Some(caller) = self.snapshot.calls.pop() else {
                    self.snapshot.finished = true;
                    return Ok(Open::Nothing);
                };
                let Action::Call { next, .. } = &model.nodes[caller.0].action else {
                    unreachable!("only call nodes are returned to");
                };
                self.snapshot.node = match next {
                    Return::One(next) => *next,
                    Return::ByOutcome(targets) => {
                        let outcome = outcome.as_ref().expect("checked when the model was built");
                        targets[outcome.index]
                    }
                };
            }
        }
        Ok(Open::Nothing)
    }

    /// Records these metrics as the state is now.
    #[inline(never)]
    pub(super) fn record(&mut self, metrics: &[usize]) -> Result<(), Error> {
        if !self.recording {
            return Ok(());
        }
        let model = self.model;
        for &index in metrics {
            let metric = &model.metrics[index];
            // The addition of 0 turns -0 into 0.
            let value = self.value(&metric.value, None)? + 0.0;
            let by = match &metric.by {
                Some(by) => Some(self.value(by, None)? + 0.0),
                None => None,
            };
            let record = Record {
                metric: index,
                value,
                by,
            };
            self.records.push(record);
            if self.log.is_some() {
                self.log_record(record);
            }
        }
        Ok(())
    }

    /// Steps to the end of the run and returns the `end` node reached.
    ///
    /// After an error the state of the run is unspecified.
    pub fn finish(&mut self) -> Result<NodeId, Error> {
        while self.step()? {}
        Ok(self.snapshot.node)
    }

    /// What a formula reads now, where `item` means `item`.
    #[inline(always)]
    pub(super) fn env(&self, item: Option<ItemId>) -> Env<'_> {
        let state = &self.snapshot.state;
        let counters = match item {
            Some(item) if state.stride > 0 => self.counters_of(item),
            _ => &[],
        };
        Env {
            state,
            item,
            counters,
        }
    }

    /// The counters of the copy of `item` that is meant.
    #[inline(never)]
    fn counters_of(&self, item: ItemId) -> &[f64] {
        let (collection, index) = match self.spot {
            Spot::New => return &self.model.new_counters[item.0],
            Spot::At(collection, index) => (collection, index),
            Spot::Picked => self.place.at,
        };
        self.snapshot.state.counters_at(collection, index)
    }

    /// The value of a formula now, where `item` means `item`.
    #[inline(always)]
    pub(super) fn value(&self, formula: &Formula, item: Option<ItemId>) -> Result<f64, Error> {
        let value = formula.code.eval(&self.env(item));
        value.map_err(|fault| fault.at(&formula.origin))
    }

    /// Applies effects in order, and each one sees the changes of those before. `item` owns them,
    /// and `depth` is that of the event that they react to, or 0.
    #[inline(always)]
    pub(super) fn apply(
        &mut self,
        effects: &[Effect],
        item: Option<ItemId>,
        depth: u32,
    ) -> Result<(), Error> {
        for effect in effects {
            let Effect::Change(change) = effect else {
                self.perform(effect, item, depth)?;
                continue;
            };
            let value = self.value(&change.value, item)?;
            if !self.store(change.variable, change.add, value) {
                let origin = &change.value.origin;
                return Err(problem(origin, "the result is too large to represent"));
            }
        }
        Ok(())
    }

    /// Sets or adds to a variable. Returns `false` if the sum is too large.
    #[inline(always)]
    pub(super) fn store(&mut self, variable: usize, add: bool, mut value: f64) -> bool {
        let stored = &mut self.snapshot.state.variables[variable];
        if add {
            value += *stored;
            if !value.is_finite() {
                return false;
            }
        }
        // Turns -0 into 0, so that states which are equal also look the same
        // when the exact solver merges them.
        *stored = value + 0.0;
        true
    }

    /// Fills `weights` for a `chance` node and returns their total.
    #[inline(always)]
    fn weigh(&mut self, node: NodeId, formulas: &[Formula]) -> Result<f64, Error> {
        self.weights.clear();
        let mut total = 0.0;
        for formula in formulas {
            let weight = self.value(formula, None)?;
            if weight < 0.0 {
                let message = format!("a weight cannot be negative: {weight}");
                return Err(problem(&formula.origin, message));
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
        Err(problem(&self.model.nodes[node.0].origin, message))
    }

    /// Empties the collection that a draw fills, unless the draw keeps it. It then fills `weights`
    /// with the weight of each item that the draw could take. That is every item, or each place in
    /// the source collection. An item that the draw cannot take has weight 0.
    #[inline(never)]
    fn weigh_items(&mut self, node: NodeId, draw: &Draw) -> Result<(), Error> {
        // Worked out first, as it may look at what is about to go.
        let keep = match &draw.keep {
            Some(formula) => self.value(formula, None)? != 0.0,
            None => false,
        };
        if !keep {
            self.snapshot.state.clear(draw.into);
        }
        self.weights.clear();
        let mut total = 0.0;
        let candidates = match draw.from {
            Some(from) => self.snapshot.state.collections[from].len(),
            None => self.model.items.len(),
        };
        for candidate in 0..candidates {
            let held = &self.snapshot.state.collections;
            let item = match draw.from {
                Some(from) => held[from][candidate],
                None => ItemId(candidate),
            };
            let excluded = draw.exclude.iter().any(|&c| held[c].contains(&item));
            let weight = match &draw.weight {
                _ if excluded => 0.0,
                Some(formula) => {
                    self.spot = match draw.from {
                        Some(from) => Spot::At(from, candidate),
                        None => Spot::New,
                    };
                    let weight = self.value(formula, Some(item))?;
                    if weight < 0.0 {
                        let name = &self.model.items[item.0].name;
                        let message = format!("a weight cannot be negative: {weight} for '{name}'");
                        return Err(problem(&formula.origin, message));
                    }
                    weight
                }
                None => 1.0,
            };
            self.weights.push(weight);
            total += weight;
        }
        if !total.is_finite() {
            let origin = &self.model.nodes[node.0].origin;
            return Err(problem(origin, "the weights are too large to add up"));
        }
        Ok(())
    }

    /// Applies an outcome and moves to its target.
    #[inline(always)]
    pub(super) fn take(&mut self, outcome: &Outcome) -> Result<(), Error> {
        self.apply(&outcome.effects, None, 0)?;
        self.snapshot.node = outcome.next;
        Ok(())
    }
}

/// What a formula with no `item` reads.
pub(crate) fn env(state: &State) -> Env<'_> {
    Env {
        state,
        item: None,
        counters: &[],
    }
}

/// A problem found during a run.
pub(crate) fn problem(origin: &Origin, message: impl Into<String>) -> Error {
    Error {
        file: origin.file.to_string(),
        path: origin.path.clone(),
        line: Some(origin.line).filter(|&line| line > 0),
        message: message.into(),
    }
}

/// The position picked by `uniform`, from 0 up to 1, among weights that add up
/// to `total`. A zero weight is never picked.
pub(super) fn pick(weights: &[f64], total: f64, uniform: f64) -> usize {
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
