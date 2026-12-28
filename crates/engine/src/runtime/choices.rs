//! Choice nodes: what a policy makes of them, and moving the picked item.
//!
//! A random policy leaves the choice open, to be rolled or followed like a
//! chance. A weighted one takes it here, rolling nothing.

use super::run::{Open, Run, problem};
use super::{Formula, Game, NodeId, Outcome, Pick, Policy, Scores};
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
            let available = match &choice.condition {
                Some(condition) => self.value(condition, Some(item))? != 0.0,
                None => true,
            };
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
        self.picked = index;
        self.apply(&choice.effects, Some(item), 0)?;
        self.snapshot.node = choice.next;
        Ok(())
    }

    /// Moves the picked item to the end of a collection. It is named by its
    /// place, since a collection may hold the same item twice.
    pub(super) fn move_picked(
        &mut self,
        from: usize,
        to: usize,
        origin: &Origin,
    ) -> Result<(), Error> {
        let collections = &mut self.snapshot.state.collections;
        let capacity = self.game.capacities[to];
        if let Some(capacity) = capacity
            && from != to
            && collections[to].len() >= capacity as usize
        {
            let name = &self.game.collections[to];
            let message = format!(
                "'{name}' is full: it holds at most {capacity}; guard this with an 'if' on the pick"
            );
            return Err(problem(origin, message));
        }
        let item: ItemId = collections[from].remove(self.picked);
        collections[to].push(item);
        Ok(())
    }
}
