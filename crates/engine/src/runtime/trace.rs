//! One run explained: what every node and reaction did.
//!
//! A traced [`Run`] carries a [`Log`]. It is told of events, reactions, gains,
//! picks and records as they happen; changes of state are found by comparing
//! with the state logged last, so that plain changes cost nothing when a run
//! is not traced.

use std::num::NonZeroU64;

use indexmap::IndexMap;
use serde::{Serialize, Serializer};

use super::run::{Record, Run};
use super::{
    Action, Draw, EXAMPLE, Formula, Granting, Kind, Model, NodeId, Pick, PolicyId, Spot, Ungiven,
};
use crate::error::Error;
use crate::formula::{ItemId, State, Type};

/// One run, step by step.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Trace {
    /// The project's name, if it has one.
    pub project: Option<String>,
    pub policy: Option<String>,
    pub seed: u64,
    /// The run explained. It is below the one asked for if an earlier run of
    /// the same player fails.
    pub run: u64,
    pub campaign: u64,
    /// The collections that hold items as the run begins, without which the
    /// changes to them cannot be followed.
    #[serde(skip_serializing_if = "IndexMap::is_empty", serialize_with = "by_name")]
    pub start: IndexMap<String, Vec<String>>,
    /// The counters of those items, for the collections where some have any.
    #[serde(skip_serializing_if = "IndexMap::is_empty", serialize_with = "by_name")]
    pub start_counters: IndexMap<String, Vec<Counters>>,
    pub steps: Vec<Step>,
    /// The `end` node reached, unless the run failed.
    pub end: Option<String>,
    pub outcome: Option<String>,
    /// Why the run failed. The steps lead up to it.
    #[serde(serialize_with = "message")]
    pub error: Option<Error>,
    /// The items asked for that the run never got. JSON has no `grant` event
    /// then.
    #[serde(skip)]
    pub ungiven: Option<Ungiven>,
}

fn message<S: Serializer>(error: &Option<Error>, serializer: S) -> Result<S::Ok, S::Error> {
    match error {
        Some(error) => serializer.collect_str(error),
        None => serializer.serialize_none(),
    }
}

// `indexmap` is built without its own serde support.
fn by_name<T: Serialize, S: Serializer>(
    map: &IndexMap<String, T>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    serializer.collect_map(map)
}

/// The counters of one copy of an item: each name and value, in order.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Counters(pub Vec<(String, f64)>);

impl Serialize for Counters {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_map(self.0.iter().map(|(name, value)| (name, value)))
    }
}

/// One node run.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Step {
    /// The node, as `graph.node`.
    pub node: String,
    /// What happened, in order.
    pub events: Vec<Entry>,
}

/// One thing that happened.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Entry {
    /// How deeply it is nested in events and reactions.
    pub depth: u32,
    #[serde(flatten)]
    pub what: What,
}

/// The kinds of [`Entry`].
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum What {
    /// Items given for free, as `mcb combos` gives them, before anything else
    /// of the step.
    Grant { items: Vec<String>, to: String },
    /// The outcome of a `chance` node.
    Chance { options: Vec<Odds>, picked: String },
    /// The decision at a `choice` node.
    Choice { options: Vec<Odds>, picked: String },
    /// Items drawn, in order. They follow the first `kept` items of `into`,
    /// which is 0 if it was emptied.
    Draw {
        /// The collection the items were taken out of, unless they are from
        /// all the project's items. Its change follows.
        #[serde(skip_serializing_if = "Option::is_none")]
        from: Option<String>,
        into: String,
        kept: usize,
        items: Vec<String>,
        /// The counters of each of `items`; left out if none has any.
        #[serde(skip_serializing_if = "Vec::is_empty")]
        counters: Vec<Counters>,
    },
    /// An event was raised. What follows at a greater depth happens in it.
    Event { event: String },
    /// An item reacts. What follows at a greater depth is its doing.
    Item { item: String },
    /// An item's ability is used. What follows at a greater depth is its
    /// doing.
    Ability { item: String, ability: String },
    /// A stack of a status reacts.
    Status { status: String },
    /// What a module says about its own work.
    Note { module: String, text: String },
    /// A variable changed.
    Change {
        variable: String,
        from: Value,
        to: Value,
    },
    /// A collection changed.
    Collection {
        collection: String,
        from: Vec<String>,
        to: Vec<String>,
        /// The counters of each of `from`; left out if none has any.
        #[serde(skip_serializing_if = "Vec::is_empty")]
        from_counters: Vec<Counters>,
        /// The same for `to`.
        #[serde(skip_serializing_if = "Vec::is_empty")]
        to_counters: Vec<Counters>,
    },
    /// A counter of the copy at `index` of a collection, counted from 0,
    /// changed.
    Counter {
        collection: String,
        index: usize,
        item: String,
        counter: String,
        from: f64,
        to: f64,
    },
    /// A stack was gained, lasting this many events.
    Gained { status: String, left: u32 },
    /// What is left of a stack changed.
    Counted { status: String, from: u32, to: u32 },
    /// A stack ended.
    Ended { status: String },
    /// A metric was recorded.
    Record {
        metric: String,
        value: Value,
        by: Option<Value>,
    },
}

/// An outcome or option that could be picked.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Odds {
    pub name: String,
    /// The chance of picking it, unless a weighted policy chooses.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub chance: Option<f64>,
    /// Its score under a weighted policy, if it was available.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub score: Option<f64>,
    /// Whether it could be chosen.
    pub available: bool,
}

/// The value of a variable or metric, in its own type.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(untagged)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts", ts(rename = "GroupValue"))]
pub enum Value {
    Number(f64),
    Boolean(bool),
    Text(String),
}

impl Formula {
    /// A result of this formula in its own type.
    pub(crate) fn result(&self, value: f64) -> Value {
        match self.code.ty() {
            Type::Number => Value::Number(value),
            Type::Boolean => Value::Boolean(value != 0.0),
            Type::Text(_) => Value::Text(self.code.text(value).unwrap_or_default().to_string()),
        }
    }
}

/// What has happened since the start of a step.
pub(super) struct Log {
    entries: Vec<Entry>,
    depth: u32,
    /// The state as it has been logged.
    last: State,
}

impl Log {
    fn push(&mut self, what: What) {
        self.entries.push(Entry {
            depth: self.depth,
            what,
        });
    }
}

/// Adding to the log. Each does nothing without one.
impl Run<'_> {
    /// Logs how the state differs from what was logged last.
    #[cold]
    #[inline(never)]
    pub(super) fn log_changes(&mut self) {
        let model = self.model;
        let state = &self.snapshot.state;
        let Some(log) = &mut self.log else { return };
        let variables = model.variables.iter().enumerate();
        for (index, (name, kind)) in variables {
            let (from, to) = (log.last.variables[index], state.variables[index]);
            if from.to_bits() != to.to_bits() {
                let value = |number: f64| match kind {
                    Kind::Number => Value::Number(number),
                    Kind::Boolean => Value::Boolean(number != 0.0),
                    Kind::Text(_) => Value::Text(model.texts[number as usize].clone()),
                };
                log.push(What::Change {
                    variable: name.clone(),
                    from: value(from),
                    to: value(to),
                });
            }
        }
        for (index, name) in model.collections.iter().enumerate() {
            let (from, to) = (&log.last.collections[index], &state.collections[index]);
            if from != to || log.last.counters.get(index) != state.counters.get(index) {
                let what = What::Collection {
                    collection: name.clone(),
                    from: names(model, from),
                    to: names(model, to),
                    from_counters: counters(model, &log.last, index, 0),
                    to_counters: counters(model, state, index, 0),
                };
                log.push(what);
            }
        }
        for (index, stack) in state.stacks.iter().enumerate() {
            let status = || status_name(model, stack.status);
            match log.last.stacks.get(index).copied() {
                None => log.push(What::Gained {
                    status: status(),
                    left: stack.left,
                }),
                Some(before) => {
                    if before.left != stack.left {
                        log.push(What::Counted {
                            status: status(),
                            from: before.left,
                            to: stack.left,
                        });
                    }
                    if stack.ended && !before.ended {
                        log.push(What::Ended { status: status() });
                    }
                }
            }
        }
        log.last.clone_from(state);
    }

    /// Logs an entry, after the changes made before it.
    #[cold]
    #[inline(never)]
    fn log_push(&mut self, what: What) {
        self.log_changes();
        if let Some(log) = &mut self.log {
            log.push(what);
        }
    }

    /// Logs an entry that what follows is nested in, until [`Run::log_leave`].
    #[cold]
    #[inline(never)]
    fn log_enter(&mut self, what: What) {
        self.log_push(what);
        if let Some(log) = &mut self.log {
            log.depth += 1;
        }
    }

    #[cold]
    #[inline(never)]
    pub(super) fn log_leave(&mut self) {
        self.log_changes();
        if let Some(log) = &mut self.log {
            log.depth -= 1;
        }
    }

    #[cold]
    #[inline(never)]
    pub(super) fn log_event(&mut self, event: usize) {
        let (name, _) = self.model.events.get_index(event).expect("its own event");
        let event = name.clone();
        self.log_enter(What::Event { event });
    }

    #[cold]
    #[inline(never)]
    pub(super) fn log_reaction(&mut self, item: Option<ItemId>, status: Option<usize>) {
        let what = match (item, status) {
            (Some(item), _) => What::Item {
                item: self.model.item(item).name().to_string(),
            },
            (None, status) => What::Status {
                status: status_name(self.model, status.expect("an item or status")),
            },
        };
        self.log_enter(what);
    }

    #[cold]
    #[inline(never)]
    pub(super) fn log_ability(&mut self, item: ItemId, ability: usize) {
        let (name, _) = self
            .model
            .abilities
            .get_index(ability)
            .expect("its own ability");
        let what = What::Ability {
            item: self.model.item(item).name().to_string(),
            ability: name.clone(),
        };
        self.log_enter(what);
    }

    /// A counter at `slot` of those of a collection has changed, and all
    /// before it has been logged.
    #[cold]
    #[inline(never)]
    pub(super) fn log_counter(
        &mut self,
        (collection, index): (usize, usize),
        item: ItemId,
        counter: &str,
        slot: usize,
    ) {
        let model = self.model;
        let after = self.snapshot.state.counters[collection][slot];
        let Some(log) = &mut self.log else { return };
        let before = std::mem::replace(&mut log.last.counters[collection][slot], after);
        log.push(What::Counter {
            collection: model.collections[collection].clone(),
            index,
            item: model.item(item).name().to_string(),
            counter: counter.to_string(),
            from: before,
            to: after,
        });
    }

    /// Before ended stacks are removed.
    #[cold]
    #[inline(never)]
    pub(super) fn log_compaction(&mut self) {
        self.log_changes();
        if let Some(log) = &mut self.log {
            log.last.stacks.retain(|stack| !stack.ended);
        }
    }

    /// What a module said, before any change it goes on to make.
    #[cold]
    #[inline(never)]
    pub(super) fn log_notes(&mut self, module: &str, notes: Vec<String>) {
        for text in notes {
            let module = module.to_string();
            self.log_push(What::Note { module, text });
        }
    }

    /// Items just given, which are not logged again as a change.
    #[cold]
    #[inline(never)]
    fn log_grant(&mut self, into: usize, items: &[ItemId]) {
        let model = self.model;
        let state = &self.snapshot.state;
        let Some(log) = &mut self.log else { return };
        log.push(What::Grant {
            items: names(model, items),
            to: model.collections[into].clone(),
        });
        log.last.collections[into].clone_from(&state.collections[into]);
        if state.stride > 0 {
            log.last.counters[into].clone_from(&state.counters[into]);
        }
    }

    #[cold]
    #[inline(never)]
    pub(super) fn log_record(&mut self, record: Record) {
        let metric = &self.model.metrics[record.metric];
        let by = metric.by.as_ref().zip(record.by);
        let what = What::Record {
            metric: metric.name.clone(),
            value: metric.value.result(record.value),
            by: by.map(|(formula, by)| formula.result(by)),
        };
        self.log_push(what);
    }

    /// What a draw added after the `kept` items that `into` held.
    #[cold]
    #[inline(never)]
    pub(super) fn log_draw(&mut self, draw: &Draw, kept: usize) {
        let (model, into) = (self.model, draw.into);
        let state = &self.snapshot.state;
        let held = &state.collections[into];
        let Some(log) = &mut self.log else { return };
        log.push(What::Draw {
            from: draw.from.map(|from| model.collections[from].clone()),
            into: model.collections[into].clone(),
            kept,
            items: names(model, &held[kept..]),
            counters: counters(model, state, into, kept),
        });
        log.last.collections[into].clone_from(held);
        if state.stride > 0 {
            log.last.counters[into].clone_from(&state.counters[into]);
        }
        // What was taken out of the collection drawn from.
        self.log_changes();
    }

    /// An outcome or option rolled from `weights`.
    #[cold]
    #[inline(never)]
    pub(super) fn log_outcome(&mut self, node: NodeId, total: f64, picked: usize) {
        let node = &self.model.nodes[node.0];
        let choice = matches!(node.action, Action::Choice { .. });
        let options = node.options.iter().zip(&self.weights);
        let options = options
            .map(|(name, &weight)| Odds {
                name: name.clone(),
                chance: Some(weight / total),
                score: None,
                available: !choice || weight > 0.0,
            })
            .collect();
        let picked = node.options[picked].clone();
        self.log_push(if choice {
            What::Choice { options, picked }
        } else {
            What::Chance { options, picked }
        });
    }

    /// The names of what a `pick` node offers: its collection, then passing.
    fn offered(&self, choice: &Pick) -> Vec<String> {
        let held = &self.snapshot.state.collections[choice.from];
        let mut offered = names(self.model, held);
        offered.push("pass".to_string());
        offered
    }

    /// A pick rolled from `weights`.
    #[cold]
    #[inline(never)]
    pub(super) fn log_pick(&mut self, choice: &Pick, total: f64, picked: usize) {
        let offered = self.offered(choice);
        let picked = offered[picked].clone();
        let options = offered.into_iter().zip(&self.weights);
        let options = options
            .map(|(name, &weight)| Odds {
                name,
                chance: Some(weight / total),
                score: None,
                available: weight > 0.0,
            })
            .collect();
        self.log_push(What::Choice { options, picked });
    }

    /// An option that a weighted policy chose.
    #[cold]
    #[inline(never)]
    pub(super) fn log_scored(
        &mut self,
        node: NodeId,
        scores: &[Formula],
        picked: usize,
    ) -> Result<(), Error> {
        let names = &self.model.nodes[node.0].options;
        let mut options = Vec::new();
        for (index, (name, formula)) in names.iter().zip(scores).enumerate() {
            let available = self.weights[index] > 0.0;
            options.push(Odds {
                name: name.clone(),
                chance: None,
                score: available.then(|| self.value(formula, None)).transpose()?,
                available,
            });
        }
        let picked = names[picked].clone();
        self.log_push(What::Choice { options, picked });
        Ok(())
    }

    /// A pick that a weighted policy made.
    #[cold]
    #[inline(never)]
    pub(super) fn log_scored_pick(
        &mut self,
        choice: &Pick,
        pick: &Formula,
        pass: &Formula,
        picked: usize,
    ) -> Result<(), Error> {
        let offered = self.offered(choice);
        let picked = offered[picked].clone();
        let held = &self.snapshot.state.collections[choice.from];
        let mut options = Vec::new();
        for (index, name) in offered.into_iter().enumerate() {
            let available = self.weights[index] > 0.0;
            let score = match held.get(index) {
                Some(&item) if available => {
                    self.spot = Spot::At(choice.from, index);
                    Some(self.value(pick, Some(item))?)
                }
                Some(_) => None,
                None => Some(self.value(pass, None)?),
            };
            options.push(Odds {
                name,
                chance: None,
                score,
                available,
            });
        }
        self.log_push(What::Choice { options, picked });
        Ok(())
    }
}

fn names(model: &Model, items: &[ItemId]) -> Vec<String> {
    let names = items
        .iter()
        .map(|&item| model.item(item).name().to_string());
    names.collect()
}

/// The counters of the copies in a collection from place `first` on; none if
/// none of them has any.
fn counters(model: &Model, state: &State, collection: usize, first: usize) -> Vec<Counters> {
    let held = &state.collections[collection];
    let counted = |item: &ItemId| !model.counter_names[item.0].is_empty();
    if !held[first..].iter().any(counted) {
        return Vec::new();
    }
    held.iter()
        .enumerate()
        .skip(first)
        .map(|(place, item)| {
            let names = model.counter_names[item.0].iter().cloned();
            let values = state.counters_at(collection, place).iter().copied();
            Counters(names.zip(values).collect())
        })
        .collect()
}

fn status_name(model: &Model, status: usize) -> String {
    let (name, _) = model.statuses.get_index(status).expect("its own status");
    name.clone()
}

impl Model {
    /// Explains run number `run` of a simulation with this policy, seed and
    /// campaign; see [`Plan`](super::Plan). The earlier runs of the same player
    /// are played first, and if one of them fails it is the one explained.
    pub fn trace(
        &self,
        policy: Option<PolicyId>,
        seed: u64,
        run: u64,
        campaign: NonZeroU64,
    ) -> Trace {
        self.explain(policy, seed, run, campaign, None)
    }

    /// Explains run number `run`, of a new player, that is given these items as
    /// [`Model::combos_report`] gives them: when it begins, or before the first
    /// visit to the node of `combos` at which there is room. Room is needed for
    /// as many as are given, and at a node for two at least. The error says why
    /// the items cannot be given at all.
    pub fn trace_granting(
        &self,
        policy: Option<PolicyId>,
        seed: u64,
        run: u64,
        items: &[String],
    ) -> Result<Trace, String> {
        let Some(granting) = &self.combos else {
            return Err(format!(
                "to give items, the project needs a `combos` block in project.yaml, such as:\n\
                 {EXAMPLE}"
            ));
        };
        let mut given = Vec::with_capacity(items.len());
        for name in items {
            let found = self.items.iter().position(|item| item.name == *name);
            let found = found.ok_or_else(|| format!("no item called '{name}'"))?;
            given.push(ItemId(found));
        }
        // In the order of the items file, as `combos` gives them.
        given.sort_unstable_by_key(|item| item.0);
        let campaign = NonZeroU64::MIN;
        Ok(self.explain(policy, seed, run, campaign, Some((granting, given))))
    }

    fn explain(
        &self,
        policy: Option<PolicyId>,
        seed: u64,
        run: u64,
        campaign: NonZeroU64,
        mut grant: Option<(&Granting, Vec<ItemId>)>,
    ) -> Trace {
        let first = run - run % campaign;
        let mut traced = self.start(policy, seed, first);
        for number in first..run {
            if traced.finish().is_err() {
                return self.explain(policy, seed, number, campaign, grant);
            }
            traced.carry_on(seed, number + 1);
        }
        traced.log = Some(Box::new(Log {
            entries: Vec::new(),
            depth: 0,
            last: traced.snapshot.state.clone(),
        }));
        let state = &traced.snapshot.state;
        let start_counters = self
            .collections
            .iter()
            .enumerate()
            .map(|(index, name)| (name.clone(), counters(self, state, index, 0)))
            .filter(|(_, counters)| !counters.is_empty())
            .collect();
        let held = state.collections.iter();
        let start = self
            .collections
            .iter()
            .zip(held)
            .filter(|(_, held)| !held.is_empty())
            .map(|(name, held)| (name.clone(), names(self, held)))
            .collect();
        let mut steps = Vec::new();
        let mut error = None;
        while let Some(node) = traced.snapshot.position() {
            if let Some((granting, items)) = &grant {
                // At a node, as for `combos`: one item only where two fit.
                let room = match granting.at {
                    Some(_) => items.len().max(2),
                    None => items.len(),
                };
                if traced.is_due(granting, room) {
                    traced.give(granting.into, items);
                    traced.log_grant(granting.into, items);
                    grant = None;
                }
            }
            let done = traced.step();
            traced.log_changes();
            let log = traced.log.as_mut().expect("set above");
            log.depth = 0;
            let (graph, name) = self.name(node);
            steps.push(Step {
                node: format!("{graph}.{name}"),
                events: std::mem::take(&mut log.entries),
            });
            if let Err(failed) = done {
                error = Some(failed);
                break;
            }
        }
        // A metric that fails at the end leaves the run finished.
        let end = traced.snapshot.end().filter(|_| error.is_none());
        Trace {
            project: self.name.clone(),
            policy: policy.map(|policy| self.policy_name(policy).to_string()),
            seed,
            run,
            campaign: campaign.get(),
            start,
            start_counters,
            steps,
            end: end.map(|end| self.name(end).1.to_string()),
            outcome: end.and_then(|end| self.outcome(end)).map(str::to_string),
            error,
            ungiven: grant.map(|(granting, items)| Ungiven {
                items: names(self, &items),
                into: self.collections[granting.into].clone(),
                at: granting.at.map(|at| {
                    let (graph, node) = self.name(at);
                    format!("{graph}.{node}")
                }),
            }),
        }
    }
}
