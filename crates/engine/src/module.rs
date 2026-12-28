//! Rules written in Rust, for what formulas cannot express. See "Modules" in
//! `docs/FORMAT.md`.
//!
//! A [`Module`] is added to a [`Registry`](crate::Registry) with
//! [`register_module`](crate::Registry::register_module), and a project then
//! uses it by name.

use std::ops::Deref;

use crate::formula::{Argument, Compiled, ItemId, Parameter, State, Type};
use crate::model::Scalar;
use crate::runtime::{Dice, Game, Item};

/// A named rule. It must take all it works from out of its call, so that runs
/// can be reproduced.
pub trait Module: Send + Sync {
    /// The entries it takes in `with`.
    fn inputs(&self) -> Vec<Input>;

    /// Where it can be used.
    fn uses(&self) -> Vec<Use>;

    /// For a `do` list, if [`Use::Effects`] is among its uses: reads the call
    /// and queues effects on it, which are applied in order afterwards.
    ///
    /// An error stops the run.
    fn effects(&self, call: &mut EffectCall) -> Result<(), String> {
        let _ = call;
        Err("'effects' is not written".to_string())
    }

    /// For a status, if [`Use::Stacking`] is among its uses: ends stacks, or
    /// changes what is left of them. Called after a gain, and after an event
    /// has counted towards the expiry of at least one.
    ///
    /// `stacks` holds the status's stacks that have not ended, oldest first.
    /// An error stops the run.
    fn stack(&self, call: &Call, cause: Cause, stacks: &mut [StackView]) -> Result<(), String> {
        let _ = (call, cause, stacks);
        Err("'stack' is not written".to_string())
    }
}

/// An entry a module takes in `with`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Input {
    /// Its key in `with`.
    pub name: String,
    /// The type its value must have.
    pub ty: Parameter,
    /// Whether a use must give it.
    pub required: bool,
}

impl Input {
    /// An entry that every use must give.
    pub fn required(name: &str, ty: Parameter) -> Self {
        Self {
            name: name.to_string(),
            ty,
            required: true,
        }
    }

    /// An entry that may be left out.
    pub fn optional(name: &str, ty: Parameter) -> Self {
        Self {
            required: false,
            ..Self::required(name, ty)
        }
    }
}

/// A place a module can be used.
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Use {
    /// In a `do` list.
    Effects,
    /// As a status's `stacking`.
    Stacking,
}

/// Why a stacking module is called.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cause {
    /// A stack was gained; it is the last one.
    Gain,
    /// An event has counted towards the expiry of the stacks.
    Count,
}

/// One stack of a status, as a stacking module sees it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StackView {
    /// How many more events it lasts. At 0 it has run out, and stays active
    /// only while it is not ended.
    pub left: u32,
    /// Set to end it.
    pub ended: bool,
}

/// An entry of `with`, ready to work out.
pub(crate) struct Entry {
    pub name: String,
    pub value: Compiled,
    pub origin: crate::model::Origin,
}

/// What every call can read: its entries of `with`, and the state.
pub struct Call<'a> {
    pub(crate) game: &'a Game,
    pub(crate) state: &'a State,
    pub(crate) item: Option<ItemId>,
    pub(crate) with: &'a [Entry],
    /// The value of each entry.
    pub(crate) values: &'a [f64],
}

impl<'a> Call<'a> {
    /// The value given for an input, or `None` if it was left out.
    pub fn get(&self, name: &str) -> Option<Argument<'a>> {
        let index = self.with.iter().position(|entry| entry.name == name)?;
        let value = self.values[index];
        let compiled = &self.with[index].value;
        Some(match compiled.ty() {
            Type::Number => Argument::Number(value),
            Type::Boolean => Argument::Boolean(value != 0.0),
            Type::Text(_) => Argument::Text(compiled.text(value).unwrap_or_default()),
        })
    }

    /// [`Call::get`] for a number.
    pub fn number(&self, name: &str) -> Option<f64> {
        match self.get(name)? {
            Argument::Number(number) => Some(number),
            _ => None,
        }
    }

    /// [`Call::get`] for a boolean.
    pub fn boolean(&self, name: &str) -> Option<bool> {
        match self.get(name)? {
            Argument::Boolean(flag) => Some(flag),
            _ => None,
        }
    }

    /// [`Call::get`] for a text.
    pub fn text(&self, name: &str) -> Option<&'a str> {
        match self.get(name)? {
            Argument::Text(text) => Some(text),
            _ => None,
        }
    }

    /// The value of a variable, or `None` if there is no such variable.
    pub fn variable(&self, name: &str) -> Option<Scalar> {
        self.game.variable(self.state, name)
    }

    /// The items of a collection in order, or `None` if there is no such
    /// collection.
    pub fn items(&self, collection: &str) -> Option<impl Iterator<Item = &'a Item> + use<'a>> {
        self.game.held(self.state, collection)
    }

    /// The item that owns the modifier this call is in, if it is in one of an
    /// item.
    pub fn item(&self) -> Option<&'a Item> {
        self.item.map(|item| self.game.item(item))
    }
}

/// An effect a module has queued, with its names resolved.
pub(crate) enum Queued {
    Set { variable: usize, value: f64 },
    Add { variable: usize, value: f64 },
    Emit(usize),
    Gain(usize),
}

/// The call of a module in a `do` list. It reads as a [`Call`], and shows the
/// state as it was when the module started.
pub struct EffectCall<'a> {
    pub(crate) call: Call<'a>,
    pub(crate) dice: &'a mut Dice,
    /// What keys the random numbers of this node visit.
    pub(crate) visit: (u64, u64, u64, u32),
    pub(crate) queued: Vec<Queued>,
    /// The first effect that could not be queued.
    pub(crate) problem: Option<String>,
}

impl<'a> Deref for EffectCall<'a> {
    type Target = Call<'a>;

    fn deref(&self) -> &Call<'a> {
        &self.call
    }
}

impl EffectCall<'_> {
    /// A number from 0 up to, but not including, 1.
    ///
    /// A project whose module asks for one cannot be solved, only simulated.
    pub fn random(&mut self) -> f64 {
        self.dice.next(self.visit)
    }

    /// Queues replacing a variable.
    ///
    /// A name, type or value that does not fit stops the run, here as in the
    /// other effects.
    pub fn set(&mut self, variable: &str, value: Scalar) {
        let queued = self.call.game.set_to(variable, &value);
        self.queue(queued);
    }

    /// Queues adding to a number variable.
    pub fn add(&mut self, variable: &str, by: f64) {
        let queued = self.call.game.add_to(variable, by);
        self.queue(queued);
    }

    /// Queues raising an event.
    pub fn emit(&mut self, event: &str) {
        let queued = self.call.game.emitting(event);
        self.queue(queued);
    }

    /// Queues adding one stack of a status.
    pub fn gain(&mut self, status: &str) {
        let queued = self.call.game.gaining(status);
        self.queue(queued);
    }

    fn queue(&mut self, queued: Result<Queued, String>) {
        match queued {
            Ok(queued) => self.queued.push(queued),
            Err(problem) => {
                self.problem.get_or_insert(problem);
            }
        }
    }
}
