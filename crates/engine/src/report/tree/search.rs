//! A search of every run for the first step that has a name, or after which a formula is true.

use std::cmp::Reverse;
use std::collections::HashMap;

use serde::Serialize;

use super::{Chance, Tree, TreeError, TreeStep};
use crate::error::Error;
use crate::formula::{Compiled, Env};
use crate::project::Origin;
use crate::runtime::{Failure, Named, Observer, Snapshot, StepKey};

/// The most paths that are listed.
const LISTED: usize = 20;

/// About as many runs as are searched before their paths are counted.
const CHUNK: u64 = 8192;

/// What to search the runs for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Search {
    /// A node, outcome, option or item. With `within`, it is an item, and only a collection of
    /// that name counts.
    Name {
        name: String,
        within: Option<String>,
    },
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
    Name {
        name: String,
        /// The collection that had to hold the item.
        #[serde(rename = "in", skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts", ts(optional))]
        within: Option<String>,
        matched: Vec<Matched>,
    },
    Formula {
        formula: String,
    },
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

impl Finder {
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
    /// and finds the first step of each that the search looks for. A run stops there. The
    /// observer is told of the runs, and can stop them.
    ///
    /// A formula is checked on the state at the start, and then on the state after each step.
    pub fn search(&self, search: &Search, observer: impl Observer) -> Result<Found, TreeError> {
        let (finder, searched, notes) = match search {
            Search::Name { name, within } => {
                let named = self.model.named(&self.rules, name, within.as_deref());
                let named = named.map_err(TreeError::Search)?;
                let matched = [
                    (named.node.is_some(), Matched::Node),
                    (named.way, Matched::Way),
                    (named.item.is_some(), Matched::Item),
                ];
                let matched = matched.into_iter().filter(|(found, _)| *found);
                let searched = Searched::Name {
                    name: name.clone(),
                    within: within.clone(),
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
        let mut paths: HashMap<Vec<StepKey>, Vec<u64>> = HashMap::new();
        let mut found = vec![0u64; policies];
        for (index, &policy) in self.settings.policies.iter().enumerate() {
            let mut from = 0;
            while from < runs {
                let count = CHUNK.min(runs - from);
                let mut hits: Vec<Option<Vec<StepKey>>> = (0..count).map(|_| None).collect();
                self.each(&mut hits, &observer, |walker, place, hit| {
                    let run = from + place as u64;
                    let failed = |error| self.model.tree_failed(policy, Failure { run, error });
                    walker
                        .start(policy, self.settings.seed, run)
                        .map_err(failed)?;
                    let mut path: Vec<StepKey> = Vec::new();
                    loop {
                        let here = finder.finds(self, walker.snapshot(), path.last());
                        if here.map_err(failed)? {
                            *hit = Some(path);
                            return Ok(());
                        }
                        match walker.advance().map_err(failed)? {
                            Some(step) => path.push(step),
                            None => return Ok(()),
                        }
                    }
                })?;
                for path in hits.into_iter().flatten() {
                    found[index] += 1;
                    paths.entry(path).or_insert_with(|| vec![0; policies])[index] += 1;
                }
                from += count;
            }
        }

        let share = |count: u64| Chance::of(count, runs).expect("a tree has runs");
        let mut paths: Vec<(Vec<StepKey>, Vec<u64>)> = paths.into_iter().collect();
        let steps =
            |keys: &[StepKey]| -> Vec<TreeStep> { keys.iter().map(|key| self.step(key)).collect() };
        paths.sort_by_cached_key(|(keys, counts)| {
            let highest = counts.iter().copied().max();
            (Reverse(highest), TreeStep::path_text(&steps(keys)))
        });
        let rest = paths.split_off(paths.len().min(LISTED));
        let others = OtherPaths {
            paths: rest.len(),
            runs: (0..policies)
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
        Ok(Found {
            search: searched,
            notes,
            policies: found.into_iter().map(share).collect(),
            paths,
            others,
        })
    }
}

/// Where a fault of a search formula is said to be.
fn origin() -> Origin {
    Origin {
        file: "search".into(),
        path: "formula".into(),
        line: 0,
    }
}
