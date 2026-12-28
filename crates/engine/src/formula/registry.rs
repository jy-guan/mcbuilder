//! The Rust code a project can use: functions of formulas, and modules.

use std::fmt;
use std::sync::Arc;

use indexmap::{IndexMap, IndexSet};

use crate::load::reader::{FUNCTIONS, RESERVED, valid_name};
use crate::model::Scalar;
use crate::module::{Input, Module, Use};
use crate::stacking::{Separate, Together};

/// The type of a function's parameter.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Parameter {
    /// A number.
    Number,
    /// A boolean.
    Boolean,
    /// A text.
    Text,
}

/// The type of a function's result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Returns {
    /// A number.
    Number,
    /// A boolean.
    Boolean,
    /// One of these texts. All of them must be listed, so that formulas can be
    /// checked when the project is loaded.
    Text(Vec<String>),
}

/// A value passed to a function.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Argument<'a> {
    /// A number.
    Number(f64),
    /// A boolean.
    Boolean(bool),
    /// A text.
    Text(&'a str),
}

pub(super) type Body = dyn Fn(&[Argument]) -> Result<Scalar, String> + Send + Sync;

#[derive(Clone)]
pub(super) struct Function {
    pub parameters: Vec<Parameter>,
    pub returns: Returns,
    pub body: Arc<Body>,
}

#[derive(Clone)]
pub(super) struct Registered {
    pub module: Arc<dyn Module>,
    pub inputs: Vec<Input>,
    pub uses: Vec<Use>,
}

/// The Rust code a project may use: functions that its formulas call, besides
/// the built-in ones, and [modules](crate::module). The default one holds the
/// built-in stacking modules, `separate` and `together`.
///
/// A function must be pure: the same arguments always give the same result,
/// and it uses no randomness, so that runs can be reproduced. Rules that need
/// the state or randomness are for modules.
#[derive(Clone)]
pub struct Registry {
    pub(super) functions: IndexMap<String, Function>,
    pub(super) modules: IndexMap<String, Registered>,
}

impl Default for Registry {
    fn default() -> Self {
        let mut registry = Self {
            functions: IndexMap::new(),
            modules: IndexMap::new(),
        };
        registry.register_module("separate", Separate);
        registry.register_module("together", Together);
        registry
    }
}

impl Registry {
    /// Adds a function that formulas call as `name(...)`.
    ///
    /// The result of each call is checked: an error, a result of the wrong
    /// type, a text not listed in `returns` or a number that is not finite
    /// makes the formula fail.
    ///
    /// # Panics
    ///
    /// These are mistakes in the program rather than in a project: `name` is
    /// not a valid name, belongs to formulas or is already registered, or
    /// `returns` lists no texts.
    pub fn register(
        &mut self,
        name: &str,
        parameters: &[Parameter],
        returns: Returns,
        body: impl Fn(&[Argument]) -> Result<Scalar, String> + Send + Sync + 'static,
    ) {
        self.check_new(name, "function");
        let returns = match returns {
            Returns::Text(texts) => {
                assert!(!texts.is_empty(), "'{name}' returns no possible text");
                let unique: IndexSet<String> = texts.into_iter().collect();
                Returns::Text(unique.into_iter().collect())
            }
            other => other,
        };
        self.functions.insert(
            name.to_string(),
            Function {
                parameters: parameters.to_vec(),
                returns,
                body: Arc::new(body),
            },
        );
    }

    /// Adds a module that projects use by `name`. Functions and modules share
    /// one set of names.
    ///
    /// # Panics
    ///
    /// `name` is not a valid name, belongs to formulas or is already
    /// registered, or the module's inputs have a bad or repeated name.
    pub fn register_module(&mut self, name: &str, module: impl Module + 'static) {
        self.check_new(name, "module");
        let inputs = module.inputs();
        for (index, input) in inputs.iter().enumerate() {
            let input = input.name.as_str();
            assert!(valid_name(input), "'{input}' is not a valid input name");
            assert!(
                !inputs[..index].iter().any(|other| other.name == input),
                "'{name}' has the input '{input}' twice"
            );
        }
        let uses = module.uses();
        let registered = Registered {
            module: Arc::new(module),
            inputs,
            uses,
        };
        self.modules.insert(name.to_string(), registered);
    }

    fn check_new(&self, name: &str, what: &str) {
        assert!(valid_name(name), "'{name}' is not a valid {what} name");
        assert!(
            !RESERVED.contains(&name) && !FUNCTIONS.contains(&name),
            "'{name}' is already used by formulas"
        );
        assert!(
            !self.functions.contains_key(name) && !self.modules.contains_key(name),
            "'{name}' is already registered"
        );
    }

    /// The modules that can be used in place `used`, in the order registered.
    pub(crate) fn module_names(&self, used: Use) -> impl Iterator<Item = &str> {
        let usable = self
            .modules
            .iter()
            .filter(move |(_, m)| m.uses.contains(&used));
        usable.map(|(name, _)| name.as_str())
    }
}

impl fmt::Debug for Registry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let names = self.functions.keys().chain(self.modules.keys());
        f.debug_set().entries(names).finish()
    }
}
