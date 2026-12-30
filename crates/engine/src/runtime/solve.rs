//! Every possible run at once: each outcome is followed, and equal states are
//! merged.
//!
//! The states reached after the same number of steps form a layer. Each round
//! runs one node for every state in the layer, which gives the next layer. So
//! the step limit applies exactly as it does in a simulation.

use std::fmt;
use std::hash::{Hash, Hasher};
use std::mem;

use indexmap::IndexMap;

use super::random::Dice;
use super::run::{Open, Run, Snapshot};
use super::{Draw, Model, NodeId};
use crate::error::Error;
use crate::formula::{ItemId, State};

/// The exact chances of every way a run can go on from one position.
#[derive(Debug, Clone, PartialEq)]
pub struct Solution {
    /// Each different way to end, in an order that is always the same.
    pub ends: Vec<End>,
    /// The chance of not having finished within the step limit.
    pub unfinished: f64,
    /// States visited: how often a node was run.
    pub states: usize,
}

impl Solution {
    /// The total chance of the ends that match.
    pub fn chance(&self, matches: impl Fn(&End) -> bool) -> f64 {
        let ends = self.ends.iter().filter(|end| matches(end));
        // Unlike `sum`, this is never -0.
        ends.fold(0.0, |total, end| total + end.chance)
    }
}

/// One way for a run to end.
#[derive(Debug, Clone, PartialEq)]
pub struct End {
    /// The `end` node of the start graph.
    pub node: NodeId,
    /// The variables, collections and stacks.
    pub state: State,
    /// The chance of ending at this node in this state.
    pub chance: f64,
}

/// Why there is no solution.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Unsolved {
    /// There are more than `most` states to follow.
    TooLarge {
        /// The limit that was passed.
        most: usize,
    },
    /// A state that can be reached has an error.
    Failed(Error),
    /// A module asks for a random number in a state that can be reached, and
    /// its outcomes cannot be followed. The error names the module and place.
    Random(Error),
}

impl fmt::Display for Unsolved {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooLarge { most } => write!(
                f,
                "there are more than {most} states to follow, \
                 so the project can only be simulated, or needs a higher limit"
            ),
            Self::Failed(error) | Self::Random(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for Unsolved {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::TooLarge { .. } => None,
            Self::Failed(error) | Self::Random(error) => Some(error),
        }
    }
}

impl From<Error> for Unsolved {
    fn from(error: Error) -> Self {
        Self::Failed(error)
    }
}

/// A snapshot as a key. Only its node, calls and state count, with numbers
/// compared by their bits: -0 is never stored, and NaN never occurs.
struct Position(Snapshot);

impl Position {
    fn bits(&self) -> impl Iterator<Item = u64> {
        self.0.state.variables.iter().map(|value| value.to_bits())
    }
}

impl PartialEq for Position {
    fn eq(&self, other: &Self) -> bool {
        self.0.node == other.0.node
            && self.0.calls == other.0.calls
            && self.bits().eq(other.bits())
            && self.0.state.collections == other.0.state.collections
            && self.0.state.stacks == other.0.state.stacks
            && self.0.state.counters == other.0.state.counters
    }
}

impl Eq for Position {}

impl Hash for Position {
    fn hash<H: Hasher>(&self, hasher: &mut H) {
        self.0.node.hash(hasher);
        self.0.calls.hash(hasher);
        self.bits().for_each(|bits| bits.hash(hasher));
        self.0.state.collections.hash(hasher);
        self.0.state.stacks.hash(hasher);
        // How many there are follows from the collections.
        let counters = self.0.state.counters.iter().flatten();
        counters.for_each(|value| value.to_bits().hash(hasher));
    }
}

/// States run between calls of a progress function.
const PROGRESS: usize = 100_000;

/// The work of solving.
struct Search<'g> {
    model: &'g Model,
    most: usize,
    /// The chance of each unfinished state that is to be run next.
    layer: IndexMap<Position, f64>,
    /// The chance of each way to end, however many steps it took.
    ends: IndexMap<Position, f64>,
    unfinished: f64,
    /// States run, and those of the layer being run.
    states: usize,
}

impl Search<'_> {
    /// Adds the chance of getting to a snapshot.
    fn reach(&mut self, snapshot: Snapshot, chance: f64) -> Result<(), Unsolved> {
        if snapshot.finished {
            // Only running an `end` node finishes a run, so there are never
            // more ends than states run, or 1.
            *self.ends.entry(Position(snapshot)).or_insert(0.0) += chance;
        } else if snapshot.steps >= self.model.limit {
            // It will never be run, so it need not be kept or counted.
            self.unfinished += chance;
        } else {
            *self.layer.entry(Position(snapshot)).or_insert(0.0) += chance;
            if self.layer.len() > self.most - self.states {
                return Err(Unsolved::TooLarge { most: self.most });
            }
        }
        Ok(())
    }

    /// Runs one node of a state, and reaches everything that can follow.
    fn follow(&mut self, mut snapshot: Snapshot, chance: f64) -> Result<(), Unsolved> {
        let model = self.model;
        let id = snapshot.node;
        snapshot.steps += 1;
        let mut run = exact(model, snapshot);
        match run.act(id).map_err(|error| stopped(&run, error))? {
            Open::Nothing => self.reach(run.snapshot, chance),
            Open::Outcomes(outcomes, total) | Open::Choice(outcomes, total) => {
                let (from, weights) = (run.snapshot, run.weights);
                for (outcome, weight) in outcomes.iter().zip(weights) {
                    let share = chance * (weight / total);
                    // A weight of 0, or a chance too small to represent.
                    if share == 0.0 {
                        continue;
                    }
                    let mut branch = exact(model, from.clone());
                    let taken = branch.take(outcome);
                    taken.map_err(|error| stopped(&branch, error))?;
                    self.reach(branch.snapshot, share)?;
                }
                Ok(())
            }
            Open::Pick(choice, total) => {
                let (from, weights) = (run.snapshot, run.weights);
                for (picked, weight) in weights.iter().enumerate() {
                    let share = chance * (weight / total);
                    if share == 0.0 {
                        continue;
                    }
                    let mut branch = exact(model, from.clone());
                    let taken = branch.take_pick(choice, picked);
                    taken.map_err(|error| stopped(&branch, error))?;
                    self.reach(branch.snapshot, share)?;
                }
                Ok(())
            }
            Open::Draw(draw) => {
                let room = run.room(draw);
                let (mut snapshot, mut weights) = (run.snapshot, run.weights);
                snapshot.node = draw.next;
                // Nothing drawn at the last step is ever looked at.
                if snapshot.steps >= model.limit {
                    self.unfinished += chance;
                    return Ok(());
                }
                match draw.from {
                    Some(from) => {
                        let mut pile = alike(&snapshot.state, from, &weights);
                        self.draws_from(draw, from, &mut snapshot, &mut pile, room, chance)
                    }
                    None => self.draws(draw, &mut snapshot, &mut weights, room, chance),
                }
            }
        }
    }

    /// Reaches every order in which `left` more items can be drawn, one at a
    /// time.
    fn draws(
        &mut self,
        draw: &Draw,
        snapshot: &mut Snapshot,
        weights: &mut [f64],
        left: u32,
        chance: f64,
    ) -> Result<(), Unsolved> {
        let total: f64 = weights.iter().sum();
        if left == 0 || total == 0.0 {
            return self.reach(snapshot.clone(), chance);
        }
        for item in 0..weights.len() {
            let weight = weights[item];
            let share = chance * (weight / total);
            if share == 0.0 {
                continue;
            }
            weights[item] = 0.0;
            let counters = &self.model.new_counters[item];
            let place = snapshot.state.collections[draw.into].len();
            snapshot.state.push(draw.into, ItemId(item), counters);
            self.draws(draw, snapshot, weights, left - 1, share)?;
            snapshot.state.remove(draw.into, place);
            weights[item] = weight;
        }
        Ok(())
    }

    /// [`Search::draws`] from a collection. Copies of an item are followed
    /// once, with their weights added, as they lead to the same states.
    fn draws_from(
        &mut self,
        draw: &Draw,
        from: usize,
        snapshot: &mut Snapshot,
        pile: &mut [Copies],
        left: u32,
        chance: f64,
    ) -> Result<(), Unsolved> {
        let weight = |copies: &Copies| copies.weight * f64::from(copies.left);
        let total: f64 = pile.iter().map(weight).sum();
        if left == 0 || total == 0.0 {
            return self.reach(snapshot.clone(), chance);
        }
        for index in 0..pile.len() {
            let share = chance * (weight(&pile[index]) / total);
            if share == 0.0 {
                continue;
            }
            let item = pile[index].item;
            let counters = pile[index].counters.clone();
            pile[index].left -= 1;
            let found = snapshot.state.first_like(from, item, &counters);
            let place = found.expect("a copy of the item");
            snapshot.state.remove(from, place);
            let drawn = snapshot.state.collections[draw.into].len();
            snapshot.state.push(draw.into, item, &counters);
            self.draws_from(draw, from, snapshot, pile, left - 1, share)?;
            snapshot.state.remove(draw.into, drawn);
            snapshot.state.insert(from, place, item, &counters);
            pile[index].left += 1;
        }
        Ok(())
    }
}

/// The copies of one item, with the same counters, in a collection being drawn
/// from.
struct Copies {
    item: ItemId,
    counters: Vec<f64>,
    /// The weight of each.
    weight: f64,
    left: u32,
}

/// Groups what a collection holds into alike copies, in order of first
/// appearance.
fn alike(state: &State, from: usize, weights: &[f64]) -> Vec<Copies> {
    let mut pile: Vec<Copies> = Vec::new();
    let held = state.collections[from].iter().enumerate();
    for ((index, &item), &weight) in held.zip(weights) {
        let counters = state.counters_at(from, index);
        let same = |copies: &&mut Copies| copies.item == item && copies.counters == counters;
        match pile.iter_mut().find(same) {
            Some(copies) => copies.left += 1,
            None => pile.push(Copies {
                item,
                counters: counters.to_vec(),
                weight,
                left: 1,
            }),
        }
    }
    pile
}

/// A run that rolls nothing.
fn exact(model: &Model, snapshot: Snapshot) -> Run<'_> {
    let mut run = model.resume(snapshot);
    run.dice = Dice::Exact;
    run.recording = false;
    run
}

/// Why a run that failed cannot be followed.
fn stopped(run: &Run, error: Error) -> Unsolved {
    if matches!(run.dice, Dice::Refused(_)) {
        Unsolved::Random(error)
    } else {
        Unsolved::Failed(error)
    }
}

impl Model {
    /// Follows every outcome from a snapshot that this model made, such as
    /// `start(None, 0, 0).into_snapshot()`, and gives the exact chance of each
    /// way to end. The snapshot's policy makes the choices; a random one has
    /// every available option followed. The seed, the run number and the visit
    /// counts play no part.
    /// Steps already taken count towards the step limit.
    ///
    /// Here a state is a position and state after some number of steps. The
    /// result is [`Unsolved::TooLarge`] exactly when more than `most` of them
    /// need a node run. This bounds time and memory: no more than that are
    /// ever held, and there are no more ends than states run.
    ///
    /// Any error in a state that can be reached is returned, however unlikely
    /// the state is. Running into the step limit is not an error.
    pub fn solve(&self, from: Snapshot, most: usize) -> Result<Solution, Unsolved> {
        self.solve_with(from, most, |_| {})
    }

    /// [`Model::solve`], calling `progress` with the number of states run so
    /// far: after every 100,000, and at the end.
    pub fn solve_with(
        &self,
        from: Snapshot,
        most: usize,
        mut progress: impl FnMut(usize),
    ) -> Result<Solution, Unsolved> {
        let mut search = Search {
            model: self,
            most,
            layer: IndexMap::new(),
            ends: IndexMap::new(),
            unfinished: 0.0,
            states: 0,
        };
        let steps = from.steps;
        let start = Snapshot {
            seed: 0,
            run: 0,
            visits: Vec::new(),
            ..from
        };
        search.reach(start, 1.0)?;
        let mut followed = 0;
        // Every state of a layer has taken the same number of steps.
        for _ in steps..self.limit {
            if search.layer.is_empty() {
                break;
            }
            let layer = mem::take(&mut search.layer);
            search.states += layer.len();
            for (position, chance) in layer {
                search.follow(position.0, chance)?;
                followed += 1;
                if followed % PROGRESS == 0 {
                    progress(followed);
                }
            }
        }
        progress(followed);
        let ends = search
            .ends
            .into_iter()
            .map(|(Position(snapshot), chance)| End {
                node: snapshot.node,
                state: snapshot.state,
                chance,
            });
        Ok(Solution {
            ends: ends.collect(),
            unfinished: search.unfinished,
            states: search.states,
        })
    }
}
