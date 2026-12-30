//! Choice nodes: what a policy makes of them, the use of the picked item, and the moves of items.
//!
//! A random policy leaves the choice open, to be rolled or followed like a chance. A weighted one
//! takes it here, and rolls nothing.

use super::random::{Dice, Stream};
use super::run::{Open, Place, Run, problem};
use super::{Action, Formula, Model, NodeId, Outcome, Pick, Policy, Scores, Spot};
use crate::error::Error;
use crate::formula::ItemId;
use crate::project::Origin;

impl<'g> Run<'g> {
    /// A choice between named options.
    #[inline(never)]
    pub(super) fn choose(
        &mut self,
        node: NodeId,
        conditions: &[Option<Formula>],
        options: &'g [Outcome],
    ) -> Result<Open<'g>, Error> {
        let policy = self.policy(node)?;
        let total = self.offer_options(node, conditions)?;
        if self.recording {
            self.note_options(node, total);
        }
        let Policy::Weighted(scores) = policy else {
            return Ok(Open::Choice(options, total));
        };
        let Some(Scores::Options(scores)) = &scores[node.0] else {
            unreachable!("checked when the model was built");
        };
        let index = self.best_option(scores)?;
        if self.recording {
            self.note_taken(node, index);
        }
        if self.log.is_some() {
            self.log_scored(node, scores, index)?;
        }
        if self.trail.is_some() {
            self.trail_way(node, index);
        }
        self.take(&options[index])?;
        Ok(Open::Nothing)
    }

    /// The ways of choice node `node` that the run could take now, by the numbers that its steps
    /// have. Each item of a pick is there once, and so is the pass. `false` if it is no choice.
    pub(super) fn ways_open(&mut self, node: NodeId, ways: &mut Vec<u32>) -> Result<bool, Error> {
        let model: &'g Model = self.model;
        match &model.nodes[node.0].action {
            Action::Choice { conditions, .. } => {
                self.offer_options(node, conditions)?;
                let available = self.weights.iter().enumerate();
                let available = available.filter(|&(_, &weight)| weight != 0.0);
                ways.extend(available.map(|(index, _)| index as u32));
            }
            Action::Pick(choice) => {
                self.offer_items(choice)?;
                let held = &self.snapshot.state.collections[choice.from];
                for (&item, &weight) in held.iter().zip(&self.weights) {
                    if weight != 0.0 && !ways.contains(&(item.0 as u32)) {
                        ways.push(item.0 as u32);
                    }
                }
                ways.push(model.items.len() as u32);
            }
            _ => return Ok(false),
        }
        Ok(true)
    }

    /// Takes `way` out of choice node `node`, where the run is, whatever its policy would take.
    /// The way is that of a step: an option, an item, of which the first available copy is taken,
    /// or the pass. `false` if the run cannot take it, and then nothing is taken.
    ///
    /// The caller counts the step.
    pub(super) fn take_forced(&mut self, node: NodeId, way: u32) -> Result<bool, Error> {
        let model: &'g Model = self.model;
        let policy = self.policy(node)?;
        match &model.nodes[node.0].action {
            Action::Choice {
                conditions,
                options,
            } => {
                let total = self.offer_options(node, conditions)?;
                let index = way as usize;
                if self.weights.get(index).is_none_or(|&weight| weight == 0.0) {
                    return Ok(false);
                }
                if self.recording {
                    self.note_options(node, total);
                    self.note_taken(node, index);
                }
                if self.trail.is_some() {
                    self.trail_way(node, index);
                }
                self.pass_over_the_roll(node, policy);
                self.take(&options[index])?;
            }
            Action::Pick(choice) => {
                let total = self.offer_items(choice)?;
                let held = &self.snapshot.state.collections[choice.from];
                let offered = |(index, &item): (usize, &ItemId)| {
                    (item.0 == way as usize && self.weights[index] != 0.0).then_some(index)
                };
                let index = if way as usize == model.items.len() {
                    held.len()
                } else {
                    match held.iter().enumerate().find_map(offered) {
                        Some(index) => index,
                        None => return Ok(false),
                    }
                };
                if self.recording {
                    self.note_items(node, choice, total);
                    self.note_picked(node, choice, index);
                }
                if self.trail.is_some() {
                    self.trail_picked(node, choice.from, index);
                }
                self.pass_over_the_roll(node, policy);
                self.take_pick(choice, index)?;
            }
            _ => return Ok(false),
        }
        Ok(true)
    }

    /// A random policy rolls for its choice. A forced one passes over that number, so that what
    /// rolls later in the same visit gets the numbers that it got before.
    fn pass_over_the_roll(&mut self, node: NodeId, policy: &Policy) {
        if matches!(policy, Policy::Random) && matches!(self.dice, Dice::Unused) {
            let snapshot = &self.snapshot;
            let visit = snapshot.visits[node.0] - 1;
            let identity = self.model.nodes[node.0].identity;
            let mut stream = Stream::new(snapshot.seed, snapshot.run, identity, visit);
            stream.next_f64();
            self.dice = Dice::Seeded(stream);
        }
    }

    /// Fills `weights` with 1 for each available option and 0 for the others,
    /// and returns how many there are. It changes nothing of the run.
    #[inline(always)]
    pub(super) fn offer_options(
        &mut self,
        node: NodeId,
        conditions: &[Option<Formula>],
    ) -> Result<f64, Error> {
        self.weights.clear();
        let mut total = 0.0;
        for condition in conditions {
            let available = match condition {
                Some(condition) => self.value(condition, None)? != 0.0,
                None => true,
            };
            let weight = f64::from(u8::from(available));
            self.weights.push(weight);
            total += weight;
        }
        if total == 0.0 {
            let origin = &self.model.nodes[node.0].origin;
            return Err(problem(origin, "no option is available"));
        }
        Ok(total)
    }

    /// The available option that scores highest, the first of equals. One must
    /// be available, as `weights` says.
    #[inline(always)]
    pub(super) fn best_option(&self, scores: &[Formula]) -> Result<usize, Error> {
        let mut best: Option<(usize, f64)> = None;
        for (index, formula) in scores.iter().enumerate() {
            if self.weights[index] == 0.0 {
                continue;
            }
            let score = self.value(formula, None)?;
            if best.is_none_or(|(_, highest)| score > highest) {
                best = Some((index, score));
            }
        }
        // Some option is available.
        let (index, _) = best.expect("an option to score");
        Ok(index)
    }

    /// A choice of an item, or of a pass.
    #[inline(never)]
    pub(super) fn choose_item(
        &mut self,
        node: NodeId,
        choice: &'g Pick,
    ) -> Result<Open<'g>, Error> {
        let policy = self.policy(node)?;
        let total = self.offer_items(choice)?;
        if self.recording {
            self.note_items(node, choice, total);
        }
        let Policy::Weighted(scores) = policy else {
            return Ok(Open::Pick(choice, total));
        };
        let Some(Scores::Pick { pick, pass }) = &scores[node.0] else {
            unreachable!("checked when the model was built");
        };
        let index = self.best_item(choice, pick, pass)?;
        if self.recording {
            self.note_picked(node, choice, index);
        }
        if self.log.is_some() {
            self.log_scored_pick(choice, pick, pass, index)?;
        }
        if self.trail.is_some() {
            self.trail_picked(node, choice.from, index);
        }
        self.take_pick(choice, index)?;
        Ok(Open::Nothing)
    }

    /// Fills `weights` with 1 for each place of the collection whose item can be picked, and 0 for
    /// the others. It then adds 1 for a pass, and returns their total. It changes nothing of the
    /// run.
    #[inline(always)]
    pub(super) fn offer_items(&mut self, choice: &Pick) -> Result<f64, Error> {
        let held = self.snapshot.state.collections[choice.from].len();
        self.weights.clear();
        let mut total = 1.0;
        for index in 0..held {
            let item = self.snapshot.state.collections[choice.from][index];
            self.spot = Spot::At(choice.from, index);
            let mut available = match &choice.condition {
                Some(condition) => self.value(condition, Some(item))? != 0.0,
                None => true,
            };
            if available && let Some(ability) = choice.uses {
                available = self.usable(ability, item)?;
            }
            let weight = f64::from(u8::from(available));
            self.weights.push(weight);
            total += weight;
        }
        // A pass is always possible.
        self.weights.push(1.0);
        Ok(total)
    }

    /// The score of the copy at `index` of a pick's collection.
    #[inline(always)]
    pub(super) fn score_item(
        &mut self,
        choice: &Pick,
        score: &Formula,
        index: usize,
    ) -> Result<f64, Error> {
        let item = self.snapshot.state.collections[choice.from][index];
        self.spot = Spot::At(choice.from, index);
        self.value(score, Some(item))
    }

    /// The place picked by a weighted policy, which is beyond the collection to
    /// pass. `weights` says what can be picked.
    #[inline(always)]
    pub(super) fn best_item(
        &mut self,
        choice: &Pick,
        pick: &Formula,
        pass: &Formula,
    ) -> Result<usize, Error> {
        let held = self.snapshot.state.collections[choice.from].len();
        let mut best: Option<(usize, f64)> = None;
        for index in 0..held {
            if self.weights[index] == 0.0 {
                continue;
            }
            let score = self.score_item(choice, pick, index)?;
            if best.is_none_or(|(_, highest)| score > highest) {
                best = Some((index, score));
            }
        }
        let passing = self.value(pass, None)?;
        Ok(match best {
            Some((index, highest)) if highest >= passing => index,
            _ => held,
        })
    }

    /// Notes which options of a `choice` node are available, of which there are
    /// `total`.
    #[inline(always)]
    fn note_options(&mut self, node: NodeId, total: f64) {
        let base = self.model.nodes[node.0].notes;
        for (index, &weight) in self.weights.iter().enumerate() {
            if weight != 0.0 {
                self.notes.push(base + index);
            }
        }
        if total > 1.0 {
            self.notes.push(base + 2 * self.weights.len());
        }
    }

    #[inline(always)]
    pub(super) fn note_taken(&mut self, node: NodeId, index: usize) {
        let base = self.model.nodes[node.0].notes;
        self.notes.push(base + self.weights.len() + index);
    }

    /// Notes which items a `pick` node offers, each once for any number of copies. `total` counts
    /// the copies and the pass.
    #[inline(always)]
    fn note_items(&mut self, node: NodeId, choice: &Pick, total: f64) {
        if total == 1.0 {
            return;
        }
        let base = self.model.nodes[node.0].notes;
        let held = &self.snapshot.state.collections[choice.from];
        for (index, &item) in held.iter().enumerate() {
            let offered = |i: usize| self.weights[i] != 0.0 && held[i] == item;
            if self.weights[index] != 0.0 && !(0..index).any(offered) {
                self.notes.push(base + item.0);
            }
        }
        self.notes.push(base + 2 * (self.model.items.len() + 1));
    }

    /// Notes the item at `index` of the collection as taken, or the pass.
    #[inline(always)]
    pub(super) fn note_picked(&mut self, node: NodeId, choice: &Pick, index: usize) {
        let base = self.model.nodes[node.0].notes;
        let held = &self.snapshot.state.collections[choice.from];
        let pass = self.model.items.len();
        let option = held.get(index).map_or(pass, |item| item.0);
        self.notes.push(base + pass + 1 + option);
    }

    fn policy(&self, node: NodeId) -> Result<&'g Policy, Error> {
        let model: &'g Model = self.model;
        match self.snapshot.policy {
            Some(policy) => Ok(&model.policies[policy.0]),
            None => {
                let origin = &model.nodes[node.0].origin;
                Err(problem(origin, "a policy is needed to choose here"))
            }
        }
    }

    /// Picks the item at `index` of the collection, or passes if that is beyond
    /// its end.
    #[inline(never)]
    pub(super) fn take_pick(&mut self, choice: &Pick, index: usize) -> Result<(), Error> {
        let held = &self.snapshot.state.collections[choice.from];
        let Some(&item) = held.get(index) else {
            self.snapshot.node = choice.pass;
            return Ok(());
        };
        self.place = Place {
            at: (choice.from, index),
            home: choice.from,
        };
        self.spot = Spot::Picked;
        self.apply(&choice.effects, Some(item), 0)?;
        self.snapshot.node = choice.next;
        Ok(())
    }

    /// Whether `item` has this ability and its `if` is true.
    fn usable(&self, ability: usize, item: ItemId) -> Result<bool, Error> {
        let model: &'g Model = self.model;
        Ok(match &model.abilities[ability][item.0] {
            Some(ability) => match &ability.condition {
                Some(condition) => self.value(condition, Some(item))? != 0.0,
                None => true,
            },
            None => false,
        })
    }

    /// Runs an ability of the picked item. Its `if` was worked out when the
    /// item was offered.
    pub(super) fn use_ability(
        &mut self,
        ability: usize,
        item: ItemId,
        depth: u32,
    ) -> Result<(), Error> {
        let model: &'g Model = self.model;
        let (_, by_item) = model.abilities.get_index(ability).expect("its own ability");
        let used = by_item[item.0]
            .as_ref()
            .expect("only items with it are offered");
        if self.log.is_some() {
            self.log_ability(item, ability);
        }
        self.apply(&used.effects, Some(item), depth)?;
        if self.log.is_some() {
            self.log_leave();
        }
        Ok(())
    }

    /// Moves the picked copy to the end of a collection. Copies with the same
    /// counters are alike, so the first of them is taken, and equal states stay
    /// equal.
    pub(super) fn move_picked(
        &mut self,
        item: ItemId,
        to: usize,
        origin: &Origin,
    ) -> Result<(), Error> {
        let Place { at, home: from } = self.place;
        let state = &self.snapshot.state;
        let counters = state.counters_at(at.0, at.1);
        let Some(index) = state.first_like(from, item, counters) else {
            let message = format!(
                "'{}' is no longer in '{}', where it was last put (a 'move: all' took it), \
                 so it cannot be moved",
                self.model.item(item).name(),
                self.model.collections[from],
            );
            return Err(problem(origin, message));
        };
        if from != to {
            self.fits(to, 1, "guard this with an 'if' on the pick", origin)?;
        }
        let state = &mut self.snapshot.state;
        state.duplicate(from, index, to);
        state.remove(from, index);
        self.place = Place {
            at: (to, state.collections[to].len() - 1),
            home: to,
        };
        Ok(())
    }

    /// Moves everything in one collection to the end of another.
    pub(super) fn move_all(
        &mut self,
        from: usize,
        to: usize,
        origin: &Origin,
    ) -> Result<(), Error> {
        let number = self.snapshot.state.collections[from].len();
        self.fits(to, number, "nothing was moved", origin)?;
        // Flushed on both sides, so that a trace shows it where it happens.
        if self.log.is_some() {
            self.log_changes();
        }
        // The picked copy is still followed if it is among them.
        if self.place.at.0 == from {
            let before = self.snapshot.state.collections[to].len();
            self.place.at = (to, before + self.place.at.1);
        }
        self.snapshot.state.move_all(from, to);
        if self.log.is_some() {
            self.log_changes();
        }
        Ok(())
    }

    /// Moves the items of one collection for which `condition` is true to the
    /// end of another, or of the same one. It is worked out for every item
    /// before any moves.
    pub(super) fn move_some(
        &mut self,
        from: usize,
        to: usize,
        condition: &Formula,
        origin: &Origin,
    ) -> Result<(), Error> {
        let outer = self.spot;
        let held = self.snapshot.state.collections[from].len();
        let mut moved = Vec::with_capacity(held);
        for index in 0..held {
            let item = self.snapshot.state.collections[from][index];
            self.spot = Spot::At(from, index);
            moved.push(self.value(condition, Some(item))? != 0.0);
        }
        self.spot = outer;
        let number = moved.iter().filter(|&&moves| moves).count();
        if from != to {
            self.fits(to, number, "nothing was moved", origin)?;
        }
        if self.log.is_some() {
            self.log_changes();
        }
        // The picked copy is still followed, wherever it ends up.
        let (at, index) = self.place.at;
        if at == from {
            let before = moved.iter().take(index).filter(|&&moves| moves).count();
            self.place.at = if moved.get(index) == Some(&true) {
                // After what `to` holds once the others have left it.
                let kept = self.snapshot.state.collections[to].len();
                let kept = if from == to { held - number } else { kept };
                (to, kept + before)
            } else {
                (from, index - before)
            };
        }
        self.snapshot.state.move_some(from, to, &moved);
        if self.log.is_some() {
            self.log_changes();
        }
        Ok(())
    }

    /// Fails if `number` more items do not fit in a collection.
    fn fits(&self, to: usize, number: usize, then: &str, origin: &Origin) -> Result<(), Error> {
        let held = self.snapshot.state.collections[to].len();
        match self.model.capacities[to] {
            Some(capacity) if held + number > capacity as usize => {
                let name = &self.model.collections[to];
                let message = format!("'{name}' is full: it holds at most {capacity}; {then}");
                Err(problem(origin, message))
            }
            _ => Ok(()),
        }
    }
}

#[cfg(test)]
impl Model {
    /// For tests of the tree: takes option `index` of the choice where a run stands as a plain run
    /// takes it, without the code of a forced step. The policy stays as it was.
    pub(crate) fn taken_by_hand(&self, from: super::Snapshot, index: usize) -> super::Snapshot {
        let policy = from.policy;
        let mut run = self.resume(from.with_policy(self.policy("random")));
        let node = run.snapshot.node;
        if run.snapshot.visits.is_empty() {
            run.snapshot.steps += 1;
        } else {
            run.enter(node).unwrap();
        }
        let Ok(Open::Choice(options, _)) = run.act(node) else {
            panic!("no choice here");
        };
        run.take(&options[index]).unwrap();
        run.into_snapshot().with_policy(policy)
    }
}
