//! What a compiled formula reads, and how it can fail.

use std::fmt;

use crate::error::Error;
use crate::model::Origin;

/// An item, by its position in [`Project::items`](crate::model::Project::items).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ItemId(pub usize);

/// The part of a run that formulas read.
///
/// Every value is an `f64`: a boolean is 0 or 1, and a text is a number that
/// stands for it. Those numbers belong to one
/// [`Compiler`](super::Compiler), so make states with
/// [`Compiler::start_state`](super::Compiler::start_state) of the compiler
/// that compiles the formulas.
#[derive(Debug, Clone, PartialEq)]
pub struct State {
    /// One value per variable, in declaration order.
    pub variables: Vec<f64>,
    /// The items of each collection, in declaration order.
    pub collections: Vec<Vec<ItemId>>,
    /// The stacks of every status, in the order they were gained.
    pub stacks: Vec<Stack>,
}

/// One stack of a status.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Stack {
    /// Its status, by position in
    /// [`Project::statuses`](crate::model::Project::statuses).
    pub status: usize,
    /// How many more events it lasts; 0 once it has run out.
    pub left: u32,
    /// Ended, but not yet removed. Only so while an event is being handled.
    pub ended: bool,
}

/// What a formula is evaluated against.
#[derive(Debug, Clone, Copy)]
pub struct Env<'a> {
    /// The state of the run.
    pub state: &'a State,
    /// The item that `item` means, where there is one.
    pub item: Option<ItemId>,
}

/// Why a formula has no value, such as a division by zero.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fault(Box<Contents>);

// Boxed, to keep the result of every evaluation small.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Contents {
    message: String,
}

impl Fault {
    pub(super) fn new(message: impl Into<String>) -> Self {
        Self(Box::new(Contents {
            message: message.into(),
        }))
    }

    /// What went wrong.
    pub fn message(&self) -> &str {
        &self.0.message
    }

    /// The fault as a problem with the formula written at `origin`.
    pub fn at(&self, origin: &Origin) -> Error {
        Error {
            file: origin.file.to_string(),
            path: origin.path.clone(),
            line: Some(origin.line).filter(|&line| line > 0),
            message: self.0.message.clone(),
        }
    }
}

impl fmt::Display for Fault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0.message)
    }
}

impl std::error::Error for Fault {}
