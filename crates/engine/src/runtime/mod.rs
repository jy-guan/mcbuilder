//! Runs a project: one run at a time, many on several threads, or every possible run at once.
//!
//! The engine builds a [`Model`] once from a valid project, and then only reads it. A [`Run`] goes
//! through it node by node, and you can save and resume its [`Snapshot`]. Results depend only on
//! the project, the seed and the run number. [`Model::solve`] follows every outcome instead of a
//! random pick, so it gives the exact chance of each end. It works for projects with few enough
//! states. [`Model::trace`] explains a single run.
//!
//! Events run the reactions of items and statuses at once. Rust [modules](crate::module) add
//! effects, weigh the outcomes of chance nodes and decide how stacks end. At a `choice` node the
//! policy of the run decides.

mod build;
mod choices;
mod events;
mod grants;
mod moments;
mod random;
mod run;
mod simulate;
mod solve;
mod spread;
mod trace;
mod trail;

use std::fmt;
use std::sync::Arc;

use indexmap::{IndexMap, IndexSet};

pub use self::grants::Ungiven;
pub(crate) use self::grants::{EXAMPLE, Granting, Grants, screening_seed};
pub(crate) use self::moments::{Moments, Tried};
pub(crate) use self::random::Dice;
pub use self::run::{Record, Run, Snapshot};
pub(crate) use self::run::{env, problem};
pub(crate) use self::simulate::Halt;
pub use self::simulate::{Failure, Observer, Plan, SimulateError};
pub use self::solve::{End, Solution, Unsolved};
pub(crate) use self::spread::{Expansion, Position, Spread};
pub use self::trace::{Counters, Entry, Odds, Step, Trace, Value, What};
pub(crate) use self::trail::{NO_WAY, Named, Rules, StepKey, Walker, Way};
use crate::formula::{Compiled, CompiledCall, Compiler, Expected, ItemId, Registry, Scope, State};
use crate::project::{Origin, Project, Scalar};

/// A node of a [`Model`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct NodeId(pub(crate) usize);

/// A policy of a [`Model`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct PolicyId(usize);

/// A project ready to run: names are resolved and formulas compiled. It can be
/// shared between threads.
pub struct Model {
    /// The project's display name.
    pub(crate) name: Option<String>,
    /// What a formula compiled after the load needs.
    source: Box<(Project, Registry)>,
    /// The nodes of all graphs.
    nodes: Vec<Node>,
    /// The first node of the start graph.
    entry: NodeId,
    /// The `choice` nodes, in the order of the files.
    choices: Vec<NodeId>,
    /// How many different notes a run can make of its choices. See [`ChoiceNode`].
    notes: usize,
    /// The state every run starts in.
    start: State,
    /// Each variable's type, in the order of [`State::variables`].
    variables: IndexMap<String, Kind>,
    /// The text each number stands for.
    texts: Vec<String>,
    /// Steps per run.
    limit: u32,
    /// The deepest that events may be nested.
    event_depth: u32,
    /// Every item, in the order of [`ItemId`].
    items: Vec<Item>,
    /// The counters of a new copy of each item, as in [`State::counters`].
    new_counters: Vec<Vec<f64>>,
    /// The names of each item's counters, in order.
    counter_names: Vec<Vec<String>>,
    /// Each ability name, with what each item does under it.
    abilities: IndexMap<String, Vec<Option<Ability>>>,
    /// Each collection's name, in the order of [`State::collections`].
    collections: IndexSet<String>,
    /// The most each collection holds, if limited.
    capacities: Vec<Option<u32>>,
    /// The collections whose items react to events.
    active: Vec<usize>,
    events: IndexMap<String, Event>,
    statuses: IndexMap<String, Status>,
    policies: IndexMap<String, Policy>,
    /// In file order.
    pub(crate) metrics: Vec<Metric>,
    /// The metrics recorded at `run_end`.
    pub(crate) end_metrics: Vec<usize>,
    /// Whether each variable keeps its value through a campaign.
    lasting_variables: Vec<bool>,
    /// The same for collections.
    lasting_collections: Vec<bool>,
    pub(crate) signals: Option<Signals>,
    pub(crate) combos: Option<Granting>,
}

/// The `signals` of `project.yaml`, resolved.
#[derive(Debug)]
pub(crate) struct Signals {
    /// Its position among the outcomes of the start graph, and its name. The order is that of first
    /// appearance, with the ends without an outcome.
    pub win: Option<(usize, String)>,
    /// A position among the metrics, as are `margin` and `power`.
    pub progress: Option<usize>,
    pub margin: Option<usize>,
    pub near: Option<f64>,
    pub power: Option<usize>,
}

/// A recorded value, ready to work out.
pub(crate) struct Metric {
    pub(crate) name: String,
    /// The event it is recorded at, or `run_end`.
    pub(crate) at: String,
    pub(crate) value: Formula,
    pub(crate) by: Option<Formula>,
}

/// How a policy chooses.
enum Policy {
    Random,
    /// The scores at each node, in the order of [`NodeId`]. `None` where there is no choice.
    Weighted(Vec<Option<Scores>>),
}

/// The scores of one choice node.
enum Scores {
    /// In the order of the options.
    Options(Vec<Formula>),
    Pick {
        pick: Formula,
        pass: Formula,
    },
}

/// An item as a [module](crate::module) sees it.
#[derive(Debug, Clone, PartialEq)]
pub struct Item {
    name: String,
    tags: Vec<String>,
    attrs: IndexMap<String, Scalar>,
}

impl Item {
    /// Its name.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Its tags.
    pub fn tags(&self) -> &[String] {
        &self.tags
    }

    /// The value of an attribute, if it has that one.
    pub fn attr(&self, name: &str) -> Option<&Scalar> {
        self.attrs.get(name)
    }

    /// Every attribute, in file order.
    pub fn attrs(&self) -> impl Iterator<Item = (&str, &Scalar)> {
        self.attrs
            .iter()
            .map(|(name, value)| (name.as_str(), value))
    }
}

/// What reacts to an event, worked out in advance.
#[derive(Default)]
struct Event {
    /// The reactions of each item. It is empty if no item reacts.
    items: Vec<Vec<Reaction>>,
    /// The reactions of each status. It is empty if no status reacts.
    statuses: Vec<Vec<Reaction>>,
    /// The metrics recorded after the reactions.
    metrics: Vec<usize>,
}

/// What an item does when used.
struct Ability {
    condition: Option<Formula>,
    effects: Vec<Effect>,
}

/// One modifier.
struct Reaction {
    condition: Option<Formula>,
    effects: Vec<Effect>,
}

struct Status {
    /// The event its stacks count.
    expires: usize,
    /// How many of them a new stack lasts.
    after: Formula,
    stacking: CompiledCall,
}

/// How to read a variable's number.
enum Kind {
    Number,
    Boolean,
    /// With the numbers of the texts it allows.
    Text(Vec<u32>),
}

struct Node {
    graph: String,
    name: String,
    origin: Origin,
    /// Keys the node's random streams. It does not depend on the node's
    /// position, unlike its [`NodeId`].
    identity: u64,
    action: Action,
    /// The names of its outcomes or options, in order.
    options: Vec<String>,
    /// Where the notes of a `choice` node begin.
    notes: usize,
}

/// A `choice` node, and how a run notes what happened there.
///
/// Its options are those that the file names. For a `pick` node, they are every item and then a
/// pass. A note is a number from `base` up. `base + i` says that option `i` was available at a
/// visit. `base + width + i` says that the policy took it. `base + 2 * width` says that the visit
/// was open, with at least two different options.
///
/// A pass is always available, and gets no note as such.
pub(crate) struct ChoiceNode {
    pub id: NodeId,
    pub base: usize,
    /// The number of options.
    pub width: usize,
    /// Whether it picks an item.
    pub pick: bool,
}

/// What a node does.
enum Action {
    Effect {
        effects: Vec<Effect>,
        next: NodeId,
    },
    Check {
        cases: Vec<(Formula, NodeId)>,
        otherwise: NodeId,
    },
    Chance {
        weights: Vec<Formula>,
        outcomes: Vec<Outcome>,
    },
    /// A `chance` node whose module weighs the outcomes.
    Module(Box<ModuleChance>),
    Choice {
        /// Whether each option is available. `None` means always.
        conditions: Vec<Option<Formula>>,
        options: Vec<Outcome>,
    },
    Pick(Box<Pick>),
    Draw(Draw),
    Call {
        entry: NodeId,
        next: Return,
    },
    End {
        outcome: Option<EndOutcome>,
        effects: Vec<Effect>,
    },
}

/// A compiled formula and where it was written.
pub(crate) struct Formula {
    pub(crate) code: Compiled,
    pub(crate) origin: Origin,
}

enum Effect {
    Change(Change),
    /// `set` or `add` on a counter of the item.
    Count(Box<Count>),
    Emit {
        event: usize,
        origin: Origin,
    },
    Gain {
        status: usize,
    },
    Module(Box<CompiledCall>),
    /// Moves the picked item. Only among the effects of a `pick` node and of
    /// abilities.
    Move {
        to: usize,
        origin: Origin,
    },
    /// Moves every item of a collection. Never among a modifier's effects.
    MoveAll {
        from: usize,
        to: usize,
        /// Which items move. Without it, all of them.
        condition: Option<Box<Formula>>,
        origin: Origin,
    },
    /// Runs an ability of the picked item, by its position among
    /// [`Model::abilities`]. Only among the effects of a `pick` node.
    Use {
        ability: usize,
    },
}

/// `set` or `add` on a counter.
struct Count {
    name: String,
    /// Where each item keeps the counter, if it has it.
    slots: Arc<[Option<usize>]>,
    add: bool,
    value: Formula,
    origin: Origin,
}

/// Which copy `item` means during a run, which is where its counters are. It stays beside the run,
/// so that projects without counters pay little for it.
#[derive(Clone, Copy)]
enum Spot {
    /// In none of the collections: a copy not yet drawn.
    New,
    /// At this place in this collection.
    At(usize, usize),
    /// Wherever the picked copy has got to.
    Picked,
}

/// `set` or `add`.
struct Change {
    variable: usize,
    add: bool,
    value: Formula,
}

/// A `chance` node that draws items.
struct Draw {
    /// Without one, every item of the project.
    from: Option<usize>,
    count: u32,
    into: usize,
    exclude: Vec<usize>,
    /// Without one, every item weighs 1.
    weight: Option<Formula>,
    /// Without one, `into` is always emptied first.
    keep: Option<Box<Formula>>,
    next: NodeId,
}

/// What follows an outcome or option.
struct Outcome {
    effects: Vec<Effect>,
    next: NodeId,
}

struct ModuleChance {
    rule: CompiledCall,
    /// The outcomes' names, in their order.
    names: IndexSet<String>,
    outcomes: Vec<Outcome>,
}

/// A choice of an item from a collection, or of a pass.
struct Pick {
    from: usize,
    condition: Option<Formula>,
    /// The ability its effects use, which limits what is offered.
    uses: Option<usize>,
    effects: Vec<Effect>,
    next: NodeId,
    pass: NodeId,
}

/// Where a `call` node goes on return.
enum Return {
    One(NodeId),
    /// By the position of the outcome among those of the called graph.
    ByOutcome(Vec<NodeId>),
}

/// The outcome of an `end` node.
struct EndOutcome {
    name: String,
    /// Its position among the outcomes of its graph.
    index: usize,
}

impl Model {
    /// Compiles a formula that is true or false, with no `item`. It reads the state as a formula
    /// of the project does, and each text has the number that it has in the model. The error is
    /// the message that the load would give.
    pub fn condition(&self, source: &str) -> Result<Compiled, String> {
        let (project, registry) = &*self.source;
        let mut compiler = Compiler::seeded(project, registry, &self.texts);
        let compiled = compiler.compile(source, Scope::NoItem, &Expected::Boolean);
        compiled.map_err(|errors| errors.join("; "))
    }

    /// The graph and name of a node.
    pub fn name(&self, node: NodeId) -> (&str, &str) {
        let node = &self.nodes[node.0];
        (&node.graph, &node.name)
    }

    /// The outcome of an `end` node, if it has one.
    pub fn outcome(&self, node: NodeId) -> Option<&str> {
        match &self.nodes[node.0].action {
            Action::End { outcome, .. } => outcome.as_ref().map(|end| end.name.as_str()),
            _ => None,
        }
    }

    /// The metrics' names, in file order, which is how a [`Record`] refers to
    /// them.
    pub fn metrics(&self) -> impl Iterator<Item = &str> {
        self.metrics.iter().map(|metric| metric.name.as_str())
    }

    /// The name of a policy of this model.
    pub(crate) fn policy_name(&self, policy: PolicyId) -> &str {
        let (name, _) = self.policies.get_index(policy.0).expect("its own policy");
        name
    }

    /// The `end` nodes of the start graph, in file order.
    pub(crate) fn ends(&self) -> impl Iterator<Item = NodeId> {
        let graph = &self.nodes[self.entry.0].graph;
        let ends = move |(_, node): &(usize, &Node)| {
            node.graph == *graph && matches!(node.action, Action::End { .. })
        };
        self.nodes
            .iter()
            .enumerate()
            .filter(ends)
            .map(|(id, _)| NodeId(id))
    }

    /// The variables' names, in the order of [`State::variables`].
    pub(crate) fn variable_names(&self) -> impl Iterator<Item = &str> {
        self.variables.keys().map(String::as_str)
    }

    /// The statuses' names, in the order that a stack's `status` counts them.
    pub(crate) fn status_names(&self) -> impl Iterator<Item = &str> {
        self.statuses.keys().map(String::as_str)
    }

    /// The text that a number stands for.
    pub(crate) fn text(&self, number: f64) -> &str {
        &self.texts[number as usize]
    }

    pub(crate) fn collection_name(&self, index: usize) -> &str {
        &self.collections[index]
    }

    /// The names of the collections, in the order of the project.
    pub(crate) fn collection_names(&self) -> impl ExactSizeIterator<Item = &str> + Clone {
        self.collections.iter().map(String::as_str)
    }

    pub(crate) fn item_names(&self) -> impl Iterator<Item = &str> + Clone {
        self.items.iter().map(|item| item.name.as_str())
    }

    pub(crate) fn item_count(&self) -> usize {
        self.items.len()
    }

    pub(crate) fn node_count(&self) -> usize {
        self.nodes.len()
    }

    /// The `choice` nodes, in the order of the files.
    pub(crate) fn choice_nodes(&self) -> impl Iterator<Item = ChoiceNode> {
        self.choices.iter().map(|&id| self.choice_node(id))
    }

    fn choice_node(&self, id: NodeId) -> ChoiceNode {
        let node = &self.nodes[id.0];
        let (width, pick) = match &node.action {
            Action::Pick(_) => (self.items.len() + 1, true),
            _ => (node.options.len(), false),
        };
        ChoiceNode {
            id,
            base: node.notes,
            width,
            pick,
        }
    }

    /// The number of different notes. See [`ChoiceNode`].
    pub(crate) fn note_count(&self) -> usize {
        self.notes
    }

    /// How often each node has run.
    pub(crate) fn visits(&self, snapshot: &Snapshot, node: NodeId) -> u32 {
        snapshot.visits[node.0]
    }

    /// The name of option `index` of a choice node. `None` for a pass.
    pub(crate) fn option_name(&self, choice: &ChoiceNode, index: usize) -> Option<&str> {
        if !choice.pick {
            Some(&self.nodes[choice.id.0].options[index])
        } else {
            self.items.get(index).map(|item| item.name.as_str())
        }
    }

    /// The value of a variable in a state, or `None` if there is no such
    /// variable.
    pub fn variable(&self, state: &State, name: &str) -> Option<Scalar> {
        let (index, _, kind) = self.variables.get_full(name)?;
        let value = state.variables[index];
        Some(match kind {
            Kind::Number => Scalar::Number(value),
            Kind::Boolean => Scalar::Boolean(value != 0.0),
            Kind::Text(_) => Scalar::Text(self.texts.get(value as usize)?.clone()),
        })
    }

    /// The names of the items in a collection, in order, or `None` if there is
    /// no such collection.
    pub fn items<'a>(
        &'a self,
        state: &'a State,
        collection: &str,
    ) -> Option<impl Iterator<Item = &'a str> + use<'a>> {
        Some(self.held(state, collection)?.map(Item::name))
    }

    /// What is left of each stack of a status, oldest first, or `None` if there
    /// is no such status.
    pub fn stacks<'a>(
        &self,
        state: &'a State,
        status: &str,
    ) -> Option<impl Iterator<Item = u32> + use<'a>> {
        let status = self.statuses.get_index_of(status)?;
        let held = state.stacks.iter();
        let held = held.filter(move |stack| stack.status == status && !stack.ended);
        Some(held.map(|stack| stack.left))
    }

    /// The counters of each copy in a collection, in order, each as its names
    /// and values, or `None` if there is no such collection.
    pub fn counters<'a>(
        &'a self,
        state: &'a State,
        collection: &str,
    ) -> Option<impl Iterator<Item = Vec<(&'a str, f64)>> + use<'a>> {
        let index = self.collections.get_index_of(collection)?;
        let held = state.collections[index].iter().enumerate();
        Some(held.map(move |(place, item)| {
            let names = self.counter_names[item.0].iter().map(String::as_str);
            let values = state.counters_at(index, place).iter().copied();
            names.zip(values).collect()
        }))
    }

    /// The policy called `name`, if there is one.
    pub fn policy(&self, name: &str) -> Option<PolicyId> {
        self.policies.get_index_of(name).map(PolicyId)
    }

    /// The names of the policies, in file order.
    pub fn policies(&self) -> impl Iterator<Item = &str> {
        self.policies.keys().map(String::as_str)
    }

    /// The policies called `names`, or all of them if there are no names. A
    /// project without any has one, which is no policy. The error says which
    /// name is unknown.
    pub fn choose_policies(&self, names: &[String]) -> Result<Vec<Option<PolicyId>>, String> {
        let known: Vec<&str> = self.policies().collect();
        if names.is_empty() {
            let all: Vec<_> = known.iter().map(|name| self.policy(name)).collect();
            return Ok(if all.is_empty() { vec![None] } else { all });
        }
        let find = |name: &String| {
            let unknown = || {
                if known.is_empty() {
                    format!("no policy called '{name}': the project has none")
                } else {
                    let known = known.join(", ");
                    format!("no policy called '{name}'; the project has: {known}")
                }
            };
            self.policy(name).map(Some).ok_or_else(unknown)
        };
        names.iter().map(find).collect()
    }

    pub(crate) fn item(&self, item: ItemId) -> &Item {
        &self.items[item.0]
    }

    /// The items in a collection.
    pub(crate) fn held<'a>(
        &'a self,
        state: &'a State,
        collection: &str,
    ) -> Option<impl Iterator<Item = &'a Item> + use<'a>> {
        let index = self.collections.get_index_of(collection)?;
        let ids = state.collections[index].iter();
        Some(ids.map(|&item| self.item(item)))
    }
}

impl fmt::Debug for Model {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Model")
            .field("nodes", &self.nodes.len())
            .finish_non_exhaustive()
    }
}
