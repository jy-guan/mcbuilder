//! The typed form of a project. See `docs/FORMAT.md` for what each part means.
//!
//! Maps keep file order. A [`Project`] obtained from
//! [`Loaded::into_project`](crate::Loaded::into_project) has passed validation:
//! every name in it resolves, every formula is well typed and no `Invalid`
//! variant appears.

use std::sync::Arc;

use indexmap::IndexMap;

/// Where something was written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Origin {
    /// File path relative to the project folder.
    pub file: Arc<str>,
    /// Field path inside the file.
    pub path: String,
    /// 1-based line, or 0 if unknown.
    pub line: u32,
}

/// The use of a name, resolved during validation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ref {
    /// The name used.
    pub name: String,
    /// Where it was used.
    pub origin: Origin,
}

/// An unparsed formula: any YAML string where a formula is allowed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Formula {
    /// The text as written, without YAML quotes.
    pub source: String,
    /// Where it was written, for later error reports.
    pub origin: Origin,
}

/// A place where a formula is allowed.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    /// A plain YAML number.
    Number(f64),
    /// A plain YAML boolean.
    Boolean(bool),
    /// A YAML string.
    Formula(Formula),
}

/// A fixed value: a variable's start or an item attribute.
#[derive(Debug, Clone, PartialEq)]
pub enum Scalar {
    /// A number.
    Number(f64),
    /// A boolean.
    Boolean(bool),
    /// A text, not a formula.
    Text(String),
}

/// A whole project.
#[derive(Debug, Default, Clone)]
pub struct Project {
    /// Optional display name.
    pub name: Option<String>,
    /// The graph where a run begins.
    pub start: Option<Ref>,
    /// Declared events, without the built-in `run_end`.
    pub events: Vec<String>,
    /// Bounds on a run.
    pub limits: Limits,
    /// The included files, by kind.
    pub files: Files,
    /// State variables.
    pub variables: IndexMap<String, Variable>,
    /// Item collections.
    pub collections: IndexMap<String, Collection>,
    /// Lookup tables.
    pub tables: IndexMap<String, Table>,
    /// Items.
    pub items: IndexMap<String, Item>,
    /// Statuses.
    pub statuses: IndexMap<String, Status>,
    /// Graphs by id. A graph without a usable id (only possible in a project
    /// with errors) is stored under its file path.
    pub graphs: IndexMap<String, Graph>,
    /// Policies.
    pub policies: IndexMap<String, Policy>,
    /// Metrics.
    pub metrics: IndexMap<String, Metric>,
    /// Which outcome and metrics show how close and how varied the results are.
    pub signals: Option<Signals>,
    /// Which items are tried in pairs.
    pub combos: Option<Combos>,
}

/// The `combos` of `project.yaml`.
#[derive(Debug, Clone)]
pub struct Combos {
    /// Where the block is.
    pub origin: Origin,
    /// The collection that receives the items. It is `None` only in a project with errors.
    pub into: Option<Ref>,
    /// Only items with this tag are tried.
    pub tag: Option<Ref>,
    /// The node, as `graph.node`, before which the run gets them. `None` means at the start of a
    /// run.
    pub at: Option<Ref>,
    /// What to compare: `win`, or a metric recorded at `run_end`.
    pub measure: Option<Ref>,
}

/// The `signals` of `project.yaml`. Each field may be left out.
#[derive(Debug, Clone)]
pub struct Signals {
    /// An outcome of the start graph.
    pub win: Option<Ref>,
    /// A number recorded at `run_end`: how far a run got.
    pub progress: Option<Ref>,
    /// A number recorded at `run_end`: by how much it was won or lost.
    pub margin: Option<Ref>,
    /// A loss with a margin of this much below 0, or less, is a near miss.
    pub near: Option<f64>,
    /// A metric with a `by`, which is the level.
    pub power: Option<Ref>,
}

/// Included file paths, relative to the project folder.
#[derive(Debug, Default, Clone)]
pub struct Files {
    /// State files.
    pub state: Vec<String>,
    /// Item files.
    pub items: Vec<String>,
    /// Status files.
    pub statuses: Vec<String>,
    /// Graph files.
    pub graphs: Vec<String>,
    /// Policy files.
    pub policies: Vec<String>,
    /// Metric files.
    pub metrics: Vec<String>,
}

/// Limits on a run. It is an error to exceed one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// Steps per run.
    pub steps: u32,
    /// Events raised from within events.
    pub event_depth: u32,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            steps: 10_000,
            event_depth: 10,
        }
    }
}

/// How long state persists.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Lasts {
    /// One run.
    #[default]
    Run,
    /// Across the runs of a campaign.
    Campaign,
}

/// The type of a variable.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VarType {
    /// A number.
    Number,
    /// A boolean.
    Boolean,
    /// One of a fixed set of texts.
    Text {
        /// The allowed texts.
        values: Vec<String>,
    },
    /// Absent or unknown. Only in a project with errors.
    Invalid,
}

/// A state variable.
#[derive(Debug, Clone)]
pub struct Variable {
    /// Its type.
    pub ty: VarType,
    /// Its start value. It is `None` only in a project with errors.
    pub start: Option<Scalar>,
    /// How long it persists.
    pub lasts: Lasts,
}

/// An ordered list of item instances.
#[derive(Debug, Clone)]
pub struct Collection {
    /// Whether its items react to events.
    pub active: bool,
    /// Maximum number of items, if limited.
    pub capacity: Option<u32>,
    /// How long it persists.
    pub lasts: Lasts,
    /// The items it holds at first, and how many of each, in file order.
    pub start: Vec<(Ref, u32)>,
}

/// A key of a lookup table.
#[derive(Debug, Clone, PartialEq)]
pub enum TableKey {
    /// A number key.
    Number(f64),
    /// A text key.
    Text(String),
}

/// A lookup from a number or text to a number, in file order.
#[derive(Debug, Default, Clone)]
pub struct Table {
    /// The entries.
    pub entries: Vec<(TableKey, f64)>,
}

/// An item.
#[derive(Debug, Default, Clone)]
pub struct Item {
    /// Tags.
    pub tags: Vec<String>,
    /// Attributes, with where each was written.
    pub attrs: IndexMap<String, (Scalar, Origin)>,
    /// Numbers that each copy of it has, with their start values and the place of each.
    pub counters: IndexMap<String, (f64, Origin)>,
    /// Reactions to events.
    pub modifiers: Vec<Modifier>,
    /// What it does when used, by name.
    pub abilities: IndexMap<String, Ability>,
}

/// What an item does when the player uses it.
#[derive(Debug, Clone)]
pub struct Ability {
    /// Where it is defined.
    pub origin: Origin,
    /// Whether it can be used.
    pub condition: Option<Value>,
    /// What it does.
    pub effects: Vec<Effect>,
}

/// A reaction to an event.
#[derive(Debug, Clone)]
pub struct Modifier {
    /// The event. It is `None` only in a project with errors.
    pub event: Option<Ref>,
    /// The `if` condition.
    pub condition: Option<Value>,
    /// What it does.
    pub effects: Vec<Effect>,
}

/// A change to the state of a run.
#[derive(Debug, Clone)]
pub enum Effect {
    /// Replace a variable.
    Set {
        /// The variable.
        variable: Ref,
        /// The new value.
        to: Value,
        /// Where `to` was written.
        to_origin: Origin,
    },
    /// Add to a number variable.
    Add {
        /// The variable.
        variable: Ref,
        /// The amount.
        by: Value,
        /// Where `by` was written.
        by_origin: Origin,
    },
    /// Raise an event.
    Emit(Ref),
    /// Add one stack of a status.
    Gain(Ref),
    /// Move the picked item into a collection.
    Move {
        /// The destination.
        to: Ref,
    },
    /// Move every item of one collection to the end of another.
    MoveAll {
        /// The collection emptied.
        from: Ref,
        /// The destination.
        to: Ref,
        /// Which items move, where `item` means each in turn. Without it, all of them.
        condition: Option<Value>,
    },
    /// Run the picked item's ability of this name.
    Use(Ref),
    /// Run a module and apply the effects it returns.
    Module(ModuleCall),
}

/// A use of a module.
#[derive(Debug, Clone)]
pub struct ModuleCall {
    /// The module's name.
    pub module: Ref,
    /// The entries of its `with`, in file order.
    pub with: IndexMap<String, Setting>,
}

/// An entry of `with`, read without the list of what the module takes.
#[derive(Debug, Clone)]
pub struct Setting {
    /// Where it was written.
    pub origin: Origin,
    /// What was written there.
    pub kind: SettingKind,
}

/// The forms an entry of `with` can take.
#[derive(Debug, Clone)]
pub enum SettingKind {
    /// A single value: a number, a boolean, a formula or a name.
    Value(Value),
    /// A list.
    List(Vec<Setting>),
    /// A mapping, in file order.
    Map(IndexMap<String, Setting>),
}

/// A status.
#[derive(Debug, Clone)]
pub struct Status {
    /// Reactions to events.
    pub modifiers: Vec<Modifier>,
    /// When stacks end. It is `None` only in a project with errors.
    pub expires: Option<Expires>,
    /// The module that decides how stacks end. `None` means `separate`.
    pub stacking: Option<ModuleCall>,
}

/// When the stacks of a status end.
#[derive(Debug, Clone)]
pub struct Expires {
    /// Number of events a stack lasts: a positive whole number or a formula.
    pub after: Value,
    /// The event counted.
    pub event: Ref,
}

/// A graph of nodes.
#[derive(Debug, Clone)]
pub struct Graph {
    /// The file it was read from.
    pub file: Arc<str>,
    /// The first node. It is `None` only in a project with errors.
    pub entry: Option<Ref>,
    /// The nodes.
    pub nodes: IndexMap<String, Node>,
}

/// A node of a graph.
#[derive(Debug, Clone)]
pub struct Node {
    /// Where the node is defined.
    pub origin: Origin,
    /// What it does.
    pub kind: NodeKind,
}

/// The kinds of node.
#[derive(Debug, Clone)]
pub enum NodeKind {
    /// Runs effects.
    Effect {
        /// The effects.
        effects: Vec<Effect>,
        /// The next node.
        next: Option<Ref>,
    },
    /// Branches on conditions. The first match wins.
    Check {
        /// Conditions and their targets.
        cases: Vec<Case>,
        /// The target when none match.
        otherwise: Option<Ref>,
    },
    /// A random outcome, picked by weight or by a module.
    Chance {
        /// The module that picks, in place of weights.
        module: Option<ModuleCall>,
        /// The outcomes.
        outcomes: IndexMap<String, Outcome>,
        /// The default next node.
        next: Option<Ref>,
    },
    /// Draws items without replacement.
    Draw {
        /// The collection that the draw takes from. `None` means every item of the project.
        from: Option<Ref>,
        /// How many to draw.
        count: u32,
        /// The collection drawn into.
        into: Option<Ref>,
        /// Collections whose items cannot be drawn.
        exclude: Vec<Ref>,
        /// Relative weight of each item.
        weight: Option<Value>,
        /// Whether to add to `into` rather than empty it first.
        keep: Option<Value>,
        /// The next node.
        next: Option<Ref>,
    },
    /// A choice between named options.
    Choice {
        /// The options.
        options: IndexMap<String, Choice>,
        /// The default next node.
        next: Option<Ref>,
    },
    /// A choice of an item from a collection.
    Pick {
        /// The collection picked from.
        from: Option<Ref>,
        /// Which items may be picked.
        condition: Option<Value>,
        /// The effects of a pick.
        effects: Vec<Effect>,
        /// The node after a pick.
        next: Option<Ref>,
        /// The node when nothing is picked.
        pass: Option<Ref>,
    },
    /// Runs another graph.
    Call {
        /// The graph.
        graph: Option<Ref>,
        /// Where to go on return.
        next: CallNext,
    },
    /// Ends the graph.
    End {
        /// Optional outcome name.
        outcome: Option<String>,
        /// The effects of the end.
        effects: Vec<Effect>,
    },
    /// Unreadable. Only in a project with errors.
    Invalid,
}

/// Where a `call` node goes on return.
#[derive(Debug, Clone)]
pub enum CallNext {
    /// One node, whatever the outcome.
    One(Ref),
    /// A node for each outcome.
    ByOutcome {
        /// Outcome name to node.
        targets: IndexMap<String, Ref>,
        /// Where the map was written.
        origin: Origin,
    },
    /// Absent. Only in a project with errors.
    Invalid,
}

/// One case of a `check` node.
#[derive(Debug, Clone)]
pub struct Case {
    /// The condition. It is `None` only in a project with errors.
    pub condition: Option<Value>,
    /// The target.
    pub next: Option<Ref>,
}

/// One outcome of a `chance` node.
#[derive(Debug, Clone)]
pub struct Outcome {
    /// Relative weight. It is `None` on the outcomes of a module and in a project with errors.
    pub weight: Option<Value>,
    /// Effects.
    pub effects: Vec<Effect>,
    /// Overrides the node's `next`.
    pub next: Option<Ref>,
}

/// One option of a `choice` node.
#[derive(Debug, Clone)]
pub struct Choice {
    /// Whether it is available.
    pub condition: Option<Value>,
    /// Effects.
    pub effects: Vec<Effect>,
    /// Overrides the node's `next`.
    pub next: Option<Ref>,
}

/// How choices are made.
#[derive(Debug, Clone)]
pub enum Policy {
    /// Evenly among the available options.
    Random,
    /// The highest score. The first one wins a tie.
    Weighted {
        /// Where `scores` was written.
        origin: Origin,
        /// Scores by `graph.node`.
        scores: IndexMap<String, Scores>,
    },
    /// Unreadable. Only in a project with errors.
    Invalid,
}

/// The scores for one choice node.
#[derive(Debug, Clone)]
pub struct Scores {
    /// Where they were written.
    pub origin: Origin,
    /// A number or formula for each option.
    ///
    /// A `note` that names no option of the node also appears here, as a formula.
    pub options: IndexMap<String, Value>,
}

/// A recorded value.
#[derive(Debug, Clone)]
pub struct Metric {
    /// What to record. It is `None` only in a project with errors.
    pub value: Option<Value>,
    /// The event, or `run_end`. It is `None` only in a project with errors.
    pub at: Option<Ref>,
    /// Groups the results.
    pub by: Option<Value>,
}
