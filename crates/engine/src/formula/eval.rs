//! What a compiled formula reads, and how it can fail.

use std::fmt;

use crate::error::Error;
use crate::project::Origin;

/// An item, by its position in [`Project::items`](crate::project::Project::items).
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
    /// The counters of every copy: for each collection, [`State::stride`]
    /// numbers for each item in it, in the order of its counters and padded
    /// with zeros. Empty if no item has counters.
    pub counters: Vec<Vec<f64>>,
    /// The most counters that an item has.
    pub stride: usize,
}

/// Changes to collections, which keep each copy's counters beside it.
impl State {
    /// The counters of the copy at `index` of a collection, or none if no item
    /// has counters.
    #[inline(always)]
    pub(crate) fn counters_at(&self, collection: usize, index: usize) -> &[f64] {
        let stride = self.stride;
        let held = self.counters.get(collection);
        let found = held.and_then(|held| held.get(index * stride..(index + 1) * stride));
        found.unwrap_or_default()
    }

    /// Adds a copy with these counters to the end of a collection.
    #[inline(always)]
    pub(crate) fn push(&mut self, collection: usize, item: ItemId, counters: &[f64]) {
        self.collections[collection].push(item);
        if self.stride > 0 {
            self.counters[collection].extend_from_slice(counters);
        }
    }

    /// Puts a copy, with its counters, at `index` of a collection.
    pub(crate) fn insert(
        &mut self,
        collection: usize,
        index: usize,
        item: ItemId,
        counters: &[f64],
    ) {
        self.collections[collection].insert(index, item);
        if self.stride > 0 {
            let at = index * self.stride;
            self.counters[collection].splice(at..at, counters.iter().copied());
        }
    }

    /// Takes the copy at `index` out of a collection.
    #[inline(always)]
    pub(crate) fn remove(&mut self, collection: usize, index: usize) {
        self.collections[collection].remove(index);
        if self.stride > 0 {
            let at = index * self.stride;
            self.counters[collection].drain(at..at + self.stride);
        }
    }

    /// Adds a copy of the one at `index` of `from` to the end of `to`.
    #[inline(always)]
    pub(crate) fn duplicate(&mut self, from: usize, index: usize, to: usize) {
        let item = self.collections[from][index];
        self.collections[to].push(item);
        if self.stride > 0 {
            for slot in index * self.stride..(index + 1) * self.stride {
                let value = self.counters[from][slot];
                self.counters[to].push(value);
            }
        }
    }

    /// The first copy of an item with these counters. Such copies are alike, so a choice of the
    /// first of them keeps equal states equal.
    #[inline(always)]
    pub(crate) fn first_like(
        &self,
        collection: usize,
        item: ItemId,
        counters: &[f64],
    ) -> Option<usize> {
        // Without counters every copy of an item is alike.
        if self.stride == 0 {
            let mut held = self.collections[collection].iter();
            return held.position(|&other| other == item);
        }
        self.first_counted(collection, item, counters)
    }

    #[inline(never)]
    fn first_counted(&self, collection: usize, item: ItemId, counters: &[f64]) -> Option<usize> {
        let held = self.collections[collection].iter().enumerate();
        held.filter(|&(_, &other)| other == item)
            .map(|(index, _)| index)
            .find(|&index| self.counters_at(collection, index) == counters)
    }

    pub(crate) fn clear(&mut self, collection: usize) {
        self.collections[collection].clear();
        if self.stride > 0 {
            self.counters[collection].clear();
        }
    }

    /// Moves the copies of `from` marked in `moved`, one for each, to the end
    /// of `to`, which may be `from`. Both groups keep their order, and every
    /// copy keeps its counters.
    pub(crate) fn move_some(&mut self, from: usize, to: usize, moved: &[bool]) {
        let items = std::mem::take(&mut self.collections[from]);
        let counters = match self.counters.get_mut(from) {
            Some(counters) => std::mem::take(counters),
            None => Vec::new(),
        };
        let stride = self.stride;
        for (goes, target) in [(false, from), (true, to)] {
            for (index, &item) in items.iter().enumerate() {
                if moved[index] == goes {
                    let held = counters.get(index * stride..(index + 1) * stride);
                    self.push(target, item, held.unwrap_or_default());
                }
            }
        }
    }

    /// Moves everything in `from` to the end of `to`.
    pub(crate) fn move_all(&mut self, from: usize, to: usize) {
        fn append<T>(all: &mut [Vec<T>], from: usize, to: usize) {
            let mut moved = std::mem::take(&mut all[from]);
            all[to].append(&mut moved);
            // Put back for the memory it has set aside.
            all[from] = moved;
        }
        append(&mut self.collections, from, to);
        if self.stride > 0 {
            append(&mut self.counters, from, to);
        }
    }
}

/// One stack of a status.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Stack {
    /// Its status, by position in
    /// [`Project::statuses`](crate::project::Project::statuses).
    pub status: usize,
    /// How many more events it lasts. It is 0 after the stack runs out.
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
    /// The counters of that copy of it, in the order of its counters.
    pub counters: &'a [f64],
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
