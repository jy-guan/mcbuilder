//! Formulas: how to parse them, check their types and evaluate them. See "Formulas" in
//! `docs/FORMAT.md`.
//!
//! A [`Compiler`] checks a formula and turns it into Rust closures once. To evaluate a [`Compiled`]
//! formula then looks up no names and takes no locks.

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
use crate::module::{Entry, Input, Leaf, Module, Shape, Tree, Use};
use crate::project::{ModuleCall, Origin, Project, Scalar, Setting, SettingKind, Value, VarType};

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

/// Where each item keeps the counter called `name` among its counters.
pub(crate) fn counter_slots(project: &Project, name: &str) -> Arc<[Option<usize>]> {
    let items = project.items.values();
    items.map(|item| item.counters.get_index_of(name)).collect()
}

/// The counters of a new copy of each item, all padded to the same length.
pub(crate) fn new_counters(project: &Project) -> Vec<Vec<f64>> {
    let items = project.items.values();
    let stride = items.clone().map(|item| item.counters.len()).max();
    items
        .map(|item| {
            let mut counters: Vec<f64> = item.counters.values().map(|&(start, _)| start).collect();
            counters.resize(stride.unwrap_or(0), 0.0);
            counters
        })
        .collect()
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
    /// For each counter name, where each item keeps it among its counters.
    counters: IndexMap<&'a str, Arc<[Option<usize>]>>,
    item_names: Arc<[String]>,
    tables: HashMap<&'a str, Arc<Lookup>>,
}

impl<'a> Compiler<'a> {
    /// A compiler for a valid project.
    pub fn new(project: &'a Project, registry: &'a Registry) -> Self {
        Self::with_broken(project, registry, HashSet::new())
    }

    /// A compiler in which each of `texts` has the number of its place, as in the model that was
    /// built with those texts.
    pub(crate) fn seeded(project: &'a Project, registry: &'a Registry, texts: &[String]) -> Self {
        let texts = texts.iter().map(|text| Arc::from(text.as_str())).collect();
        Self::indexed(project, registry, HashSet::new(), texts)
    }

    fn with_broken(project: &'a Project, registry: &'a Registry, broken: HashSet<Broken>) -> Self {
        Self::indexed(project, registry, broken, IndexSet::new())
    }

    fn indexed(
        project: &'a Project,
        registry: &'a Registry,
        broken: HashSet<Broken>,
        texts: IndexSet<Arc<str>>,
    ) -> Self {
        let mut compiler = Self {
            project,
            registry,
            broken,
            texts,
            tags: IndexMap::new(),
            attributes: IndexMap::new(),
            counters: project
                .items
                .values()
                .flat_map(|item| item.counters.keys())
                .map(|name| (name.as_str(), counter_slots(project, name)))
                .collect(),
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

    /// The state at the start of a run: the `start` of each variable and collection, with the
    /// counters of each copy at their start values.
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
        // Unknown names are reported when the project is loaded.
        let collections: Vec<Vec<ItemId>> = project
            .collections
            .values()
            .map(|collection| {
                let held = collection.start.iter().filter_map(|(item, number)| {
                    let id = ItemId(project.items.get_index_of(&item.name)?);
                    Some(std::iter::repeat_n(id, *number as usize))
                });
                held.flatten().collect()
            })
            .collect();
        let new = new_counters(project);
        let stride = new.first().map_or(0, Vec::len);
        let counters = if stride == 0 {
            Vec::new()
        } else {
            let of = |held: &Vec<ItemId>| {
                let counters = held.iter().flat_map(|item| &new[item.0]);
                counters.copied().collect()
            };
            collections.iter().map(of).collect()
        };
        State {
            variables,
            collections,
            stacks: Vec::new(),
            counters,
            stride,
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

    /// Checks and compiles the use of a module in place `used`, where `item` means `scope` and a
    /// chance node has `outcomes`. The error lists what is wrong and where. It is empty if that
    /// depends on a file which could not be read.
    pub(crate) fn compile_call(
        &mut self,
        call: &ModuleCall,
        used: Use,
        scope: Scope,
        outcomes: &[&str],
    ) -> Result<CompiledCall, Vec<(Origin, String)>> {
        let name = call.module.name.as_str();
        let origin = &call.module.origin;
        let registry = self.registry;
        let found = registry.modules.get(name);
        let mut build = Building {
            scope,
            outcomes,
            leaves: Vec::new(),
            problems: Vec::new(),
            complete: true,
        };
        let Some(found) = found.filter(|found| found.uses.contains(&used)) else {
            let message = if registry.modules.contains_key(name) {
                let place = match used {
                    Use::Effects => "in a 'do' list",
                    Use::Chance => "at a chance node",
                    Use::Stacking => "for stacking",
                };
                format!("module '{name}' cannot be used {place}")
            } else {
                let hint = suggestion(name, registry.usable(used).map(|(name, _)| name));
                format!("no module called '{name}'{hint}")
            };
            // A name that no module can have is reported where it is read.
            let possible =
                valid_name(name) && !RESERVED.contains(&name) && !FUNCTIONS.contains(&name);
            build
                .problems
                .extend(possible.then(|| (origin.clone(), message)));
            for setting in call.with.values() {
                self.check_unknown(setting, &mut build);
            }
            return Err(build.problems);
        };

        let mut with = Vec::new();
        for (key, setting) in &call.with {
            let Some(input) = found.inputs.iter().find(|input| input.name == *key) else {
                let names = found.inputs.iter().map(|input| input.name.as_str());
                let hint = suggestion(key, names);
                let message = format!("module '{name}' takes no '{key}'{hint}");
                build.problems.push((setting.origin.clone(), message));
                self.check_unknown(setting, &mut build);
                continue;
            };
            if let Some(tree) = self.compile_setting(setting, &input.shape, &mut build) {
                with.push(Entry {
                    name: key.clone(),
                    tree,
                });
            }
        }
        for input in &found.inputs {
            if input.required && !call.with.contains_key(&input.name) {
                let message = format!("module '{name}' needs '{}' in 'with'", input.name);
                build.problems.push((origin.clone(), message));
            }
        }
        if !build.problems.is_empty() || !build.complete {
            return Err(build.problems);
        }
        Ok(CompiledCall {
            name: name.to_string(),
            module: found.module.clone(),
            origin: origin.clone(),
            with,
            leaves: build.leaves,
        })
    }

    /// Checks and compiles what must have `shape`. `None` if something in it
    /// is wrong.
    fn compile_setting(
        &mut self,
        setting: &Setting,
        shape: &Shape,
        build: &mut Building,
    ) -> Option<Tree> {
        let at = &setting.origin;
        match (shape, &setting.kind) {
            (Shape::Value(parameter), SettingKind::Value(value)) => {
                match self.compile_input(value, build.scope, *parameter) {
                    (Some(value), errors) if errors.is_empty() => {
                        build.leaves.push(Leaf {
                            value,
                            origin: at.clone(),
                        });
                        Some(Tree::Value(build.leaves.len() - 1))
                    }
                    (_, errors) => {
                        build.complete = false;
                        let errors = errors.into_iter().map(|message| (at.clone(), message));
                        build.problems.extend(errors);
                        None
                    }
                }
            }
            (Shape::Outcome, SettingKind::Value(Value::Formula(name))) => {
                build.outcome(&name.source, at)?;
                Some(Tree::Outcome(name.source.clone()))
            }
            (Shape::List(inner), SettingKind::List(items)) => {
                let trees: Vec<_> = items
                    .iter()
                    .map(|item| self.compile_setting(item, inner, build))
                    .collect();
                trees.into_iter().collect::<Option<_>>().map(Tree::List)
            }
            (Shape::Map(inner) | Shape::Outcomes(inner), SettingKind::Map(map)) => {
                let entries: Vec<_> = map
                    .iter()
                    .map(|(key, value)| {
                        let known = match shape {
                            Shape::Outcomes(_) => build.outcome(key, &value.origin),
                            _ => Some(()),
                        };
                        let tree = self.compile_setting(value, inner, build);
                        known.and(tree).map(|tree| Entry {
                            name: key.clone(),
                            tree,
                        })
                    })
                    .collect();
                entries.into_iter().collect::<Option<_>>().map(Tree::Map)
            }
            (Shape::Fields(fields), SettingKind::Map(map)) => {
                let entries = self.compile_fields(map, fields, build);
                let mut missing = false;
                for field in fields {
                    if field.required && !map.contains_key(&field.name) {
                        let message = format!("missing field '{}'", field.name);
                        build.problems.push((at.clone(), message));
                        missing = true;
                    }
                }
                entries.filter(|_| !missing).map(Tree::Map)
            }
            (Shape::OneOf(choices), SettingKind::Map(map)) => {
                let known = map
                    .keys()
                    .filter(|key| choices.iter().any(|c| c.name == **key));
                let known = known.count();
                let entries = self.compile_fields(map, choices, build);
                // With none known and another given, that one is reported.
                if known > 1 || map.is_empty() {
                    let names: Vec<String> =
                        choices.iter().map(|c| format!("'{}'", c.name)).collect();
                    let message = format!("needs exactly one of {}", names.join(" or "));
                    build.problems.push((at.clone(), message));
                    return None;
                }
                entries.filter(|_| known == 1).map(Tree::Map)
            }
            (shape, _) => {
                let wanted = match shape {
                    Shape::Value(Parameter::Number) => "a number or a formula",
                    Shape::Value(Parameter::Boolean) => "true, false or a formula",
                    Shape::Value(Parameter::Text) => "text",
                    Shape::Outcome => "the name of an outcome",
                    Shape::List(_) => "a list",
                    _ => "a mapping",
                };
                let found = match &setting.kind {
                    SettingKind::List(_) => "a list",
                    SettingKind::Map(_) => "a mapping",
                    SettingKind::Value(Value::Number(_)) => "a number",
                    SettingKind::Value(Value::Boolean(_)) => "a boolean",
                    SettingKind::Value(Value::Formula(_)) => "text",
                };
                let message = format!("expected {wanted}, found {found}");
                build.problems.push((at.clone(), message));
                None
            }
        }
    }

    /// The fields of a mapping whose keys are those of `fields`.
    fn compile_fields(
        &mut self,
        map: &IndexMap<String, Setting>,
        fields: &[Input],
        build: &mut Building,
    ) -> Option<Vec<Entry>> {
        let entries: Vec<_> = map
            .iter()
            .map(|(key, value)| {
                let Some(field) = fields.iter().find(|field| field.name == *key) else {
                    let hint = suggestion(key, fields.iter().map(|f| f.name.as_str()));
                    let message = format!("unknown field '{key}'{hint}");
                    build.problems.push((value.origin.clone(), message));
                    self.check_unknown(value, build);
                    return None;
                };
                let tree = self.compile_setting(value, &field.shape, build)?;
                Some(Entry {
                    name: key.clone(),
                    tree,
                })
            })
            .collect();
        entries.into_iter().collect()
    }

    /// Checks the formulas of what the module does not take. A name of an
    /// outcome may well be meant as one.
    fn check_unknown(&mut self, setting: &Setting, build: &mut Building) {
        match &setting.kind {
            SettingKind::Value(Value::Formula(formula)) => {
                if build.outcomes.contains(&formula.source.as_str()) {
                    return;
                }
                let (_, errors) =
                    compile::compile(self, &formula.source, build.scope, &Expected::Any);
                let at = &setting.origin;
                let errors = errors.into_iter().map(|message| (at.clone(), message));
                build.problems.extend(errors);
            }
            SettingKind::Value(_) => {}
            SettingKind::List(items) => {
                for item in items {
                    self.check_unknown(item, build);
                }
            }
            SettingKind::Map(map) => {
                for value in map.values() {
                    self.check_unknown(value, build);
                }
            }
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

/// What [`Compiler::compile_call`] has gathered so far.
struct Building<'a> {
    scope: Scope,
    /// Those of the chance node. There are none elsewhere.
    outcomes: &'a [&'a str],
    leaves: Vec<Leaf>,
    problems: Vec<(Origin, String)>,
    /// Whether every formula compiled. One may fail without a problem to
    /// report, if a file could not be read.
    complete: bool,
}

impl Building<'_> {
    /// Reports a name that is not an outcome of the node.
    fn outcome(&mut self, name: &str, at: &Origin) -> Option<()> {
        if self.outcomes.contains(&name) {
            return Some(());
        }
        let hint = suggestion(name, self.outcomes.iter().copied());
        let message = format!("this node has no outcome '{name}'{hint}");
        self.problems.push((at.clone(), message));
        None
    }
}

/// A use of a module that is ready to run.
pub(crate) struct CompiledCall {
    pub name: String,
    pub module: Arc<dyn Module>,
    /// Where the module was named.
    pub origin: Origin,
    pub with: Vec<Entry>,
    /// The formulas of `with`.
    pub leaves: Vec<Leaf>,
}
