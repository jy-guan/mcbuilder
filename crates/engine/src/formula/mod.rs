//! Formulas: parsing, type checking and evaluation. See "Formulas" in
//! `docs/FORMAT.md`.
//!
//! A formula is checked and turned into Rust closures once, by a [`Compiler`].
//! Evaluating a [`Compiled`] formula then looks up no names and takes no locks.

mod compile;
mod eval;
mod parse;
mod project;
mod registry;
#[cfg(test)]
mod tests;

use std::collections::{BTreeSet, HashMap, HashSet};
use std::fmt;
use std::sync::Arc;

use indexmap::{IndexMap, IndexSet};

pub use self::eval::{Env, Fault, ItemId, Stack, State};
pub(crate) use self::project::check_project;
pub use self::registry::{Argument, Parameter, Registry, Returns};

use self::compile::{Attribute, Code, Lookup, Names};
use crate::error::suggestion;
use crate::load::Broken;
use crate::load::reader::{FUNCTIONS, RESERVED, valid_name};
use crate::model::{ModuleCall, Origin, Project, Scalar, Value, VarType};
use crate::module::{Entry, Module, Use};

/// What `item` means where a formula is written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    /// There is no item.
    NoItem,
    /// An item that is only known during a run, as in a draw's weight.
    AnyItem,
    /// The item that owns the modifier the formula is part of.
    Owner(ItemId),
}

/// The type of result a formula must have.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Expected {
    /// A number.
    Number,
    /// A boolean.
    Boolean,
    /// Text that is always one of these.
    Text(Vec<String>),
    /// A number or a boolean.
    NumberOrBoolean,
    /// Any type.
    Any,
}

impl Expected {
    /// What may be stored in a variable of this type.
    pub fn of(ty: &VarType) -> Self {
        match ty {
            VarType::Number => Expected::Number,
            VarType::Boolean => Expected::Boolean,
            VarType::Text { values } if !values.is_empty() => Expected::Text(values.clone()),
            VarType::Text { .. } | VarType::Invalid => Expected::Any,
        }
    }
}

/// The type of a compiled formula.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Type {
    /// A number.
    Number,
    /// A boolean.
    Boolean,
    /// Text, with every value it can have, in alphabetical order.
    Text(Vec<String>),
}

/// A formula that is ready to evaluate.
pub struct Compiled {
    ty: Type,
    /// The numbers that stand for the texts it can give.
    names: Names,
    code: Code,
}

impl Compiled {
    /// The type of the result.
    pub fn ty(&self) -> &Type {
        &self.ty
    }

    /// The value of the formula. See [`State`] for how to read it, or use
    /// [`Compiled::scalar`].
    pub fn eval(&self, env: &Env) -> Result<f64, Fault> {
        (self.code)(env)
    }

    /// The text that a result of [`Compiled::eval`] stands for.
    pub(crate) fn text(&self, value: f64) -> Option<&str> {
        self.names.text(value)
    }

    /// A result of [`Compiled::eval`] in its own type. A number that stands for
    /// no text of this formula gives an empty text.
    pub fn scalar(&self, value: f64) -> Scalar {
        match self.ty {
            Type::Number => Scalar::Number(value),
            Type::Boolean => Scalar::Boolean(value != 0.0),
            Type::Text(_) => Scalar::Text(self.text(value).unwrap_or_default().to_string()),
        }
    }
}

impl fmt::Debug for Compiled {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Compiled")
            .field("ty", &self.ty)
            .finish_non_exhaustive()
    }
}

/// Compiles the formulas of one project.
pub struct Compiler<'a> {
    project: &'a Project,
    registry: &'a Registry,
    /// Files that could not be read, whose names are therefore unknown.
    broken: HashSet<Broken>,
    /// Each text a formula can meet. Its position is the number that stands
    /// for it.
    texts: IndexSet<Arc<str>>,
    /// Which items have each tag.
    tags: IndexMap<&'a str, Arc<[bool]>>,
    attributes: IndexMap<&'a str, Attribute>,
    item_names: Arc<[String]>,
    tables: HashMap<&'a str, Arc<Lookup>>,
}

impl<'a> Compiler<'a> {
    /// A compiler for a valid project.
    pub fn new(project: &'a Project, registry: &'a Registry) -> Self {
        Self::with_broken(project, registry, HashSet::new())
    }

    fn with_broken(project: &'a Project, registry: &'a Registry, broken: HashSet<Broken>) -> Self {
        let mut compiler = Self {
            project,
            registry,
            broken,
            texts: IndexSet::new(),
            tags: IndexMap::new(),
            attributes: IndexMap::new(),
            item_names: project.items.keys().cloned().collect(),
            tables: HashMap::new(),
        };
        compiler.index_variables();
        compiler.index_items();
        compiler.index_tables();
        compiler
    }

    pub(crate) fn symbol(&mut self, text: &str) -> u32 {
        if let Some(index) = self.texts.get_index_of(text) {
            index as u32
        } else {
            self.texts.insert_full(Arc::from(text)).0 as u32
        }
    }

    fn index_variables(&mut self) {
        let project = self.project;
        for variable in project.variables.values() {
            if let VarType::Text { values } = &variable.ty {
                for value in values {
                    self.symbol(value);
                }
            }
            if let Some(Scalar::Text(text)) = &variable.start {
                self.symbol(text);
            }
        }
    }

    fn index_items(&mut self) {
        let project = self.project;
        let count = project.items.len();
        let mut tags: IndexMap<&str, Vec<bool>> = IndexMap::new();
        /// An [`Attribute`] while the items are still being read.
        struct Building {
            kind: compile::Kind,
            texts: BTreeSet<Arc<str>>,
            column: Vec<Option<f64>>,
        }
        let mut attributes: IndexMap<&str, Building> = IndexMap::new();
        for (index, item) in project.items.values().enumerate() {
            for tag in &item.tags {
                tags.entry(tag).or_insert_with(|| vec![false; count])[index] = true;
            }
            for (name, (value, _)) in &item.attrs {
                let (kind, number) = match value {
                    Scalar::Number(n) => (compile::Kind::Number, *n),
                    Scalar::Boolean(b) => (compile::Kind::Boolean, f64::from(u8::from(*b))),
                    Scalar::Text(text) => (compile::Kind::Text, f64::from(self.symbol(text))),
                };
                let attribute = attributes.entry(name).or_insert_with(|| Building {
                    kind,
                    texts: BTreeSet::new(),
                    column: vec![None; count],
                });
                // Reported when the project is checked.
                if attribute.kind != kind {
                    attribute.kind = compile::Kind::Mixed;
                }
                if let Scalar::Text(text) = value {
                    attribute.texts.insert(Arc::from(text.as_str()));
                }
                attribute.column[index] = Some(number);
            }
        }
        self.tags = tags
            .into_iter()
            .map(|(tag, has)| (tag, has.into()))
            .collect();
        self.attributes = attributes
            .into_iter()
            .map(|(name, building)| {
                let attribute = Attribute {
                    kind: building.kind,
                    texts: Arc::new(building.texts),
                    column: building.column.into(),
                };
                (name, attribute)
            })
            .collect();
    }

    fn index_tables(&mut self) {
        let project = self.project;
        for (name, table) in &project.tables {
            let lookup = Lookup::new(name, table, |text| self.symbol(text));
            self.tables.insert(name, Arc::new(lookup));
        }
    }

    /// The texts met so far, each at the number that stands for it.
    pub(crate) fn texts(&self) -> impl Iterator<Item = &str> {
        self.texts.iter().map(|text| &**text)
    }

    /// The state a run starts in: each variable's `start`, and empty
    /// collections.
    pub fn start_state(&mut self) -> State {
        let project = self.project;
        let variables = project
            .variables
            .values()
            .map(|variable| match &variable.start {
                Some(Scalar::Number(n)) => *n,
                Some(Scalar::Boolean(b)) => f64::from(u8::from(*b)),
                Some(Scalar::Text(text)) => f64::from(self.symbol(text)),
                None => 0.0,
            })
            .collect();
        State {
            variables,
            collections: vec![Vec::new(); project.collections.len()],
            stacks: Vec::new(),
        }
    }

    /// Checks and compiles a formula written where `item` means `scope` and a
    /// result of type `expected` is needed. The error lists what is wrong.
    pub fn compile(
        &mut self,
        source: &str,
        scope: Scope,
        expected: &Expected,
    ) -> Result<Compiled, Vec<String>> {
        let (compiled, errors) = compile::compile(self, source, scope, expected);
        match compiled {
            Some(compiled) if errors.is_empty() => Ok(compiled),
            _ if errors.is_empty() => Err(vec![
                "the type is unknown, since the project has errors".to_string(),
            ]),
            _ => Err(errors),
        }
    }

    /// [`Compiler::compile`] for any value a project holds, plain or not.
    pub fn compile_value(
        &mut self,
        value: &Value,
        scope: Scope,
        expected: &Expected,
    ) -> Result<Compiled, Vec<String>> {
        match value {
            Value::Formula(formula) => self.compile(&formula.source, scope, expected),
            Value::Boolean(b) => self.compile(&b.to_string(), scope, expected),
            Value::Number(n) => compile::constant(*n, expected).map_err(|error| vec![error]),
        }
    }

    /// Checks and compiles the use of a module in place `used`, where `item`
    /// means `scope`. The error lists what is wrong and where; it is empty if
    /// that depends on a file which could not be read.
    pub(crate) fn compile_call(
        &mut self,
        call: &ModuleCall,
        used: Use,
        scope: Scope,
    ) -> Result<CompiledCall, Vec<(Origin, String)>> {
        let name = call.module.name.as_str();
        let origin = &call.module.origin;
        let registry = self.registry;
        let usable = || registry.module_names(used);
        let found = registry.modules.get(name);
        let Some(found) = found.filter(|found| found.uses.contains(&used)) else {
            let message = if registry.modules.contains_key(name) {
                let place = match used {
                    Use::Effects => "in a 'do' list",
                    Use::Stacking => "for stacking",
                };
                format!("module '{name}' cannot be used {place}")
            } else {
                let hint = suggestion(name, usable());
                format!("no module called '{name}'{hint}")
            };
            // A name that no module can have is reported where it is read.
            let possible =
                valid_name(name) && !RESERVED.contains(&name) && !FUNCTIONS.contains(&name);
            let mut problems = Vec::from_iter(possible.then(|| (origin.clone(), message)));
            for (value, at) in call.with.values() {
                self.check_entry(value, at, scope, &mut problems);
            }
            return Err(problems);
        };

        let mut problems = Vec::new();
        let mut with = Vec::new();
        let mut complete = true;
        for (key, (value, at)) in &call.with {
            let Some(input) = found.inputs.iter().find(|input| input.name == *key) else {
                let names = found.inputs.iter().map(|input| input.name.as_str());
                let hint = suggestion(key, names);
                let message = format!("module '{name}' takes no '{key}'{hint}");
                problems.push((at.clone(), message));
                self.check_entry(value, at, scope, &mut problems);
                continue;
            };
            match self.compile_input(value, scope, input.ty) {
                (Some(value), errors) if errors.is_empty() => with.push(Entry {
                    name: key.clone(),
                    value,
                    origin: at.clone(),
                }),
                (_, errors) => {
                    complete = false;
                    problems.extend(errors.into_iter().map(|message| (at.clone(), message)));
                }
            }
        }
        for input in &found.inputs {
            if input.required && !call.with.contains_key(&input.name) {
                let message = format!("module '{name}' needs '{}' in 'with'", input.name);
                problems.push((origin.clone(), message));
            }
        }
        if !problems.is_empty() || !complete {
            return Err(problems);
        }
        Ok(CompiledCall {
            name: name.to_string(),
            module: found.module.clone(),
            origin: origin.clone(),
            with,
        })
    }

    /// Checks the formula of an entry of `with` that the module does not take.
    fn check_entry(
        &mut self,
        value: &Value,
        at: &Origin,
        scope: Scope,
        problems: &mut Vec<(Origin, String)>,
    ) {
        if let Value::Formula(formula) = value {
            let (_, errors) = compile::compile(self, &formula.source, scope, &Expected::Any);
            problems.extend(errors.into_iter().map(|message| (at.clone(), message)));
        }
    }

    /// Compiles an entry of `with` whose value must have type `parameter`.
    fn compile_input(
        &mut self,
        value: &Value,
        scope: Scope,
        parameter: Parameter,
    ) -> (Option<Compiled>, Vec<String>) {
        let expected = match parameter {
            Parameter::Number => Expected::Number,
            Parameter::Boolean => Expected::Boolean,
            Parameter::Text => Expected::Any,
        };
        let (compiled, mut errors) = match value {
            Value::Formula(formula) => compile::compile(self, &formula.source, scope, &expected),
            plain => match self.compile_value(plain, scope, &expected) {
                Ok(compiled) => (Some(compiled), Vec::new()),
                Err(errors) => (None, errors),
            },
        };
        // Any type is let through above for a text, since no list of texts is needed.
        if parameter == Parameter::Text
            && errors.is_empty()
            && compiled
                .as_ref()
                .is_some_and(|c| !matches!(c.ty, Type::Text(_)))
        {
            errors.push("this needs text".to_string());
        }
        (compiled, errors)
    }
}

/// A use of a module that is ready to run.
pub(crate) struct CompiledCall {
    pub name: String,
    pub module: Arc<dyn Module>,
    /// Where the module was named.
    pub origin: Origin,
    pub with: Vec<Entry>,
}
