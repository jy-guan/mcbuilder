//! Choice nodes: what a policy makes of them, using the picked item, and moving
//! items.
//!
//! A random policy leaves the choice open, to be rolled or followed like a
//! chance. A weighted one takes it here, rolling nothing.

use super::run::{Open, Place, Run, problem};
use super::{Formula, Game, NodeId, Outcome, Pick, Policy, Scores, Spot};
use crate::error::Error;
use crate::formula::ItemId;
use crate::model::Origin;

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
            let origin = &self.game.nodes[node.0].origin;
            return Err(problem(origin, "no option is available"));
        }
        let Policy::Weighted(scores) = policy else {
            return Ok(Open::Outcomes(options, total));
        };
        let Some(Scores::Options(scores)) = &scores[node.0] else {
            unreachable!("checked when the game was built");
        };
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
        if self.log.is_some() {
            self.log_scored(node, scores, index)?;
        }
        self.take(&options[index])?;
        Ok(Open::Nothing)
    }

    /// A choice of an item, or of passing.
    #[inline(never)]
    pub(super) fn choose_item(
        &mut self,
        node: NodeId,
        choice: &'g Pick,
    ) -> Result<Open<'g>, Error> {
        let policy = self.policy(node)?;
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
        // Passing is always possible.
        self.weights.push(1.0);
        let Policy::Weighted(scores) = policy else {
            return Ok(Open::Pick(choice, total));
        };
        let Some(Scores::Pick { pick, pass }) = &scores[node.0] else {
            unreachable!("checked when the game was built");
        };
        let mut best: Option<(usize, f64)> = None;
        for index in 0..held {
            if self.weights[index] == 0.0 {
                continue;
            }
            let item = self.snapshot.state.collections[choice.from][index];
            self.spot = Spot::At(choice.from, index);
            let score = self.value(pick, Some(item))?;
            if best.is_none_or(|(_, highest)| score > highest) {
                best = Some((index, score));
            }
        }
        let passing = self.value(pass, None)?;
        let index = match best {
            Some((index, highest)) if highest >= passing => index,
            _ => held,
        };
        if self.log.is_some() {
            self.log_scored_pick(choice, pick, pass, index)?;
        }
        self.take_pick(choice, index)?;
        Ok(Open::Nothing)
    }

    fn policy(&self, node: NodeId) -> Result<&'g Policy, Error> {
        let game: &'g Game = self.game;
        match self.snapshot.policy {
            Some(policy) => Ok(&game.policies[policy.0]),
            None => {
                let origin = &game.nodes[node.0].origin;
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
        let game: &'g Game = self.game;
        Ok(match &game.abilities[ability][item.0] {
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
        let game: &'g Game = self.game;
        let (_, by_item) = game.abilities.get_index(ability).expect("its own ability");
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
                self.game.item(item).name(),
                self.game.collections[from],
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

    /// Fails if `number` more items do not fit in a collection.
    fn fits(&self, to: usize, number: usize, then: &str, origin: &Origin) -> Result<(), Error> {
        let held = self.snapshot.state.collections[to].len();
        match self.game.capacities[to] {
            Some(capacity) if held + number > capacity as usize => {
                let name = &self.game.collections[to];
                let message = format!("'{name}' is full: it holds at most {capacity}; {then}");
                Err(problem(origin, message))
            }
            _ => Ok(()),
        }
    }
}
