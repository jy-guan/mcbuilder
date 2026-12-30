//! Rules written in Rust, for what formulas cannot express. See "Modules" in
//! `docs/FORMAT.md`.
//!
//! A [`Module`] is added to a [`Registry`](crate::Registry) with
//! [`register_module`](crate::Registry::register_module), and a project then
//! uses it by name.

use std::ops::Deref;

use indexmap::IndexSet;

use crate::formula::{Argument, Compiled, ItemId, Parameter, State, Type};
use crate::project::{Origin, Scalar};
use crate::runtime::{Dice, Item, Model};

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

    /// For a `chance` node, if [`Use::Chance`] is among its uses: reads the
    /// call and gives the node's outcomes their weights. The engine then picks
    /// an outcome, or the exact solver follows each.
    ///
    /// An error stops the run.
    fn chance(&self, call: &mut ChanceCall) -> Result<(), String> {
        let _ = call;
        Err("'chance' is not written".to_string())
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

/// An entry a module takes in `with`, or a field of one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Input {
    /// Its key.
    pub name: String,
    /// What may be written there.
    pub shape: Shape,
    /// Whether it must be given. Not used among the choices of
    /// [`Shape::OneOf`].
    pub required: bool,
}

impl Input {
    /// An entry that must be given.
    pub fn required(name: &str, shape: impl Into<Shape>) -> Self {
        Self {
            name: name.to_string(),
            shape: shape.into(),
            required: true,
        }
    }

    /// An entry that may be left out.
    pub fn optional(name: &str, shape: impl Into<Shape>) -> Self {
        Self {
            required: false,
            ..Self::required(name, shape)
        }
    }
}

/// What may be written in an entry of `with`. It is checked when the project is
/// loaded.
#[non_exhaustive]
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Shape {
    /// A value of this type, or a formula that gives one.
    Value(Parameter),
    /// The name of one of the node's outcomes. Only for chance modules.
    Outcome,
    /// A list of any length.
    List(Box<Shape>),
    /// A mapping with any keys.
    Map(Box<Shape>),
    /// A mapping whose keys are outcomes of the node. Only for chance modules.
    Outcomes(Box<Shape>),
    /// A mapping with these fields.
    Fields(Vec<Input>),
    /// A mapping with exactly one of these fields.
    OneOf(Vec<Input>),
}

impl From<Parameter> for Shape {
    fn from(parameter: Parameter) -> Self {
        Self::Value(parameter)
    }
}

/// A place a module can be used.
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Use {
    /// In a `do` list.
    Effects,
    /// At a `chance` node, to weigh its outcomes.
    Chance,
    /// As a status's `stacking`.
    Stacking,
}

/// Why the engine calls a stacking module.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cause {
    /// A gain added a stack. It is the last one.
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
#[derive(Debug)]
pub(crate) struct Entry {
    pub name: String,
    pub tree: Tree,
}

/// The shape of what was written, with each formula by its place among the
/// leaves of the call.
#[derive(Debug)]
pub(crate) enum Tree {
    Value(usize),
    Outcome(String),
    List(Vec<Tree>),
    Map(Vec<Entry>),
}

/// A formula of `with`.
#[derive(Debug)]
pub(crate) struct Leaf {
    pub value: Compiled,
    pub origin: Origin,
}

/// An entry of `with`, or a part of one, as a module sees it.
#[derive(Debug, Clone, Copy)]
pub struct Given<'a> {
    tree: &'a Tree,
    leaves: &'a [Leaf],
    values: &'a [f64],
}

impl<'a> Given<'a> {
    fn child(self, tree: &'a Tree) -> Self {
        Self { tree, ..self }
    }

    /// The single value here: that of a formula, or the name of an outcome.
    pub fn value(self) -> Option<Argument<'a>> {
        match self.tree {
            Tree::Value(leaf) => {
                let value = self.values[*leaf];
                let compiled = &self.leaves[*leaf].value;
                Some(match compiled.ty() {
                    Type::Number => Argument::Number(value),
                    Type::Boolean => Argument::Boolean(value != 0.0),
                    Type::Text(_) => Argument::Text(compiled.text(value).unwrap_or_default()),
                })
            }
            Tree::Outcome(name) => Some(Argument::Text(name)),
            Tree::List(_) | Tree::Map(_) => None,
        }
    }

    /// [`Given::value`] for a number.
    pub fn number(self) -> Option<f64> {
        match self.value()? {
            Argument::Number(number) => Some(number),
            _ => None,
        }
    }

    /// [`Given::value`] for a boolean.
    pub fn boolean(self) -> Option<bool> {
        match self.value()? {
            Argument::Boolean(flag) => Some(flag),
            _ => None,
        }
    }

    /// [`Given::value`] for a text.
    pub fn text(self) -> Option<&'a str> {
        match self.value()? {
            Argument::Text(text) => Some(text),
            _ => None,
        }
    }

    /// The parts of a list, or nothing if this is not one.
    pub fn list(self) -> impl Iterator<Item = Given<'a>> {
        let items = match self.tree {
            Tree::List(items) => items.as_slice(),
            _ => &[],
        };
        items.iter().map(move |tree| self.child(tree))
    }

    /// The fields of a mapping in file order, or nothing if this is not one.
    pub fn entries(self) -> impl Iterator<Item = (&'a str, Given<'a>)> {
        let entries = match self.tree {
            Tree::Map(entries) => entries.as_slice(),
            _ => &[],
        };
        entries
            .iter()
            .map(move |entry| (entry.name.as_str(), self.child(&entry.tree)))
    }

    /// One field of a mapping, if the file gives it.
    pub fn get(self, key: &str) -> Option<Given<'a>> {
        self.entries()
            .find(|&(name, _)| name == key)
            .map(|(_, given)| given)
    }
}

/// What every call can read: its entries of `with`, and the state.
pub struct Call<'a> {
    pub(crate) model: &'a Model,
    pub(crate) state: &'a State,
    pub(crate) item: Option<ItemId>,
    pub(crate) with: &'a [Entry],
    pub(crate) leaves: &'a [Leaf],
    /// The value of each leaf.
    pub(crate) values: &'a [f64],
}

impl<'a> Call<'a> {
    /// What was given for an input, or `None` if it was left out.
    pub fn get(&self, name: &str) -> Option<Given<'a>> {
        let entry = self.with.iter().find(|entry| entry.name == name)?;
        Some(Given {
            tree: &entry.tree,
            leaves: self.leaves,
            values: self.values,
        })
    }

    /// [`Call::get`] for a number.
    pub fn number(&self, name: &str) -> Option<f64> {
        self.get(name)?.number()
    }

    /// [`Call::get`] for a boolean.
    pub fn boolean(&self, name: &str) -> Option<bool> {
        self.get(name)?.boolean()
    }

    /// [`Call::get`] for a text.
    pub fn text(&self, name: &str) -> Option<&'a str> {
        self.get(name)?.text()
    }

    /// The value of a variable, or `None` if there is no such variable.
    pub fn variable(&self, name: &str) -> Option<Scalar> {
        self.model.variable(self.state, name)
    }

    /// The items of a collection in order, or `None` if there is no such
    /// collection.
    pub fn items(&self, collection: &str) -> Option<impl Iterator<Item = &'a Item> + use<'a>> {
        self.model.held(self.state, collection)
    }

    /// The item this call is about: the one that owns the modifier it is in,
    /// or the one picked.
    pub fn item(&self) -> Option<&'a Item> {
        self.item.map(|item| self.model.item(item))
    }
}

/// An effect a module has queued, with its names resolved.
pub(crate) enum Queued {
    Set { variable: usize, value: f64 },
    Add { variable: usize, value: f64 },
    Emit(usize),
    Gain(usize),
}

/// What the calls that may roll or go wrong share.
pub(crate) struct Session<'a> {
    pub call: Call<'a>,
    pub dice: &'a mut Dice,
    /// What keys the random numbers of this node visit.
    pub visit: (u64, u64, u64, u32),
    /// The first thing the module asked for that could not be done.
    pub problem: Option<String>,
    /// What the module says about its work, kept only if the run is traced.
    pub notes: Option<Vec<String>>,
}

impl Session<'_> {
    fn random(&mut self) -> f64 {
        self.dice.next(self.visit)
    }

    fn fail(&mut self, problem: String) {
        self.problem.get_or_insert(problem);
    }

    fn note(&mut self, text: impl FnOnce() -> String) {
        if let Some(notes) = &mut self.notes {
            notes.push(text());
        }
    }
}

/// The call of a module in a `do` list. It reads as a [`Call`], and shows the
/// state as it was when the module started.
pub struct EffectCall<'a> {
    pub(crate) session: Session<'a>,
    pub(crate) queued: Vec<Queued>,
}

impl<'a> Deref for EffectCall<'a> {
    type Target = Call<'a>;

    fn deref(&self) -> &Call<'a> {
        &self.session.call
    }
}

impl EffectCall<'_> {
    /// A number from 0 up to, but not at, 1.
    ///
    /// A project whose module asks for one cannot be solved, only simulated.
    pub fn random(&mut self) -> f64 {
        self.session.random()
    }

    /// Says something about the module's work, such as the cards it dealt. It
    /// is shown in a trace, before the effects the module queued, and changes
    /// nothing. `text` is only called if the run is traced.
    pub fn note(&mut self, text: impl FnOnce() -> String) {
        self.session.note(text);
    }

    /// Queues a new value for a variable.
    ///
    /// A name, type or value that does not fit stops the run, here as in the
    /// other effects.
    pub fn set(&mut self, variable: &str, value: Scalar) {
        let queued = self.session.call.model.set_to(variable, &value);
        self.queue(queued);
    }

    /// Queues an addition to a number variable.
    pub fn add(&mut self, variable: &str, by: f64) {
        let queued = self.session.call.model.add_to(variable, by);
        self.queue(queued);
    }

    /// Queues an event.
    pub fn emit(&mut self, event: &str) {
        let queued = self.session.call.model.emitting(event);
        self.queue(queued);
    }

    /// Queues the gain of one stack of a status.
    pub fn gain(&mut self, status: &str) {
        let queued = self.session.call.model.gaining(status);
        self.queue(queued);
    }

    fn queue(&mut self, queued: Result<Queued, String>) {
        match queued {
            Ok(queued) => self.queued.push(queued),
            Err(problem) => self.session.fail(problem),
        }
    }
}

/// The call of a module at a `chance` node. It reads as a [`Call`].
pub struct ChanceCall<'a> {
    pub(crate) session: Session<'a>,
    pub(crate) outcomes: &'a IndexSet<String>,
    /// The weight of each outcome, in their order.
    pub(crate) weights: &'a mut [f64],
}

impl<'a> Deref for ChanceCall<'a> {
    type Target = Call<'a>;

    fn deref(&self) -> &Call<'a> {
        &self.session.call
    }
}

impl<'a> ChanceCall<'a> {
    /// A number from 0 up to, but not at, 1.
    ///
    /// A project whose module asks for one cannot be solved, only simulated.
    pub fn random(&mut self) -> f64 {
        self.session.random()
    }

    /// Says something about the module's work, such as the dice it rolled. It
    /// is shown in a trace, before the outcome, and changes nothing. `text` is
    /// only called if the run is traced.
    pub fn note(&mut self, text: impl FnOnce() -> String) {
        self.session.note(text);
    }

    /// The node's outcomes, in the order declared.
    pub fn outcomes(&self) -> impl Iterator<Item = &'a str> + use<'a> {
        self.outcomes.iter().map(String::as_str)
    }

    /// Adds to the weight of an outcome. All start at 0.
    ///
    /// An unknown outcome, or a weight that is negative or not finite, stops
    /// the run.
    pub fn weigh(&mut self, outcome: &str, weight: f64) {
        match self.outcomes.get_index_of(outcome) {
            None => self
                .session
                .fail(format!("this node has no outcome '{outcome}'")),
            Some(_) if !(weight >= 0.0 && weight.is_finite()) => self.session.fail(format!(
                "the weight of '{outcome}' must be 0 or more, not {weight}"
            )),
            Some(index) => self.weights[index] += weight,
        }
    }
}
