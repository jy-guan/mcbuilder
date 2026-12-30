//! A search of every run for the first step that has a name, or after which a formula is true.

use std::cmp::Reverse;
use std::collections::HashMap;

use serde::Serialize;

use super::{Chance, Tree, TreeError, TreeStep};
use crate::error::{Error, suggestion};
use crate::formula::{Compiled, Env, ItemId};
use crate::project::Origin;
use crate::runtime::{Failure, Named, Observer, Snapshot, StepKey};

/// The most paths that are listed.
const LISTED: usize = 20;

/// About as many runs as are searched before their paths are counted.
const CHUNK: u64 = 8192;

/// What to search the runs for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Search {
    /// A node, outcome, option or item.
    Name(String),
    /// A formula that is true or false, with no `item`.
    Formula(String),
}

/// What a name stood for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub enum Matched {
    Node,
    /// An outcome, option or node that a `check` goes on to.
    Way,
    Item,
}

/// What was asked.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub enum Searched {
    Name { name: String, matched: Vec<Matched> },
    Formula { formula: String },
}

/// What a search found. Every share is of all runs of a policy.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct Found {
    pub search: Searched,
    /// Why something named can never be a step.
    pub notes: Vec<String>,
    /// For each policy, the runs that found it anywhere.
    pub policies: Vec<Chance>,
    /// The paths to the first steps found, the most likely first.
    pub paths: Vec<FoundPath>,
    /// The paths that are not listed.
    pub others: OtherPaths,
    /// For an item, each collection that held it in some run, in the order of the project.
    pub held: Vec<HeldIn>,
}

/// For an item: the runs that had it in one collection.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct HeldIn {
    pub collection: String,
    /// For each policy, the runs whose collection held it after some step, or at the start.
    pub policies: Vec<Chance>,
    /// The paths to the first step after which the collection held it, the most likely first.
    pub paths: Vec<FoundPath>,
    /// The paths that are not listed.
    pub others: OtherPaths,
}

/// The runs whose first step found is at the end of a path.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct FoundPath {
    /// From the start. It is empty for what the start has.
    pub path: Vec<TreeStep>,
    /// `None` for a policy with no run there.
    pub policies: Vec<Option<Chance>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct OtherPaths {
    pub paths: usize,
    /// Their runs, for each policy.
    pub runs: Vec<u64>,
}

/// What says whether a run has got to what is searched for.
enum Finder {
    Name(Named),
    Formula(Compiled),
}

/// One run that found something.
struct Hit {
    /// The steps to the last find, or further.
    path: Vec<StepKey>,
    /// The length of the path at each first find: anywhere, and then in each collection.
    at: Vec<Option<usize>>,
}

/// The first finds of one thing, counted by their paths.
struct Tally {
    paths: HashMap<Vec<StepKey>, Vec<u64>>,
    /// The runs that found it, for each policy.
    found: Vec<u64>,
}

impl Tally {
    fn new(policies: usize) -> Self {
        Self {
            paths: HashMap::new(),
            found: vec![0; policies],
        }
    }

    /// Counts one run of the policy at `index`, which found it at the end of `path`.
    fn add(&mut self, index: usize, path: &[StepKey]) {
        self.found[index] += 1;
        match self.paths.get_mut(path) {
            Some(counts) => counts[index] += 1,
            None => {
                let mut counts = vec![0; self.found.len()];
                counts[index] = 1;
                self.paths.insert(path.to_vec(), counts);
            }
        }
    }

    /// The shares of each policy, the paths that are listed, and the rest.
    fn finish(self, tree: &Tree) -> (Vec<Chance>, Vec<FoundPath>, OtherPaths) {
        let runs = tree.settings.runs.get();
        let share = |count: u64| Chance::of(count, runs).expect("a tree has runs");
        let mut paths: Vec<(Vec<StepKey>, Vec<u64>)> = self.paths.into_iter().collect();
        let steps =
            |keys: &[StepKey]| -> Vec<TreeStep> { keys.iter().map(|key| tree.step(key)).collect() };
        paths.sort_by_cached_key(|(keys, counts)| {
            let highest = counts.iter().copied().max();
            (Reverse(highest), TreeStep::path_text(&steps(keys)))
        });
        let rest = paths.split_off(paths.len().min(LISTED));
        let others = OtherPaths {
            paths: rest.len(),
            runs: (0..self.found.len())
                .map(|index| rest.iter().map(|(_, counts)| counts[index]).sum())
                .collect(),
        };
        let paths = paths
            .into_iter()
            .map(|(keys, counts)| FoundPath {
                path: steps(&keys),
                policies: counts
                    .into_iter()
                    .map(|count| (count > 0).then(|| share(count)))
                    .collect(),
            })
            .collect();
        (self.found.into_iter().map(share).collect(), paths, others)
    }
}

impl Finder {
    /// The item whose collections are counted one by one.
    fn item(&self) -> Option<ItemId> {
        match self {
            Self::Name(named) => named.item,
            Self::Formula(_) => None,
        }
    }

    /// Sets each find of `at` that this step, or the state after it, is the first to make.
    fn mark(
        &self,
        tree: &Tree,
        snapshot: &Snapshot,
        path: &[StepKey],
        at: &mut [Option<usize>],
    ) -> Result<(), Error> {
        if at[0].is_none() && self.finds(tree, snapshot, path.last())? {
            at[0] = Some(path.len());
        }
        if let Some(item) = self.item() {
            for (held, at) in snapshot.state().collections.iter().zip(&mut at[1..]) {
                if at.is_none() && held.contains(&item) {
                    *at = Some(path.len());
                }
            }
        }
        Ok(())
    }

    fn finds(
        &self,
        tree: &Tree,
        snapshot: &Snapshot,
        step: Option<&StepKey>,
    ) -> Result<bool, Error> {
        match self {
            Self::Name(named) => {
                Ok(named.matches(&tree.model, &tree.rules, step, snapshot.state()))
            }
            Self::Formula(formula) => {
                let env = Env {
                    state: snapshot.state(),
                    item: None,
                    counters: &[],
                };
                let value = formula.eval(&env);
                value
                    .map(|value| value != 0.0)
                    .map_err(|fault| fault.at(&origin()))
            }
        }
    }
}

impl Tree {
    /// Plays every run of every policy once from its start, with the seed and runs of the tree,
    /// and finds the first step of each that the search looks for. The observer is told of the
    /// runs, and can stop them.
    ///
    /// For an item, it also finds for each collection the first step after which that collection
    /// holds it. A run stops when it has all that it can find: the first find, or for an item
    /// one find anywhere and one in each collection.
    ///
    /// A formula is checked on the state at the start, and then on the state after each step.
    pub fn search(&self, search: &Search, observer: impl Observer) -> Result<Found, TreeError> {
        let (finder, searched, notes) = match search {
            Search::Name(name) => {
                let named = self.model.named(&self.rules, name);
                let named = named.map_err(TreeError::Search)?;
                let matched = [
                    (named.node.is_some(), Matched::Node),
                    (named.way, Matched::Way),
                    (named.item.is_some(), Matched::Item),
                ];
                let matched = matched.into_iter().filter(|(found, _)| *found);
                let searched = Searched::Name {
                    name: name.clone(),
                    matched: matched.map(|(_, what)| what).collect(),
                };
                let notes = named.notes.clone();
                (Finder::Name(named), searched, notes)
            }
            Search::Formula(source) => {
                let formula = self.model.condition(source).map_err(TreeError::Search)?;
                let searched = Searched::Formula {
                    formula: source.clone(),
                };
                (Finder::Formula(formula), searched, Vec::new())
            }
        };

        let policies = self.settings.policies.len();
        let runs = self.settings.runs.get();
        let collections = finder
            .item()
            .map_or(0, |_| self.model.collection_names().len());
        let mut tallies: Vec<Tally> = (0..=collections).map(|_| Tally::new(policies)).collect();
        for (index, &policy) in self.settings.policies.iter().enumerate() {
            let mut from = 0;
            while from < runs {
                let count = CHUNK.min(runs - from);
                let mut hits: Vec<Option<Hit>> = (0..count).map(|_| None).collect();
                self.each(&mut hits, &observer, |walker, place, hit| {
                    let run = from + place as u64;
                    let failed = |error| self.model.tree_failed(policy, Failure { run, error });
                    walker
                        .start(policy, self.settings.seed, run)
                        .map_err(failed)?;
                    let mut path: Vec<StepKey> = Vec::new();
                    let mut at = vec![None; collections + 1];
                    loop {
                        finder
                            .mark(self, walker.snapshot(), &path, &mut at)
                            .map_err(failed)?;
                        if at.iter().all(Option::is_some) {
                            break;
                        }
                        match walker.advance().map_err(failed)? {
                            Some(step) => path.push(step),
                            None => break,
                        }
                    }
                    // What a collection holds is found anywhere too.
                    if at[0].is_some() {
                        *hit = Some(Hit { path, at });
                    }
                    Ok(())
                })?;
                for hit in hits.into_iter().flatten() {
                    for (tally, at) in tallies.iter_mut().zip(hit.at) {
                        if let Some(length) = at {
                            tally.add(index, &hit.path[..length]);
                        }
                    }
                }
                from += count;
            }
        }

        let mut tallies = tallies.into_iter();
        let anywhere = tallies.next().expect("one for anywhere");
        let (shares, paths, others) = anywhere.finish(self);
        let held = tallies
            .enumerate()
            .filter(|(_, tally)| tally.found.iter().any(|&runs| runs > 0))
            .map(|(collection, tally)| {
                let (policies, paths, others) = tally.finish(self);
                HeldIn {
                    collection: self.model.collection_name(collection).to_string(),
                    policies,
                    paths,
                    others,
                }
            })
            .collect();
        Ok(Found {
            search: searched,
            notes,
            policies: shares,
            paths,
            others,
            held,
        })
    }

    /// Says whether a search for `name` can count collections. The error says that no item has
    /// the name.
    pub fn check_item(&self, name: &str) -> Result<(), TreeError> {
        known("no item is called", name, self.model.item_names())
    }

    /// The error says that the project has no collection of this name.
    pub fn check_collection(&self, name: &str) -> Result<(), TreeError> {
        known("no collection called", name, self.model.collection_names())
    }
}

fn known<'a>(
    what: &str,
    name: &str,
    all: impl Iterator<Item = &'a str> + Clone,
) -> Result<(), TreeError> {
    if all.clone().any(|one| one == name) {
        return Ok(());
    }
    let hint = suggestion(name, all);
    Err(TreeError::Search(format!("{what} '{name}'{hint}")))
}

/// Where a fault of a search formula is said to be.
fn origin() -> Origin {
    Origin {
        file: "search".into(),
        path: "formula".into(),
        line: 0,
    }
}
