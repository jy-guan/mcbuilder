//! Items given to runs for free, to see what they add together, for
//! [`Model::combos_report`] and [`Model::trace_granting`].
//!
//! A run gets the items at its start, or before the first visit to a node where the collection has
//! room for them. Runs with different items keep the seed and number of the run without any, so
//! they share their random numbers. That is right here, but not for a moment picked from a run,
//! which depends on what followed. Here the time of the gift is the first time that a condition is
//! true, and it knows nothing of what comes after.

use super::random::{Stream, keyed};
use super::run::Run;
use super::{Model, NodeId, PolicyId, Snapshot};
use crate::error::Error;
use crate::formula::ItemId;

/// The smallest `combos` block, to show to a project without one.
pub(crate) const EXAMPLE: &str =
    "combos:\n  into: owned   # the collection that receives the items";

/// The value that makes the seed of the screen.
const SCREENING: &str = "combos: screening";

/// The `combos` of `project.yaml`, resolved.
#[derive(Debug)]
pub(crate) struct Granting {
    /// The collection that receives the items.
    pub into: usize,
    /// The node before which the run gets them. `None` means at the start of a run.
    pub at: Option<NodeId>,
    /// The items that are tried, in file order.
    pub items: Vec<ItemId>,
    /// What is compared, unless another is asked for.
    pub measure: String,
}

/// Items that a traced run never got.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ungiven {
    pub items: Vec<String>,
    /// The collection they were for.
    pub into: String,
    /// The node before which the run was to get them, as `graph.node`. `None` if at the start of
    /// the run.
    pub at: Option<String>,
}

/// The seed of the screen, made from the requested seed, so that the later measured runs are
/// different ones.
pub(crate) fn screening_seed(seed: u64) -> u64 {
    Stream::new(seed, 0, keyed(0, SCREENING), 0).next_u64()
}

impl Run<'_> {
    /// Whether items are to be given now, before the run goes on: it is where
    /// they are given, and `room` more fit.
    pub(super) fn is_due(&self, granting: &Granting, room: usize) -> bool {
        let snapshot = &self.snapshot;
        let there = match granting.at {
            Some(node) => snapshot.position() == Some(node),
            None => snapshot.steps == 0,
        };
        let held = snapshot.state.collections[granting.into].len();
        let capacity = self.model.capacities[granting.into];
        there && capacity.is_none_or(|capacity| held + room <= capacity as usize)
    }

    /// Adds new copies of `items` to a collection, without any event.
    pub(crate) fn give(&mut self, into: usize, items: &[ItemId]) {
        let model = self.model;
        for &item in items {
            let counters = &model.new_counters[item.0];
            self.snapshot.state.push(into, item, counters);
        }
    }
}

/// The runs that one thread plays with and without items.
pub(crate) struct Grants<'g> {
    granting: &'g Granting,
    /// The run without items, just before they are given to the others.
    kept: Snapshot,
    /// Where items are given.
    trial: Run<'g>,
    /// What the collection held when last looked at.
    seen: Vec<ItemId>,
}

impl<'g> Grants<'g> {
    pub fn new(
        model: &'g Model,
        granting: &'g Granting,
        policy: Option<PolicyId>,
        seed: u64,
    ) -> Self {
        let mut trial = model.start(policy, seed, 0);
        trial.keep_apart();
        let mut kept = model.start(policy, seed, 0);
        kept.keep_apart();
        Self {
            granting,
            kept: kept.into_snapshot(),
            trial,
            seen: Vec::new(),
        }
    }

    /// Plays `run`, which is at its start and is given nothing, to its end, and
    /// keeps it as it was where items are given. Returns whether it got there.
    ///
    /// With `watch`, `changed` is told what the collection holds as the run
    /// begins, and after each step that changed it.
    pub fn play(
        &mut self,
        run: &mut Run<'g>,
        watch: bool,
        mut changed: impl FnMut(&[ItemId]),
    ) -> Result<bool, Error> {
        let into = self.granting.into;
        let mut reached = false;
        let mut first = true;
        loop {
            if watch {
                let held = &run.snapshot.state.collections[into];
                if first || *held != self.seen {
                    self.seen.clone_from(held);
                    changed(held);
                    first = false;
                }
            }
            // Room for two, also for the runs that are given one.
            if !reached && run.is_due(self.granting, 2) {
                self.kept.copy_from(&run.snapshot);
                reached = true;
            }
            if !run.step()? {
                return Ok(reached);
            }
        }
    }

    /// Plays the run last kept again, given `items`, to its end.
    pub fn given(&mut self, items: &[ItemId]) -> Result<&Run<'g>, Error> {
        let trial = &mut self.trial;
        trial.snapshot.copy_from(&self.kept);
        trial.records.clear();
        trial.notes.clear();
        trial.give(self.granting.into, items);
        trial.finish()?;
        Ok(&self.trial)
    }
}
