//! Every possible run at once: each outcome is followed, and equal states are
//! merged.
//!
//! The states reached after the same number of steps form a layer. Each round
//! runs one node for every state in the layer, which gives the next layer. So
//! the step limit applies exactly as it does in a simulation.

use std::collections::BTreeMap;
use std::fmt;
use std::mem;

use indexmap::IndexMap;

use super::random::Dice;
use super::run::{Open, Run, Snapshot};
use super::spread::{Position, Reach};
use super::trail::Trail;
use super::{Draw, Model, NodeId};
use crate::error::Error;
use crate::formula::{ItemId, State};

/// The exact chances of every way a run can go on from one position.
#[derive(Debug, Clone, PartialEq)]
pub struct Solution {
    /// Each different way to end, in an order that is always the same.
    pub ends: Vec<End>,
    /// The chance of no finish within the step limit.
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
    /// The chance of an end at this node in this state.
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

/// States run between calls of a progress function.
const PROGRESS: usize = 100_000;

/// The work of the solver.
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
    /// The solver wants no steps, so this is always empty.
    trail: Option<Box<Trail>>,
}

impl Search<'_> {
    /// Adds the chance of arrival at a snapshot.
    fn reach(&mut self, snapshot: Snapshot, chance: f64) -> Result<(), Unsolved> {
        if snapshot.finished {
            // Only the run of an `end` node finishes a run, so there are never more ends than
            // states run, or 1.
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
}

impl Reach for Search<'_> {
    fn trail(&mut self) -> &mut Option<Box<Trail>> {
        &mut self.trail
    }

    fn reach(&mut self, snapshot: Snapshot, chance: f64) -> Result<(), Unsolved> {
        Search::reach(self, snapshot, chance)
    }

    /// Nothing drawn at the last step is ever looked at.
    fn skips_the_last_draw(&mut self, chance: f64) -> bool {
        self.unfinished += chance;
        true
    }
}

/// Runs one node of a state, and reaches everything that can follow. The state has a step left.
pub(super) fn follow<R: Reach>(
    model: &Model,
    mut snapshot: Snapshot,
    chance: f64,
    to: &mut R,
) -> Result<(), Unsolved> {
    let id = snapshot.node;
    snapshot.steps += 1;
    let mut run = exact(model, snapshot);
    run.trail = to.trail().take();
    let open = run.act(id).map_err(|error| stopped(&run, error))?;
    if matches!(open, Open::Nothing) && run.trail.is_some() {
        run.trail_moved(id);
    }
    *to.trail() = run.trail.take();
    match open {
        Open::Nothing => to.reach(run.snapshot, chance),
        Open::Outcomes(outcomes, total) | Open::Choice(outcomes, total) => {
            let (from, weights) = (run.snapshot, run.weights);
            for (index, (outcome, weight)) in outcomes.iter().zip(weights).enumerate() {
                let share = chance * (weight / total);
                // A weight of 0, or a chance too small to represent.
                if share == 0.0 {
                    continue;
                }
                let mut branch = exact(model, from.clone());
                branch.trail = to.trail().take();
                if branch.trail.is_some() {
                    branch.trail_way(id, index);
                }
                let taken = branch.take(outcome);
                taken.map_err(|error| stopped(&branch, error))?;
                *to.trail() = branch.trail.take();
                to.reach(branch.snapshot, share)?;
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
                branch.trail = to.trail().take();
                if branch.trail.is_some() {
                    branch.trail_picked(id, choice.from, picked);
                }
                let taken = branch.take_pick(choice, picked);
                taken.map_err(|error| stopped(&branch, error))?;
                *to.trail() = branch.trail.take();
                to.reach(branch.snapshot, share)?;
            }
            Ok(())
        }
        Open::Draw(draw) => {
            let room = run.room(draw);
            let (mut snapshot, mut weights) = (run.snapshot, run.weights);
            snapshot.node = draw.next;
            if snapshot.steps >= model.limit && to.skips_the_last_draw(chance) {
                return Ok(());
            }
            let drawn = Drawn {
                model,
                id,
                draw,
                kept: snapshot.state.collections[draw.into].len(),
            };
            match draw.from {
                Some(from) => {
                    let mut pile = alike(&snapshot.state, from, &weights);
                    drawn.from(from, &mut snapshot, &mut pile, room, chance, to)
                }
                None => drawn.items(&mut snapshot, &mut weights, room, chance, to),
            }
        }
    }
}

/// A draw being followed: the node, and how many items the collection held before.
struct Drawn<'g> {
    model: &'g Model,
    id: NodeId,
    draw: &'g Draw,
    kept: usize,
}

impl Drawn<'_> {
    /// Reaches one set of drawn items.
    fn reach<R: Reach>(
        &self,
        snapshot: &Snapshot,
        chance: f64,
        to: &mut R,
    ) -> Result<(), Unsolved> {
        if let Some(trail) = to.trail() {
            let drawn = &snapshot.state.collections[self.draw.into][self.kept..];
            trail.note_drawn(self.model, self.id, drawn);
        }
        to.reach(snapshot.clone(), chance)
    }

    /// Reaches every order in which `left` more items can be drawn, one at a
    /// time.
    fn items<R: Reach>(
        &self,
        snapshot: &mut Snapshot,
        weights: &mut [f64],
        left: u32,
        chance: f64,
        to: &mut R,
    ) -> Result<(), Unsolved> {
        let total: f64 = weights.iter().sum();
        if left == 0 || total == 0.0 {
            return self.reach(snapshot, chance, to);
        }
        let into = self.draw.into;
        for item in 0..weights.len() {
            let weight = weights[item];
            let share = chance * (weight / total);
            if share == 0.0 {
                continue;
            }
            weights[item] = 0.0;
            let counters = &self.model.new_counters[item];
            let place = snapshot.state.collections[into].len();
            snapshot.state.push(into, ItemId(item), counters);
            self.items(snapshot, weights, left - 1, share, to)?;
            snapshot.state.remove(into, place);
            weights[item] = weight;
        }
        Ok(())
    }

    /// [`Drawn::items`] from a collection. Copies of an item are followed
    /// once, with their weights added, as they lead to the same states.
    fn from<R: Reach>(
        &self,
        from: usize,
        snapshot: &mut Snapshot,
        pile: &mut [Copies],
        left: u32,
        chance: f64,
        to: &mut R,
    ) -> Result<(), Unsolved> {
        let weight = |copies: &Copies| copies.weight * f64::from(copies.left);
        let total: f64 = pile.iter().map(weight).sum();
        if left == 0 || total == 0.0 {
            return self.reach(snapshot, chance, to);
        }
        let into = self.draw.into;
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
            let drawn = snapshot.state.collections[into].len();
            snapshot.state.push(into, item, &counters);
            self.from(from, snapshot, pile, left - 1, share, to)?;
            snapshot.state.remove(into, drawn);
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

/// Takes `way` out of the choice node where a state stands, which has a step left. `None` if it
/// cannot take it. This is what [`Run::take_forced`] does to a run, without the dice.
pub(super) fn forced(
    model: &Model,
    mut snapshot: Snapshot,
    way: u32,
) -> Result<Option<Snapshot>, Unsolved> {
    let id = snapshot.node;
    snapshot.steps += 1;
    let mut run = exact(model, snapshot);
    let taken = run.take_forced(id, way);
    let taken = taken.map_err(|error| stopped(&run, error))?;
    Ok(taken.then_some(run.snapshot))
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
    /// `start(None, 0, 0).into_snapshot()`, and gives the exact chance of each end. The policy of
    /// the snapshot makes the choices. With a random one, it follows every available option. The
    /// seed, the run number and the visit counts have no effect. Earlier steps count towards the
    /// step limit.
    ///
    /// Here a state is a position and state after some number of steps. The
    /// result is [`Unsolved::TooLarge`] exactly when more than `most` of them
    /// need a node run. This bounds time and memory: no more than that are
    /// ever held, and there are no more ends than states run.
    ///
    /// It returns any error in a state that can be reached, however unlikely the state is. A run
    /// that reaches the step limit is not an error.
    pub fn solve(&self, from: Snapshot, most: usize) -> Result<Solution, Unsolved> {
        self.solve_with(from, most, |_| {})
    }

    /// [`Model::solve`], with a call to `progress` with the number of states run so far: after
    /// every 100,000, and at the end.
    pub fn solve_with(
        &self,
        from: Snapshot,
        most: usize,
        progress: impl FnMut(usize),
    ) -> Result<Solution, Unsolved> {
        self.solve_from([(from, 1.0)], most, progress)
    }

    /// [`Model::solve`] from several snapshots, each with its chance. Each of them joins the
    /// others that have taken as many steps, so that the step limit stays exact. The chances of the
    /// ends and of `unfinished` add up to the total of the chances given.
    pub fn solve_spread(
        &self,
        from: &[(Snapshot, f64)],
        most: usize,
    ) -> Result<Solution, Unsolved> {
        self.solve_from(from.iter().cloned(), most, |_| {})
    }

    fn solve_from(
        &self,
        from: impl IntoIterator<Item = (Snapshot, f64)>,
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
            trail: None,
        };
        // Those that wait for the layer of their own number of steps.
        let mut later: BTreeMap<u32, Vec<(Snapshot, f64)>> = BTreeMap::new();
        for (snapshot, chance) in from {
            let start = Snapshot {
                seed: 0,
                run: 0,
                visits: Vec::new(),
                ..snapshot
            };
            if start.finished || start.steps >= self.limit {
                search.reach(start, chance)?;
            } else {
                later.entry(start.steps).or_default().push((start, chance));
            }
        }
        let mut followed = 0;
        let mut steps = 0;
        // Every state of a layer has taken the same number of steps.
        loop {
            if search.layer.is_empty() {
                let Some(&next) = later.keys().next() else {
                    break;
                };
                steps = next;
            }
            for (snapshot, chance) in later.remove(&steps).unwrap_or_default() {
                search.reach(snapshot, chance)?;
            }
            let layer = mem::take(&mut search.layer);
            search.states += layer.len();
            for (position, chance) in layer {
                follow(self, position.0, chance, &mut search)?;
                followed += 1;
                if followed % PROGRESS == 0 {
                    progress(followed);
                }
            }
            steps += 1;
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
