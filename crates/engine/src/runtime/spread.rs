//! The exact counterpart of a [`Walker`](super::trail::Walker): from the states that runs stand in
//! at a stop, each with its chance, follows every way to the next stop.
//!
//! The states that runs stand in are a *spread*. They are keyed by what the solver compares. Equal
//! keys merge, and their chances add up.
//!
//! The number of steps only matters for the step limit, so states that differ in it merge as well,
//! and take the largest number. A state with fewer steps reaches the limit no sooner than one with
//! more. So if a merged spread never reaches the limit, its chances are exact. If it does, it must
//! be worked out again with the numbers of steps *apart*, as part of the key.

use std::borrow::Borrow;
use std::collections::{BTreeMap, HashMap};
use std::hash::{Hash, Hasher};
use std::mem;
use std::rc::Rc;
use std::sync::Arc;

use indexmap::{IndexMap, IndexSet};

use super::run::Snapshot;
use super::solve::{Unsolved, follow, forced};
use super::trail::{Rules, StepKey, Trail, Way};
use super::{Model, PolicyId};

/// A snapshot as a key. Only its node, calls and state count, with numbers
/// compared by their bits: -0 is never stored, and NaN never occurs.
pub(crate) struct Position<S = Snapshot>(pub(crate) S);

impl<S: Borrow<Snapshot>> Position<S> {
    fn bits(&self) -> impl Iterator<Item = u64> {
        let variables = &self.0.borrow().state.variables;
        variables.iter().map(|value| value.to_bits())
    }
}

impl<S: Borrow<Snapshot>> PartialEq for Position<S> {
    fn eq(&self, other: &Self) -> bool {
        let (mine, theirs) = (self.0.borrow(), other.0.borrow());
        mine.node == theirs.node
            && mine.calls == theirs.calls
            && self.bits().eq(other.bits())
            && mine.state.collections == theirs.state.collections
            && mine.state.stacks == theirs.state.stacks
            && mine.state.counters == theirs.state.counters
    }
}

impl<S: Borrow<Snapshot>> Eq for Position<S> {}

impl<S: Borrow<Snapshot>> Hash for Position<S> {
    fn hash<H: Hasher>(&self, hasher: &mut H) {
        let snapshot = self.0.borrow();
        snapshot.node.hash(hasher);
        snapshot.calls.hash(hasher);
        self.bits().for_each(|bits| bits.hash(hasher));
        snapshot.state.collections.hash(hasher);
        snapshot.state.stacks.hash(hasher);
        // How many there are follows from the collections.
        let counters = snapshot.state.counters.iter().flatten();
        counters.for_each(|value| value.to_bits().hash(hasher));
    }
}

impl Snapshot {
    /// Whether this is the same position and state, whatever the number of steps.
    pub(crate) fn alike(&self, other: &Snapshot) -> bool {
        Position(self) == Position(other)
    }
}

/// What to do with each way out of a node, as [`follow`] finds it.
pub(super) trait Reach {
    /// What notes the step of a branch, if steps are wanted.
    fn trail(&mut self) -> &mut Option<Box<Trail>>;

    /// Takes a branch, with the chance of it.
    fn reach(&mut self, snapshot: Snapshot, chance: f64) -> Result<(), Unsolved>;

    /// Called for a draw at the last step. `true` if the chance is all that matters of it.
    fn skips_the_last_draw(&mut self, chance: f64) -> bool;
}

/// The states that runs stand in, each with its chance, in an order that is always the same.
#[derive(Default)]
pub(crate) struct Spread {
    pub states: Vec<(Snapshot, f64)>,
    /// Whether states that differ in their number of steps are kept apart, here and in the spreads
    /// that follow from this one.
    pub apart: bool,
    /// Whether a state may have a larger number of steps than a run in it has taken, because states
    /// merged. It is never so for a spread that keeps them apart.
    pub raised: bool,
}

impl Spread {
    /// The chance of all of them.
    pub fn total(&self) -> f64 {
        // Unlike `sum`, this is never -0.
        self.states.iter().fold(0.0, |total, (_, c)| total + c)
    }

    /// About the memory that it takes.
    pub fn size(&self) -> usize {
        let held = self.states.iter();
        held.map(|(snapshot, _)| snapshot.size() + size_of::<f64>())
            .sum()
    }
}

/// Where a spread goes: the spread of the states just before the next step after each step, and the
/// chance of no step within the step limit.
pub(crate) struct Expansion {
    pub steps: Vec<(StepKey, Arc<Spread>)>,
    pub unfinished: f64,
    /// [`Spread::raised`] of the walk, without which `unfinished` is exact.
    pub raised: bool,
}

impl Expansion {
    /// The spread after the one step of a walk that begins with a step already taken, and the
    /// chance of no stop within the step limit.
    fn only(mut self, apart: bool) -> (Spread, f64) {
        let spread = self.steps.pop().map(|(_, spread)| spread);
        let spread = spread.and_then(Arc::into_inner).unwrap_or(Spread {
            apart,
            ..Spread::default()
        });
        (spread, self.unfinished)
    }

    /// About the memory that it takes.
    pub fn size(&self) -> usize {
        let steps = self.steps.iter();
        steps
            .map(|(_, spread)| size_of::<StepKey>() + spread.size())
            .sum()
    }
}

/// A state that waits to be run: the number of the step it has taken, or 0 if it has taken none,
/// and its position.
type Waiting = (usize, Position<Rc<Snapshot>>);

/// A state at the stop after a step. The number of steps is 0 unless they are kept apart.
type Found = (u32, bool, Position);

/// A walk of a spread.
struct Walk<'g> {
    model: &'g Model,
    rules: &'g Arc<Rules>,
    most: usize,
    trail: Option<Box<Trail>>,
    /// See [`Spread::apart`].
    apart: bool,
    /// See [`Spread::raised`].
    raised: bool,
    /// The steps taken, whose numbers are their positions plus 1.
    steps: IndexSet<StepKey>,
    /// By the number of steps of the run, which is the largest of those that merged.
    pending: BTreeMap<u32, IndexMap<Waiting, f64>>,
    /// Where each state of `pending` waits, so that it merges across the numbers of steps. Empty
    /// if they are kept apart.
    waits: HashMap<Waiting, u32>,
    /// The spread after each of `steps`, with the chance and the number of steps of each state.
    found: Vec<IndexMap<Found, (f64, u32)>>,
    unfinished: f64,
    /// States held in `pending` and `found`.
    held: usize,
    /// States run.
    ran: usize,
    /// The step of the state being followed, or 0.
    taken: usize,
}

impl Walk<'_> {
    /// Puts a state where it goes.
    fn place(&mut self, snapshot: Snapshot, chance: f64, taken: usize) -> Result<(), Unsolved> {
        let waits = !snapshot.finished
            && snapshot.steps < self.model.limit
            && !self.rules.stops_at(self.model, &snapshot);
        if taken == 0 {
            if snapshot.finished {
                // It takes no step from here.
            } else if snapshot.steps >= self.model.limit {
                self.unfinished += chance;
            } else {
                self.wait(snapshot, chance, taken)?;
            }
        } else if waits {
            self.wait(snapshot, chance, taken)?;
        } else {
            // At the next stop, at an end, or unable to get there.
            let steps = snapshot.steps;
            let apart = if self.apart { steps } else { 0 };
            let found = &mut self.found[taken - 1];
            let count = found.len();
            let held = found
                .entry((apart, snapshot.finished, Position(snapshot)))
                .or_insert((0.0, steps));
            held.0 += chance;
            self.raised |= held.1 != steps;
            held.1 = held.1.max(steps);
            self.held += found.len() - count;
        }
        self.check()
    }

    fn wait(&mut self, snapshot: Snapshot, chance: f64, taken: usize) -> Result<(), Unsolved> {
        let steps = snapshot.steps;
        let snapshot = Rc::new(snapshot);
        let key = || (taken, Position(Rc::clone(&snapshot)));
        let before = match self.apart {
            true => None,
            false => self.waits.get(&key()).copied(),
        };
        match before {
            // It joins one that waits, and takes the larger number of steps of the two.
            Some(before) => {
                self.raised |= before != steps;
                let mut all = chance;
                if before < steps {
                    let old = self.pending.get_mut(&before).expect("it waits there");
                    all += old.swap_remove(&key()).expect("it waits there");
                    self.waits.insert(key(), steps);
                }
                let layer = self.pending.entry(before.max(steps)).or_default();
                *layer.entry(key()).or_insert(0.0) += all;
            }
            None => {
                if !self.apart {
                    self.waits.insert(key(), steps);
                }
                let layer = self.pending.entry(steps).or_default();
                let count = layer.len();
                *layer.entry(key()).or_insert(0.0) += chance;
                self.held += layer.len() - count;
            }
        }
        self.check()
    }

    fn check(&self) -> Result<(), Unsolved> {
        if self.held > self.most.saturating_sub(self.ran) {
            return Err(Unsolved::TooLarge { most: self.most });
        }
        Ok(())
    }

    /// Follows every state that waits, those with the fewest steps first. A state that is reached
    /// again after it has run, with more steps, runs again.
    fn run(&mut self) -> Result<(), Unsolved> {
        while let Some((steps, layer)) = self.pending.pop_first() {
            if !self.apart {
                for key in layer.keys() {
                    self.waits.remove(key);
                }
            }
            for ((taken, Position(snapshot)), chance) in layer {
                let mut snapshot = Rc::unwrap_or_clone(snapshot);
                snapshot.steps = steps;
                self.held -= 1;
                self.ran += 1;
                self.taken = taken;
                if let Some(trail) = &mut self.trail {
                    trail.stand(&snapshot);
                }
                let model = self.model;
                follow(model, snapshot, chance, self)?;
            }
        }
        Ok(())
    }

    fn end(mut self) -> Expansion {
        let (apart, raised) = (self.apart, self.raised);
        let spread = |found: IndexMap<Found, (f64, u32)>| {
            let states = found.into_iter();
            let states = states.map(|((_, _, Position(mut snapshot)), (chance, steps))| {
                snapshot.steps = steps;
                (snapshot, chance)
            });
            Arc::new(Spread {
                states: states.collect(),
                apart,
                raised,
            })
        };
        let found = mem::take(&mut self.found).into_iter().map(spread);
        Expansion {
            steps: self.steps.into_iter().zip(found).collect(),
            unfinished: self.unfinished,
            raised,
        }
    }
}

impl Reach for Walk<'_> {
    fn trail(&mut self) -> &mut Option<Box<Trail>> {
        &mut self.trail
    }

    fn reach(&mut self, snapshot: Snapshot, chance: f64) -> Result<(), Unsolved> {
        let step = self.trail.as_mut().and_then(|trail| trail.take_step());
        let mut taken = self.taken;
        if taken == 0
            && let Some(step) = step
        {
            let (index, new) = self.steps.insert_full(step);
            if new {
                self.found.push(IndexMap::new());
            }
            taken = index + 1;
        }
        self.place(snapshot, chance, taken)
    }

    fn skips_the_last_draw(&mut self, _: f64) -> bool {
        // The items drawn may be a step.
        false
    }
}

impl Model {
    fn walk<'g>(&'g self, rules: &'g Arc<Rules>, most: usize, apart: bool) -> Walk<'g> {
        Walk {
            model: self,
            rules,
            most,
            trail: Some(Box::new(Trail::new(rules))),
            apart,
            raised: false,
            steps: IndexSet::new(),
            pending: BTreeMap::new(),
            waits: HashMap::new(),
            found: Vec::new(),
            unfinished: 0.0,
            held: 0,
            ran: 0,
            taken: 0,
        }
    }

    /// The spread of the start of a run, taken to its first stop.
    pub(crate) fn start_spread(
        &self,
        rules: &Arc<Rules>,
        policy: Option<PolicyId>,
        most: usize,
        apart: bool,
    ) -> Result<Spread, Unsolved> {
        let mut start = self.start(policy, 0, 0).into_snapshot();
        start.visits = Vec::new();
        // As if a step had been taken, so that it goes on to the stop.
        let mut walk = self.walk(rules, most, apart);
        walk.found.push(IndexMap::new());
        walk.steps.insert((self.entry, Way::End));
        walk.place(start, 1.0, 1)?;
        walk.run()?;
        Ok(walk.end().only(apart).0)
    }

    /// [`Model::advance`] with the way of `step` forced: each state of the spread that stands at
    /// its node and can take it does so with its whole chance, and goes on to the next stop. The
    /// others drop out. It gives the spread there, and the chance of no stop within the step limit.
    pub(crate) fn force_spread(
        &self,
        rules: &Arc<Rules>,
        from: &Spread,
        step: &StepKey,
        most: usize,
    ) -> Result<(Spread, f64), Unsolved> {
        let mut walk = self.walk(rules, most, from.apart);
        walk.raised = from.raised;
        walk.found.push(IndexMap::new());
        walk.steps.insert(step.clone());
        if let (node, Way::Index(way)) = step {
            for (snapshot, chance) in &from.states {
                if snapshot.position() != Some(*node) || snapshot.steps >= self.limit {
                    continue;
                }
                if let Some(next) = forced(self, snapshot.clone(), *way)? {
                    walk.place(next, *chance, 1)?;
                }
            }
        }
        walk.run()?;
        Ok(walk.end().only(from.apart))
    }

    /// Follows every way from a spread to the next step and on to the stop after it. The
    /// snapshots of the spread stand at stops. Like the solver, it gives up when it must run and
    /// hold more than `most` states in all, which bounds its time and memory.
    pub(crate) fn advance(
        &self,
        rules: &Arc<Rules>,
        from: &Spread,
        most: usize,
    ) -> Result<Expansion, Unsolved> {
        let mut walk = self.walk(rules, most, from.apart);
        walk.raised = from.raised;
        for (snapshot, chance) in &from.states {
            walk.place(snapshot.clone(), *chance, 0)?;
        }
        walk.run()?;
        Ok(walk.end())
    }
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, HashMap};
    use std::sync::Arc;

    use super::*;
    use crate::module::{EffectCall, Input, Module, Use};
    use crate::project::Scalar;
    use crate::runtime::Walker;
    use crate::{Registry, load};

    const ITEMS: &str = "ant: {}\nbee: {}\ncow: {}\n";

    const POLICIES: &str = "random: { type: random }\n";

    /// A draw, a pick, and a call of a graph that loops.
    const NODES: &str =
        "  a: { type: chance, draw: { from: items, count: 2, into: hand }, next: b }
  b:
    type: choice
    pick: { from: hand }
    do: [{ add: x, by: 1 }, { move: item, to: kept }]
    next: c
    pass: c
  c: { type: call, graph: sub, next: { hi: d, lo: e } }
  d: { type: end, outcome: win }
  e: { type: end, outcome: loss }
";

    const SUB: &str = "  s:
    type: chance
    outcomes:
      again: { weight: 1, next: s }
      high: { weight: 2, next: h }
      low: { weight: 1, next: l }
  h: { type: end, outcome: hi }
  l: { type: end, outcome: lo }
";

    /// A module effect that sets `x` to a random number.
    struct Roll;

    impl Module for Roll {
        fn inputs(&self) -> Vec<Input> {
            Vec::new()
        }

        fn uses(&self) -> Vec<Use> {
            vec![Use::Effects]
        }

        fn effects(&self, call: &mut EffectCall) -> Result<(), String> {
            let number = call.random();
            call.set("x", Scalar::Number(number));
            Ok(())
        }
    }

    fn built(nodes: &str, limit: u32) -> Model {
        let mut registry = Registry::default();
        registry.register_module("roll", Roll);
        let main = format!(
            "version: 1\nstart: main\nevents: [tick]\nlimits: {{ steps: {limit} }}\n\
             include: {{ state: state.yaml, items: items.yaml, graphs: [main.yaml, sub.yaml], \
             policies: policies.yaml }}\n"
        );
        let graph = |id: &str, entry: &str, nodes: &str| {
            format!("id: {id}\nentry: {entry}\nnodes:\n{nodes}")
        };
        let loaded = load(&registry, |file| {
            Ok(match file {
                "project.yaml" => main.clone(),
                "state.yaml" => "variables:\n  x: { type: number, start: 0 }\n\
                                 collections:\n  hand: {}\n  kept: {}\n"
                    .to_string(),
                "items.yaml" => ITEMS.to_string(),
                "policies.yaml" => POLICIES.to_string(),
                "sub.yaml" => graph("sub", "s", SUB),
                _ => graph("main", "a", nodes),
            })
        });
        let project = loaded.into_project().unwrap();
        Model::new(&project, &registry).unwrap()
    }

    /// The chance of each step of an expansion, by name.
    fn shares(model: &Model, rules: &Rules, found: &Expansion) -> BTreeMap<String, f64> {
        let each = found.steps.iter().map(|(step, spread)| {
            let (node, way) = model.step_names(rules, step);
            (format!("{node}: {way}"), spread.total())
        });
        each.collect()
    }

    fn rules(model: &Model, unfold: &[&str]) -> Arc<Rules> {
        let unfold: Vec<String> = unfold.iter().map(ToString::to_string).collect();
        Arc::new(Rules::new(model, &unfold).unwrap())
    }

    /// Follows every step of a tree of spreads, and compares each share with that of the sampled
    /// walkers that got to the same place.
    fn agrees(model: &Model, rules: &Arc<Rules>, depth: usize) {
        const RUNS: u64 = 40_000;
        let policy = model.policy("random");
        let mut walker = Walker::new(model, rules);
        let mut counts: HashMap<Vec<StepKey>, u64> = HashMap::new();
        let text = |path: &[StepKey]| {
            let names = path.iter().map(|key| model.step_names(rules, key));
            names.map(|(n, w)| format!("{n}: {w}")).collect::<Vec<_>>()
        };
        for run in 0..RUNS {
            walker.start(policy, 1, run).unwrap();
            let mut path = Vec::new();
            for _ in 0..depth {
                let Some(step) = walker.advance().unwrap() else {
                    break;
                };
                path.push(step);
                *counts.entry(path.clone()).or_insert(0) += 1;
            }
        }
        let start = model.start_spread(rules, policy, 1000, false).unwrap();
        assert!((start.total() - 1.0).abs() < 1e-12);
        let mut open = vec![(Vec::new(), Arc::new(start))];
        let mut seen = 0;
        while let Some((path, spread)) = open.pop() {
            let found = model.advance(rules, &spread, 10_000).unwrap();
            let after: f64 = found.steps.iter().map(|(_, s)| s.total()).sum();
            let ended = spread.states.iter().filter(|(s, _)| s.end().is_some());
            let ended: f64 = ended.map(|(_, chance)| chance).sum();
            assert!(
                (after + found.unfinished + ended - spread.total()).abs() < 1e-12,
                "{:?}",
                text(&path)
            );
            for (step, next) in found.steps {
                let path = [&path[..], &[step]].concat();
                let chance = next.total();
                let count = counts.get(&path).copied().unwrap_or(0) as f64;
                let error = (chance * (1.0 - chance) / RUNS as f64).sqrt();
                assert!(
                    (count / RUNS as f64 - chance).abs() <= 5.0 * error + 1e-12,
                    "{:?}: {chance} against {count}",
                    text(&path)
                );
                seen += u64::from(count > 0.0);
                if path.len() < depth {
                    open.push((path, next));
                }
            }
        }
        assert_eq!(seen, counts.len() as u64);
    }

    #[test]
    fn an_advance_agrees_with_many_sampled_walkers() {
        let model = built(NODES, 1000);
        agrees(&model, &rules(&model, &[]), 4);
        agrees(&model, &rules(&model, &["sub"]), 5);
    }

    #[test]
    fn a_fold_is_one_step_per_call_and_a_draw_is_the_set_of_its_items() {
        let model = built(NODES, 1000);
        let rules = rules(&model, &[]);
        let start = model
            .start_spread(&rules, model.policy("random"), 100, false)
            .unwrap();
        let drawn = model.advance(&rules, &start, 1000).unwrap();
        // Both orders of each pair are one step.
        let found = shares(&model, &rules, &drawn);
        let names: Vec<&str> = found.keys().map(String::as_str).collect();
        assert_eq!(
            names,
            ["main.a: ant, bee", "main.a: ant, cow", "main.a: bee, cow"]
        );
        assert!(
            found
                .values()
                .all(|&chance| (chance - 1.0 / 3.0).abs() < 1e-12)
        );
        let picked = model.advance(&rules, &drawn.steps[0].1, 1000).unwrap();
        assert_eq!(picked.steps.len(), 3);
        // The call of `sub` is one step, however long it loops.
        let called = model.advance(&rules, &picked.steps[0].1, 100_000).unwrap();
        let found = shares(&model, &rules, &called);
        assert_eq!(
            found.keys().map(String::as_str).collect::<Vec<_>>(),
            ["main.c: hi", "main.c: lo"]
        );
    }

    #[test]
    fn the_step_limit_leaves_some_chance_unfinished() {
        let model = built(NODES, 7);
        let rules = rules(&model, &[]);
        let mut spread = model
            .start_spread(&rules, model.policy("random"), 100, false)
            .unwrap();
        // The draw and the pick.
        for _ in 0..2 {
            let found = model.advance(&rules, &spread, 1000).unwrap();
            assert_eq!(found.unfinished, 0.0);
            spread = Arc::into_inner(found.steps.into_iter().next().unwrap().1).unwrap();
        }
        // The call takes the third step, so four steps are left to leave the loop in.
        let found = model.advance(&rules, &spread, 1000).unwrap();
        let after: f64 = found.steps.iter().map(|(_, s)| s.total()).sum();
        assert!(found.unfinished > 0.0);
        assert!((after + found.unfinished - spread.total()).abs() < 1e-12);
    }

    #[test]
    fn a_module_that_rolls_dice_cannot_be_followed() {
        let nodes = "  a: { type: chance, outcomes: { l: { weight: 1, next: r }, m: { weight: 1, next: r } } }
  r: { type: effect, do: [{ module: roll }], next: z }
  z: { type: end }
";
        let model = built(nodes, 1000);
        let rules = rules(&model, &[]);
        let start = model
            .start_spread(&rules, model.policy("random"), 100, false)
            .unwrap();
        // The step itself rolls nothing, but the way on from it does.
        let found = model.advance(&rules, &start, 100);
        assert!(matches!(found, Err(Unsolved::Random(_))));
    }

    #[test]
    fn too_many_states_are_refused() {
        let model = built(NODES, 1000);
        let rules = rules(&model, &[]);
        let start = model
            .start_spread(&rules, model.policy("random"), 100, false)
            .unwrap();
        let found = model.advance(&rules, &start, 2);
        assert!(matches!(found, Err(Unsolved::TooLarge { most: 2 })));
    }
}
