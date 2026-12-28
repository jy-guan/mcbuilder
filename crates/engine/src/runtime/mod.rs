//! Running a project: one run at a time, many on several threads, or every
//! possible run at once.
//!
//! A [`Game`] is built once from a valid project and then only read. A [`Run`]
//! goes through it node by node, and its [`Snapshot`] can be saved and resumed.
//! Results depend only on the project, the seed and the run number.
//! [`Game::solve`] follows every outcome instead of picking one, so it gives the
//! exact chance of each way to end, for projects with few enough states.
//!
//! So far graphs may use `effect`, `check`, `chance` with weighted outcomes,
//! `call` and `end` nodes, and the effects `set` and `add`.

mod build;
mod random;
mod run;
mod simulate;
mod solve;

use std::fmt;

use indexmap::IndexMap;

pub use self::run::{Run, Snapshot};
pub use self::simulate::Failure;
pub use self::solve::{End, Solution, Unsolved};
use crate::formula::{Compiled, State};
use crate::model::{Origin, Scalar};

/// A node of a [`Game`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct NodeId(usize);

/// A project ready to run: names are resolved and formulas compiled. It can be
/// shared between threads.
pub struct Game {
    /// The nodes of all graphs.
    nodes: Vec<Node>,
    /// The first node of the start graph.
    entry: NodeId,
    /// The state every run starts in.
    start: State,
    /// Each variable's type, in the order of [`State::variables`].
    variables: IndexMap<String, Kind>,
    /// The text each number stands for.
    texts: Vec<String>,
    /// Steps per run.
    limit: u32,
}

/// How to read a variable's number.
#[derive(Clone, Copy)]
enum Kind {
    Number,
    Boolean,
    Text,
}

struct Node {
    graph: String,
    name: String,
    origin: Origin,
    /// Keys the node's random streams. It does not depend on the node's
    /// position, unlike its [`NodeId`].
    identity: u64,
    action: Action,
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
        outcomes: Vec<Outcome>,
    },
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
struct Formula {
    code: Compiled,
    origin: Origin,
}

/// `set` or `add`.
struct Effect {
    variable: usize,
    add: bool,
    value: Formula,
}

struct Outcome {
    weight: Formula,
    effects: Vec<Effect>,
    next: NodeId,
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

impl Game {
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

    /// The value of a variable in a state, or `None` if there is no such
    /// variable.
    pub fn variable(&self, state: &State, name: &str) -> Option<Scalar> {
        let (index, _, kind) = self.variables.get_full(name)?;
        let value = state.variables[index];
        Some(match kind {
            Kind::Number => Scalar::Number(value),
            Kind::Boolean => Scalar::Boolean(value != 0.0),
            Kind::Text => Scalar::Text(self.texts.get(value as usize)?.clone()),
        })
    }
}

impl fmt::Debug for Game {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Game")
            .field("nodes", &self.nodes.len())
            .finish_non_exhaustive()
    }
}
