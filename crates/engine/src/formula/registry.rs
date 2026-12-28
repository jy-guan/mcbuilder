//! Rust functions that formulas can call.

use std::fmt;
use std::sync::Arc;

use indexmap::{IndexMap, IndexSet};

use crate::load::reader::{FUNCTIONS, RESERVED, valid_name};
use crate::model::Scalar;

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

/// The Rust functions a project's formulas may call, besides the built-in ones.
///
/// A function must be pure: the same arguments always give the same result,
/// and it uses no randomness, so that runs can be reproduced. Rules that need
/// the state or randomness are for modules, which are not part of this yet.
#[derive(Clone, Default)]
pub struct Registry {
    pub(super) functions: IndexMap<String, Function>,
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
        assert!(valid_name(name), "'{name}' is not a valid function name");
        assert!(
            !RESERVED.contains(&name) && !FUNCTIONS.contains(&name),
            "'{name}' is already used by formulas"
        );
        assert!(
            !self.functions.contains_key(name),
            "'{name}' is already registered"
        );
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
}

impl fmt::Debug for Registry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_set().entries(self.functions.keys()).finish()
    }
}
