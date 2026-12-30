//! Moments of runs at which every option is tried, for
//! [`Model::options_report`].
//!
//! From each run one open visit to each choice node is picked, each open visit
//! as likely as any other. A visit is open if it offers at least two different
//! options.

use super::random::{Stream, keyed};
use super::run::{Run, pick};
use super::{Action, ChoiceNode, Model, NodeId, Policy, PolicyId, Scores, Snapshot};
use crate::error::Error;

/// What the streams of a choice node that are not for playing are for.
const MOMENT: &str = "options: which visit is tested";
const CONTINUATION: &str = "options: what follows the moment";
const OWN: &str = "options: the choice of a random policy";
const COPY: &str = "options: the copy a random policy takes";

/// The visit picked at one choice node in the current run.
struct Kept {
    node: ChoiceNode,
    /// Open visits so far.
    open: u32,
    /// Decides which of them is kept.
    rolls: Option<Stream>,
    /// The run just before that visit; it stays from earlier runs, to be
    /// written over.
    snapshot: Option<Snapshot>,
}

/// What can be tried at a moment.
pub(crate) struct Tried {
    /// Which visit of the node it is, from 1.
    pub visit: u32,
    /// The policy's own choice, as a position in `options`.
    pub own: usize,
    /// Each available option, in order, with what [`Run::take_at`] is to be
    /// given for it: for an item, the place of the copy that is tried.
    pub options: Vec<(usize, usize)>,
}

/// The moments of one run after another.
pub(crate) struct Moments<'g> {
    model: &'g Model,
    kept: Vec<Kept>,
    /// The position in `kept` of each node that is a choice.
    at: Vec<Option<usize>>,
    /// Where options are tried.
    trial: Run<'g>,
}

impl<'g> Moments<'g> {
    pub fn new(model: &'g Model, policy: Option<PolicyId>, seed: u64) -> Self {
        let kept: Vec<Kept> = model
            .choice_nodes()
            .map(|node| Kept {
                node,
                open: 0,
                rolls: None,
                snapshot: None,
            })
            .collect();
        let mut at = vec![None; model.node_count()];
        for (index, kept) in kept.iter().enumerate() {
            at[kept.node.id.0] = Some(index);
        }
        let mut trial = model.start(policy, seed, 0);
        trial.keep_apart();
        Self {
            model,
            kept,
            at,
            trial,
        }
    }

    /// Plays `run`, which is at its start, to its end, and picks the moments.
    pub fn play(&mut self, run: &mut Run<'g>) -> Result<(), Error> {
        for kept in &mut self.kept {
            kept.open = 0;
            kept.rolls = None;
        }
        while let Some(id) = run.snapshot.position() {
            if let Some(index) = self.at[id.0]
                && run.is_open(id)
            {
                let kept = &mut self.kept[index];
                kept.open += 1;
                let snapshot = &run.snapshot;
                let rolls = kept.rolls.get_or_insert_with(|| {
                    let key = keyed(self.model.nodes[id.0].identity, MOMENT);
                    Stream::new(snapshot.seed, snapshot.run, key, 0)
                });
                // The j-th is kept with chance 1/j, so each is as likely.
                if rolls.next_f64() * f64::from(kept.open) < 1.0 {
                    match &mut kept.snapshot {
                        Some(held) => held.copy_from(snapshot),
                        None => kept.snapshot = Some(snapshot.clone()),
                    }
                }
            }
            run.step()?;
        }
        Ok(())
    }

    /// The moment picked at choice node number `index` in the last run played,
    /// if it had an open visit there.
    pub fn tried(&mut self, index: usize) -> Result<Option<Tried>, Error> {
        let kept = &self.kept[index];
        let Some(moment) = kept.snapshot.as_ref().filter(|_| kept.open > 0) else {
            return Ok(None);
        };
        self.trial.snapshot.copy_from(moment);
        self.trial.tried(kept.node.id).map(Some)
    }

    /// Takes the option at `place` of the moment at choice node `index`, and
    /// lets the policy finish the run, which is returned.
    ///
    /// What follows is the same for every option of the moment, and has nothing
    /// to do with what followed in the run that the moment came from. That run
    /// decided which of its visits was picked: one that goes well has more to
    /// pick from. So its own random numbers would make every average wrong.
    pub fn take(&mut self, index: usize, place: usize) -> Result<&Run<'g>, Error> {
        self.resume(index);
        self.trial.take_at(place)?;
        self.trial.finish()?;
        Ok(&self.trial)
    }

    /// Makes the trial run the moment of choice node `index`, with the random
    /// numbers of its continuation.
    fn resume(&mut self, index: usize) {
        let kept = &self.kept[index];
        let moment = kept.snapshot.as_ref().expect("a moment was picked");
        let identity = self.model.nodes[kept.node.id.0].identity;
        let key = keyed(identity, CONTINUATION);
        let seed = Stream::new(moment.seed, moment.run, key, 0).next_u64();
        let trial = &mut self.trial;
        trial.snapshot.copy_from(moment);
        trial.snapshot.seed = seed;
        trial.records.clear();
        trial.notes.clear();
    }

    /// The snapshot just after the option at `place` was taken, and what of it
    /// an exact solution depends on.
    #[cfg(test)]
    pub fn after(&mut self, index: usize, place: usize) -> Result<(String, Snapshot), Error> {
        self.resume(index);
        self.trial.take_at(place)?;
        let after = &self.trial.snapshot;
        let key = format!("{:?} {:?} {:?}", after.node, after.calls, after.state);
        Ok((key, after.clone()))
    }
}

impl<'g> Run<'g> {
    /// Whether the choice node the run is at offers at least two different
    /// options. It changes nothing of the run. A node that cannot be worked
    /// out is not open: running it will say why.
    fn is_open(&mut self, id: NodeId) -> bool {
        let model = self.model;
        let total = match &model.nodes[id.0].action {
            Action::Choice { conditions, .. } => self.offer_options(id, conditions),
            Action::Pick(choice) => self.offer_items(choice),
            _ => return false,
        };
        total.is_ok_and(|total| total >= 2.0)
    }

    /// What can be tried at the choice node the run is at, and what the policy
    /// would choose there.
    fn tried(&mut self, id: NodeId) -> Result<Tried, Error> {
        let model = self.model;
        let node = &model.nodes[id.0];
        let visit = self.snapshot.visits[id.0] + 1;
        let policy = self.snapshot.policy.expect("a choice was made before");
        let scores = match &model.policies[policy.0] {
            Policy::Random => None,
            Policy::Weighted(scores) => scores[id.0].as_ref(),
        };
        let stream = |purpose| {
            let key = keyed(node.identity, purpose);
            Stream::new(self.snapshot.seed, self.snapshot.run, key, 0)
        };
        let (mut own_roll, mut copy_roll) = (stream(OWN), stream(COPY));
        let (options, own) = match &node.action {
            Action::Choice { conditions, .. } => {
                let total = self.offer_options(id, conditions)?;
                let available = self.weights.iter().enumerate();
                let available = available.filter(|&(_, &weight)| weight != 0.0);
                let options: Vec<(usize, usize)> = available.map(|(i, _)| (i, i)).collect();
                let own = match scores {
                    Some(Scores::Options(scores)) => self.best_option(scores)?,
                    _ => pick(&self.weights, total, own_roll.next_f64()),
                };
                let own = options.iter().position(|option| option.0 == own);
                (options, own)
            }
            Action::Pick(choice) => {
                self.offer_items(choice)?;
                let held = &self.snapshot.state.collections[choice.from];
                let pass = held.len();
                // The item and place of each copy that can be picked.
                let mut copies: Vec<(usize, usize)> = (0..pass)
                    .filter(|&place| self.weights[place] != 0.0)
                    .map(|place| (held[place].0, place))
                    .collect();
                copies.sort_unstable();
                let items: Vec<&[(usize, usize)]> = copies.chunk_by(|a, b| a.0 == b.0).collect();
                let mut options = Vec::with_capacity(items.len() + 1);
                let own = match scores {
                    Some(Scores::Pick {
                        pick: score,
                        pass: passing,
                    }) => {
                        let best = self.best_item(choice, score, passing)?;
                        for copies in &items {
                            let mut highest: Option<(usize, f64)> = None;
                            for &(_, place) in *copies {
                                let found = self.score_item(choice, score, place)?;
                                if highest.is_none_or(|(_, highest)| found > highest) {
                                    highest = Some((place, found));
                                }
                            }
                            let (place, _) = highest.expect("an item has a copy");
                            options.push((copies[0].0, place));
                        }
                        let own = options.iter().position(|option| option.1 == best);
                        Some(own.unwrap_or(options.len()))
                    }
                    // Each copy and passing are as likely as each other: a
                    // copy of each item first, then an item by its copies.
                    _ => {
                        let mut weights = Vec::with_capacity(items.len() + 1);
                        for of_item in &items {
                            let one = (copy_roll.next_f64() * of_item.len() as f64) as usize;
                            options.push((of_item[0].0, of_item[one].1));
                            weights.push(of_item.len() as f64);
                        }
                        weights.push(1.0);
                        let total = (copies.len() + 1) as f64;
                        Some(pick(&weights, total, own_roll.next_f64()))
                    }
                };
                options.push((model.items.len(), pass));
                (options, own)
            }
            _ => unreachable!("moments are of choice nodes"),
        };
        Ok(Tried {
            visit,
            own: own.expect("the policy chooses an available option"),
            options,
        })
    }

    /// Runs the choice node the run is at, taking the option at `place`
    /// whatever the policy would do. Nothing has been rolled for the visit.
    fn take_at(&mut self, place: usize) -> Result<(), Error> {
        let model = self.model;
        let id = self.snapshot.node;
        self.enter(id)?;
        match &model.nodes[id.0].action {
            Action::Choice { options, .. } => self.take(&options[place]),
            Action::Pick(choice) => self.take_pick(choice, place),
            _ => unreachable!("moments are of choice nodes"),
        }
    }
}
