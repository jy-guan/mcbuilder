//! Checks the types of a parsed formula and turns it into closures.
//!
//! It reports every problem that it can find independently of the others. A part may be wrong, or
//! depend on a file that could not be read. Such a part has the type [`Ty::Unknown`]. Every check
//! accepts that type, so that one mistake is not reported twice.

use std::collections::BTreeSet;
use std::sync::Arc;

use super::eval::{Env, Fault};
use super::parse::{self, Expr, Op};
use super::registry::{Argument, Function, Parameter, Returns};
use super::{Compiled, Compiler, Expected, Scope, Type};
use crate::error::suggestion;
use crate::load::reader::FUNCTIONS;
use crate::load::{Broken, Kind as FileKind};
use crate::project::{Scalar, Table, TableKey, VarType};

/// A compiled part of a formula.
pub(super) type Code = Box<dyn Fn(&Env) -> Result<f64, Fault> + Send + Sync>;

type Texts = Arc<BTreeSet<Arc<str>>>;

/// The type of a part of a formula.
#[derive(Clone)]
enum Ty {
    Number,
    Boolean,
    /// Text, with every value it can have.
    Text(Texts),
    Unknown,
}

impl Ty {
    fn shown(&self) -> &'static str {
        match self {
            Ty::Number => "a number",
            Ty::Boolean => "a boolean",
            Ty::Text(_) => "text",
            Ty::Unknown => "unknown",
        }
    }

    fn one(text: &str) -> Ty {
        Ty::Text(Arc::new(BTreeSet::from([Arc::from(text)])))
    }
}

/// The numbers that stand for some texts.
#[derive(Default)]
pub(super) struct Names(Vec<(u32, Arc<str>)>);

impl Names {
    pub fn text(&self, value: f64) -> Option<&str> {
        let found = self
            .0
            .binary_search_by(|(symbol, _)| f64::from(*symbol).total_cmp(&value));
        found.ok().map(|index| &*self.0[index].1)
    }
}

/// The type of an attribute across the items that have it.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    Number,
    Boolean,
    Text,
    /// Not the same on every item.
    Mixed,
}

pub(super) struct Attribute {
    pub kind: Kind,
    /// The values, if it is text.
    pub texts: Texts,
    /// Its value on each item that has it.
    pub column: Arc<[Option<f64>]>,
}

/// A table in an order that makes a search fast.
pub(super) struct Lookup {
    name: String,
    /// Sorted by key.
    numbers: Vec<(f64, f64)>,
    /// Sorted by the number that stands for the key.
    texts: Vec<(u32, f64)>,
    text_keys: Vec<String>,
}

/// Makes -0 the same key as 0.
fn key(number: f64) -> f64 {
    number + 0.0
}

impl Lookup {
    pub fn new(name: &str, table: &Table, mut symbol: impl FnMut(&str) -> u32) -> Self {
        let mut numbers = Vec::new();
        let mut texts = Vec::new();
        let mut text_keys = Vec::new();
        for (entry, value) in &table.entries {
            match entry {
                TableKey::Number(n) => numbers.push((key(*n), *value)),
                TableKey::Text(text) => {
                    texts.push((symbol(text), *value));
                    text_keys.push(text.clone());
                }
            }
        }
        numbers.sort_by(|a, b| a.0.total_cmp(&b.0));
        texts.sort_by_key(|entry| entry.0);
        Self {
            name: name.to_string(),
            numbers,
            texts,
            text_keys,
        }
    }

    fn number(&self, number: f64) -> Option<f64> {
        let number = key(number);
        let found = self
            .numbers
            .binary_search_by(|entry| entry.0.total_cmp(&number));
        found.ok().map(|index| self.numbers[index].1)
    }

    fn text(&self, symbol: f64) -> Option<f64> {
        let found = self
            .texts
            .binary_search_by(|entry| f64::from(entry.0).total_cmp(&symbol));
        found.ok().map(|index| self.texts[index].1)
    }
}

/// A part of a formula: its type, and its code.
struct Term {
    ty: Ty,
    code: Code,
}

impl Term {
    fn new(ty: Ty, code: impl Fn(&Env) -> Result<f64, Fault> + Send + Sync + 'static) -> Self {
        Self {
            ty,
            code: Box::new(code),
        }
    }

    /// Stands in for a part that cannot be compiled. It is never run, since a
    /// formula with such a part is not returned.
    fn unusable(ty: Ty) -> Self {
        Self::new(ty, |_| Err(Fault::new("this formula has errors")))
    }

    fn unknown() -> Self {
        Self::unusable(Ty::Unknown)
    }

    fn constant(ty: Ty, value: f64) -> Self {
        Self::new(ty, move |_| Ok(value))
    }
}

fn finite(value: f64) -> Result<f64, Fault> {
    if value.is_finite() {
        Ok(value)
    } else {
        Err(Fault::new("the result is too large to represent"))
    }
}

fn truth(value: bool) -> f64 {
    f64::from(u8::from(value))
}

fn item(env: &Env) -> Result<usize, Fault> {
    env.item
        .map(|item| item.0)
        .ok_or_else(|| Fault::new("there is no item here"))
}

/// A plain number where a formula is allowed.
pub(super) fn constant(number: f64, expected: &Expected) -> Result<Compiled, String> {
    if !matches!(
        expected,
        Expected::Number | Expected::NumberOrBoolean | Expected::Any
    ) {
        return Err(format!("this needs {}, not a number", wanted(expected)));
    }
    if !number.is_finite() {
        return Err("this number is not finite".to_string());
    }
    Ok(Compiled {
        ty: Type::Number,
        names: Names::default(),
        code: Term::constant(Ty::Number, number).code,
    })
}

fn wanted(expected: &Expected) -> String {
    match expected {
        Expected::Number => "a number".to_string(),
        Expected::Boolean => "true or false".to_string(),
        Expected::Text(values) => format!("one of {}", quoted(values.iter().map(String::as_str))),
        Expected::NumberOrBoolean => "a number or a boolean".to_string(),
        Expected::Any => "a value".to_string(),
    }
}

fn quoted<'a>(texts: impl Iterator<Item = &'a str>) -> String {
    let texts: Vec<String> = texts.map(|text| format!("'{text}'")).collect();
    texts.join(", ")
}

/// The formula, if its type is known, and what is wrong with it.
pub(super) fn compile(
    compiler: &mut Compiler,
    source: &str,
    scope: Scope,
    expected: &Expected,
) -> (Option<Compiled>, Vec<String>) {
    let expression = match parse::parse(source) {
        Ok(expression) => expression,
        Err(error) => return (None, vec![error]),
    };
    let mut check = Check {
        compiler,
        scope,
        errors: Vec::new(),
    };
    let term = check.term(&expression);
    check.result(&term.ty, expected);
    // Such as both sides of `<` being text.
    check.errors.dedup();
    let (ty, names) = match term.ty {
        Ty::Number => (Type::Number, Names::default()),
        Ty::Boolean => (Type::Boolean, Names::default()),
        Ty::Text(texts) => {
            let names = check.names(&texts);
            let texts = texts.iter().map(|text| text.to_string()).collect();
            (Type::Text(texts), names)
        }
        Ty::Unknown => return (None, check.errors),
    };
    let compiled = Compiled {
        ty,
        names,
        code: term.code,
    };
    (Some(compiled), check.errors)
}

struct Check<'c, 'a> {
    compiler: &'c mut Compiler<'a>,
    scope: Scope,
    errors: Vec<String>,
}

impl Check<'_, '_> {
    fn error(&mut self, message: impl Into<String>) {
        self.errors.push(message.into());
    }

    fn fail(&mut self, message: impl Into<String>) -> Term {
        self.error(message);
        Term::unknown()
    }

    /// Whether every file of this kind was read, so that an unknown name is
    /// really unknown.
    fn complete(&self, kind: FileKind) -> bool {
        !self.compiler.broken.contains(&Broken::Kind(kind))
    }

    fn names(&mut self, texts: &Texts) -> Names {
        let mut names: Vec<(u32, Arc<str>)> = texts
            .iter()
            .map(|text| (self.compiler.symbol(text), text.clone()))
            .collect();
        names.sort_by_key(|entry| entry.0);
        Names(names)
    }

    fn result(&mut self, ty: &Ty, expected: &Expected) {
        let fits = match (ty, expected) {
            (Ty::Unknown, _) | (_, Expected::Any) => true,
            (Ty::Number, Expected::Number | Expected::NumberOrBoolean) => true,
            (Ty::Boolean, Expected::Boolean | Expected::NumberOrBoolean) => true,
            (Ty::Text(texts), Expected::Text(values)) => {
                let extra = texts
                    .iter()
                    .find(|text| !values.iter().any(|v| **v == ***text));
                if let Some(text) = extra {
                    let hint = suggestion(text, values.iter().map(String::as_str));
                    let wanted = wanted(expected);
                    self.error(format!("this needs {wanted}, but can be '{text}'{hint}"));
                }
                true
            }
            _ => false,
        };
        if !fits {
            let wanted = wanted(expected);
            let found = ty.shown();
            self.error(format!(
                "this needs {wanted}, but the formula gives {found}"
            ));
        }
    }

    // Kept small, as are the functions it calls, since it recurses as deeply
    // as the formula nests.
    fn term(&mut self, expression: &Expr) -> Term {
        match expression {
            Expr::Number(n) => Term::constant(Ty::Number, *n),
            Expr::Boolean(b) => Term::constant(Ty::Boolean, truth(*b)),
            Expr::Text(text) => self.text(text),
            Expr::Name(name) => self.name(name),
            Expr::Attr(value, attribute) => self.attribute(value, attribute),
            Expr::Index(table, key) => self.index(table, key),
            Expr::Call(name, arguments) => self.call(name, arguments),
            Expr::Not(value) => self.not(value),
            Expr::Negate(value) => self.negate(value),
            Expr::Binary(op, left, right) => self.binary(*op, left, right),
        }
    }

    fn text(&mut self, text: &str) -> Term {
        let symbol = self.compiler.symbol(text);
        Term::constant(Ty::one(text), f64::from(symbol))
    }

    fn name(&mut self, name: &str) -> Term {
        let project = self.compiler.project;
        if name == "item" {
            return if self.scope == Scope::NoItem {
                self.fail("there is no item here, so 'item' cannot be used")
            } else {
                self.fail(
                    "'item' cannot be used on its own: read an attribute, as in item.cost, \
                     or test a tag with tagged(item, 'name')",
                )
            };
        }
        if let Some((index, _, variable)) = project.variables.get_full(name) {
            let ty = match &variable.ty {
                VarType::Number => Ty::Number,
                VarType::Boolean => Ty::Boolean,
                VarType::Text { values } if !values.is_empty() => Ty::Text(Arc::new(
                    values.iter().map(|v| Arc::from(v.as_str())).collect(),
                )),
                VarType::Text { .. } | VarType::Invalid => Ty::Unknown,
            };
            return Term::new(ty, move |env| Ok(env.state.variables[index]));
        }
        if project.collections.contains_key(name) {
            return self.fail(format!(
                "'{name}' is a collection, not a value: count its items with count({name})"
            ));
        }
        if project.tables.contains_key(name) {
            return self.fail(format!(
                "'{name}' is a table: look up a key, as in {name}[key]"
            ));
        }
        // A variable may share a function's name, such as `floor`.
        let is_function =
            FUNCTIONS.contains(&name) || self.compiler.registry.functions.contains_key(name);
        if is_function && self.complete(FileKind::State) {
            return self.fail(format!("'{name}' is a function: write {name}(...)"));
        }
        self.unknown_name(name, "variable", project.variables.keys())
    }

    /// Reports a name that should have been declared in a state file.
    fn unknown_name<'n>(
        &mut self,
        name: &str,
        what: &str,
        known: impl Iterator<Item = &'n String>,
    ) -> Term {
        if self.complete(FileKind::State) {
            let hint = suggestion(name, known.map(String::as_str));
            self.error(format!("no {what} called '{name}'{hint}"));
        }
        Term::unknown()
    }

    fn attribute(&mut self, value: &Expr, name: &str) -> Term {
        if !matches!(value, Expr::Name(word) if word == "item") {
            // Any mistake inside is still worth a report.
            if !matches!(value, Expr::Name(_)) {
                self.term(value);
            }
            return self.fail(format!(
                "'.{name}' can only follow 'item', as in item.{name}"
            ));
        }
        let owner = match self.scope {
            Scope::NoItem => {
                return self.fail(format!(
                    "there is no item here, so 'item.{name}' cannot be used"
                ));
            }
            Scope::AnyItem => None,
            Scope::Owner(item) => Some(item),
        };
        let project = self.compiler.project;
        let counter = self.compiler.counters.get(name).cloned();
        if let Some(owner) = owner
            && let Some((owner_name, item)) = project.items.get_index(owner.0)
            && !item.attrs.contains_key(name)
            && !item.counters.contains_key(name)
        {
            let what = if counter.is_some() {
                "counter"
            } else {
                "attribute"
            };
            let known = item.attrs.keys().chain(item.counters.keys());
            let hint = suggestion(name, known.map(String::as_str));
            return self.fail(format!("'{owner_name}' has no {what} '{name}'{hint}"));
        }
        // A name that is both is reported when the project is checked.
        if let Some(slots) = counter
            && !self.compiler.attributes.contains_key(name)
        {
            return self.counter(name, slots);
        }
        let Some(attribute) = self.compiler.attributes.get(name) else {
            if self.complete(FileKind::Items) {
                let known = self.compiler.attributes.keys().copied();
                let hint = suggestion(name, known);
                self.error(format!("no item has an attribute '{name}'{hint}"));
            }
            return Term::unknown();
        };
        let column = attribute.column.clone();
        let ty = match attribute.kind {
            Kind::Number => Ty::Number,
            Kind::Boolean => Ty::Boolean,
            Kind::Mixed => Ty::Unknown,
            Kind::Text => match owner.and_then(|owner| project.items.get_index(owner.0)) {
                Some((_, item)) => match item.attrs.get(name) {
                    Some((Scalar::Text(text), _)) => Ty::one(text),
                    _ => Ty::Unknown,
                },
                // Items in a file that was not read may have other texts.
                None if self.complete(FileKind::Items) => Ty::Text(attribute.texts.clone()),
                None => Ty::Unknown,
            },
        };
        let name = name.to_string();
        let items = self.compiler.item_names.clone();
        Term::new(ty, move |env| {
            let index = item(env)?;
            column.get(index).copied().flatten().ok_or_else(|| {
                let item = items.get(index).map_or("?", String::as_str);
                Fault::new(format!("item '{item}' has no attribute '{name}'"))
            })
        })
    }

    fn counter(&mut self, name: &str, slots: Arc<[Option<usize>]>) -> Term {
        let name = name.to_string();
        let items = self.compiler.item_names.clone();
        Term::new(Ty::Number, move |env| {
            let index = item(env)?;
            let slot = slots.get(index).copied().flatten();
            let value = slot.and_then(|slot| env.counters.get(slot));
            value.copied().ok_or_else(|| {
                let item = items.get(index).map_or("?", String::as_str);
                Fault::new(format!("item '{item}' has no counter '{name}'"))
            })
        })
    }

    fn index(&mut self, table: &Expr, key: &Expr) -> Term {
        let lookup = self.table(table);
        let key_term = self.term(key);
        if matches!(key_term.ty, Ty::Boolean) {
            return self.fail("a table key must be a number or text, not a boolean");
        }
        let Some(lookup) = lookup else {
            return Term::unknown();
        };
        match key_term.ty {
            Ty::Number => self.number_key(lookup, key, key_term.code),
            Ty::Text(texts) => self.text_key(lookup, &texts, key_term.code),
            Ty::Boolean | Ty::Unknown => Term::unusable(Ty::Number),
        }
    }

    /// The table before a `[`, if it is one.
    fn table(&mut self, table: &Expr) -> Option<Arc<Lookup>> {
        let Expr::Name(name) = table else {
            self.term(table);
            self.error("only a table can be followed by '['");
            return None;
        };
        let project = self.compiler.project;
        if let Some(lookup) = self.compiler.tables.get(name.as_str()) {
            return Some(lookup.clone());
        }
        if project.variables.contains_key(name) || project.collections.contains_key(name) {
            self.error(format!("'{name}' is not a table, so '[' cannot follow it"));
        } else if name == "item" {
            self.error("'item' is not a table: read an attribute, as in item.cost");
        } else {
            self.unknown_name(name, "table", project.tables.keys());
        }
        None
    }

    fn number_key(&mut self, lookup: Arc<Lookup>, key: &Expr, code: Code) -> Term {
        let literal = match key {
            Expr::Number(n) => Some(*n),
            Expr::Negate(value) => match **value {
                Expr::Number(n) => Some(-n),
                _ => None,
            },
            _ => None,
        };
        let name = &lookup.name;
        if lookup.numbers.is_empty() {
            return self.fail(format!("table '{name}' has no number keys"));
        }
        if let Some(n) = literal
            && lookup.number(n).is_none()
        {
            return self.fail(format!("table '{name}' has no key {n}"));
        }
        Term::new(Ty::Number, move |env| {
            let key = code(env)?;
            lookup
                .number(key)
                .ok_or_else(|| Fault::new(format!("table '{}' has no key {key}", lookup.name)))
        })
    }

    fn text_key(&mut self, lookup: Arc<Lookup>, texts: &Texts, code: Code) -> Term {
        let found = texts
            .iter()
            .any(|text| lookup.text_keys.iter().any(|key| **key == **text));
        if !found {
            let name = &lookup.name;
            let shown = quoted(texts.iter().map(|text| &**text));
            let message = match texts.first() {
                Some(only) if texts.len() == 1 => {
                    let known = lookup.text_keys.iter().map(String::as_str);
                    let hint = suggestion(only, known);
                    format!("table '{name}' has no key {shown}{hint}")
                }
                _ => format!("table '{name}' has none of the keys {shown}"),
            };
            return self.fail(message);
        }
        let names = self.names(texts);
        Term::new(Ty::Number, move |env| {
            let key = code(env)?;
            lookup.text(key).ok_or_else(|| {
                let text = names.text(key).unwrap_or("?");
                Fault::new(format!("table '{}' has no key '{text}'", lookup.name))
            })
        })
    }

    fn call(&mut self, name: &str, arguments: &[Expr]) -> Term {
        match name {
            "count" => self.count(arguments),
            // Items without the value are left out of all three, and none gives 0.
            "sum" => self.over("sum", arguments, |total, value| {
                total.unwrap_or(0.0) + value
            }),
            "highest" => self.over("highest", arguments, |best, value| {
                best.map_or(value, |best| best.max(value))
            }),
            "lowest" => self.over("lowest", arguments, |best, value| {
                best.map_or(value, |best| best.min(value))
            }),
            "tagged" => self.tagged(arguments),
            "if" => self.choose(arguments),
            "min" => self.extreme(name, arguments, f64::min),
            "max" => self.extreme(name, arguments, f64::max),
            "floor" => self.floor(arguments),
            _ => self.registered(name, arguments),
        }
    }

    /// Reports a wrong number of values.
    fn arity(&mut self, name: &str, arguments: &[Expr], needed: usize) -> bool {
        let given = arguments.len();
        if given != needed {
            let values = if needed == 1 { "value" } else { "values" };
            self.error(format!("'{name}' needs {needed} {values}, not {given}"));
        }
        given == needed
    }

    /// Checks values that cannot be used, for mistakes inside them.
    fn discard(&mut self, arguments: &[Expr]) -> Term {
        for argument in arguments {
            self.term(argument);
        }
        Term::unknown()
    }

    /// The position of the collection named by the first value of `function`.
    fn collection(&mut self, function: &str, argument: &Expr) -> Option<usize> {
        let Expr::Name(name) = argument else {
            self.error(format!(
                "the first value of '{function}' must be the name of a collection"
            ));
            return None;
        };
        let project = self.compiler.project;
        let index = project.collections.get_index_of(name);
        if index.is_none() {
            if project.variables.contains_key(name) || project.tables.contains_key(name) {
                self.error(format!("'{name}' is not a collection"));
            } else {
                self.unknown_name(name, "collection", project.collections.keys());
            }
        }
        index
    }

    /// The text written as a tag or attribute name.
    fn literal<'e>(&mut self, function: &str, argument: &'e Expr) -> Option<&'e str> {
        match argument {
            Expr::Text(text) => Some(text),
            _ => {
                self.error(format!(
                    "the second value of '{function}' must be a name in quotes, such as 'crit'"
                ));
                None
            }
        }
    }

    /// Which items have a tag.
    fn tag(&mut self, function: &str, argument: &Expr) -> Option<Arc<[bool]>> {
        let tag = self.literal(function, argument)?;
        let found = self.compiler.tags.get(tag).cloned();
        if found.is_none() && self.complete(FileKind::Items) {
            let hint = suggestion(tag, self.compiler.tags.keys().copied());
            self.error(format!("no item has the tag '{tag}'{hint}"));
        }
        found
    }

    fn count(&mut self, arguments: &[Expr]) -> Term {
        let (collection, tag) = match arguments {
            [collection] => (self.collection("count", collection), None),
            [collection, tag] => {
                let collection = self.collection("count", collection);
                (collection, Some(self.tag("count", tag)))
            }
            _ => {
                let given = arguments.len();
                return self.fail(format!("'count' needs 1 or 2 values, not {given}"));
            }
        };
        match (collection, tag) {
            (Some(index), None) => Term::new(Ty::Number, move |env| {
                Ok(env.state.collections[index].len() as f64)
            }),
            (Some(index), Some(Some(has))) => Term::new(Ty::Number, move |env| {
                let items = env.state.collections[index].iter();
                let tagged = items.filter(|item| has.get(item.0) == Some(&true));
                Ok(tagged.count() as f64)
            }),
            _ => Term::unusable(Ty::Number),
        }
    }

    /// `sum`, `highest` or `lowest`: the values of an attribute or counter among the items of a
    /// collection. `fold` combines them in order, and gets nothing before the first. With no values
    /// the result is 0.
    fn over(
        &mut self,
        function: &'static str,
        arguments: &[Expr],
        fold: impl Fn(Option<f64>, f64) -> f64 + Send + Sync + Copy + 'static,
    ) -> Term {
        if !self.arity(function, arguments, 2) {
            return Term::unknown();
        }
        let collection = self.collection(function, &arguments[0]);
        if let Expr::Text(name) = &arguments[1]
            && !self.compiler.attributes.contains_key(name.as_str())
            && let Some(slots) = self.compiler.counters.get(name.as_str()).cloned()
        {
            return match collection {
                Some(index) => Term::new(Ty::Number, move |env| {
                    let items = env.state.collections[index].iter().enumerate();
                    // Items without the counter are left out.
                    let values = items.filter_map(|(place, item)| {
                        let slot = slots.get(item.0).copied().flatten()?;
                        env.state.counters_at(index, place).get(slot)
                    });
                    let result = values.fold(None, |found, &value| Some(fold(found, value)));
                    finite(result.unwrap_or(0.0))
                }),
                None => Term::unusable(Ty::Number),
            };
        }
        let column = self.numbers(function, &arguments[1]);
        match (collection, column) {
            (Some(index), Some(column)) => Term::new(Ty::Number, move |env| {
                let items = env.state.collections[index].iter();
                // Items without the attribute are left out.
                let values = items.filter_map(|item| column.get(item.0).copied().flatten());
                let result = values.fold(None, |found, value| Some(fold(found, value)));
                finite(result.unwrap_or(0.0))
            }),
            _ => Term::unusable(Ty::Number),
        }
    }

    /// The values of the attribute named by the second value of `function`,
    /// which must be numbers.
    fn numbers(&mut self, function: &str, argument: &Expr) -> Option<Arc<[Option<f64>]>> {
        let name = self.literal(function, argument)?;
        let Some(attribute) = self.compiler.attributes.get(name) else {
            if self.complete(FileKind::Items) {
                let hint = suggestion(name, self.compiler.attributes.keys().copied());
                self.error(format!("no item has an attribute '{name}'{hint}"));
            }
            return None;
        };
        let kind = match attribute.kind {
            Kind::Number => return Some(attribute.column.clone()),
            Kind::Boolean => "a boolean",
            Kind::Text => "text",
            Kind::Mixed => return None,
        };
        let use_of = match function {
            "sum" => "add it up",
            _ => "compare it",
        };
        self.error(format!(
            "'{name}' is {kind}, so '{function}' cannot {use_of}"
        ));
        None
    }

    fn tagged(&mut self, arguments: &[Expr]) -> Term {
        if !self.arity("tagged", arguments, 2) {
            return Term::unknown();
        }
        let is_item = matches!(&arguments[0], Expr::Name(name) if name == "item");
        if !is_item {
            self.error("the first value of 'tagged' must be 'item'");
        } else if self.scope == Scope::NoItem {
            self.error("there is no item here, so 'item' cannot be used");
        }
        match self.tag("tagged", &arguments[1]) {
            Some(has) => Term::new(Ty::Boolean, move |env| {
                Ok(truth(has.get(item(env)?) == Some(&true)))
            }),
            None => Term::unusable(Ty::Boolean),
        }
    }

    /// Reports a part that should have the type `needed` and does not.
    fn require(&mut self, term: &Term, needed: &Ty, what: &str) {
        let fits = matches!(
            (&term.ty, needed),
            (Ty::Unknown, _) | (Ty::Number, Ty::Number) | (Ty::Boolean, Ty::Boolean)
        );
        if !fits {
            let needs = match needed {
                Ty::Number => "a number",
                _ => "true or false",
            };
            let found = term.ty.shown();
            self.error(format!("{what} needs {needs}, not {found}"));
        }
    }

    /// `if(condition, a, b)`
    fn choose(&mut self, arguments: &[Expr]) -> Term {
        if !self.arity("if", arguments, 3) {
            return self.discard(arguments);
        }
        let condition = self.term(&arguments[0]);
        self.require(&condition, &Ty::Boolean, "the condition of 'if'");
        let first = self.term(&arguments[1]);
        let second = self.term(&arguments[2]);
        let ty = self.either(&first.ty, &second.ty);
        let (condition, first, second) = (condition.code, first.code, second.code);
        Term::new(ty, move |env| {
            if condition(env)? != 0.0 {
                first(env)
            } else {
                second(env)
            }
        })
    }

    /// The type of a value that may come from either of two parts.
    fn either(&mut self, first: &Ty, second: &Ty) -> Ty {
        match (first, second) {
            (Ty::Unknown, _) | (_, Ty::Unknown) => Ty::Unknown,
            (Ty::Number, Ty::Number) => Ty::Number,
            (Ty::Boolean, Ty::Boolean) => Ty::Boolean,
            (Ty::Text(a), Ty::Text(b)) => Ty::Text(Arc::new(a.union(b).cloned().collect())),
            _ => {
                let (first, second) = (first.shown(), second.shown());
                self.error(format!(
                    "both results of 'if' need the same type, not {first} and {second}"
                ));
                Ty::Unknown
            }
        }
    }

    /// `min` or `max`
    fn extreme(&mut self, name: &str, arguments: &[Expr], pick: fn(f64, f64) -> f64) -> Term {
        if !self.arity(name, arguments, 2) {
            return self.discard(arguments);
        }
        let what = format!("'{name}'");
        let first = self.term(&arguments[0]);
        self.require(&first, &Ty::Number, &what);
        let second = self.term(&arguments[1]);
        self.require(&second, &Ty::Number, &what);
        let (first, second) = (first.code, second.code);
        Term::new(Ty::Number, move |env| Ok(pick(first(env)?, second(env)?)))
    }

    fn floor(&mut self, arguments: &[Expr]) -> Term {
        if !self.arity("floor", arguments, 1) {
            return self.discard(arguments);
        }
        let value = self.term(&arguments[0]);
        self.require(&value, &Ty::Number, "'floor'");
        let value = value.code;
        Term::new(Ty::Number, move |env| Ok(value(env)?.floor()))
    }

    fn registered(&mut self, name: &str, arguments: &[Expr]) -> Term {
        let registry = self.compiler.registry;
        let Some(function) = registry.functions.get(name) else {
            let registered = registry.functions.keys().map(String::as_str);
            let hint = suggestion(name, FUNCTIONS.into_iter().chain(registered));
            self.error(format!("no function called '{name}'{hint}"));
            return self.discard(arguments);
        };
        if !self.arity(name, arguments, function.parameters.len()) {
            return self.discard(arguments);
        }
        let mut passed = Vec::with_capacity(arguments.len());
        for (index, (argument, parameter)) in arguments.iter().zip(&function.parameters).enumerate()
        {
            passed.push(self.argument(name, index, argument, *parameter));
        }
        self.invoke(name, function, passed)
    }

    fn argument(
        &mut self,
        function: &str,
        index: usize,
        argument: &Expr,
        parameter: Parameter,
    ) -> (Code, Passed) {
        let term = self.term(argument);
        let (passed, needs) = match (parameter, &term.ty) {
            (Parameter::Number, Ty::Number) => (Some(Passed::Number), ""),
            (Parameter::Boolean, Ty::Boolean) => (Some(Passed::Boolean), ""),
            (Parameter::Text, Ty::Text(texts)) => (Some(Passed::Text(self.names(texts))), ""),
            (_, Ty::Unknown) => (None, ""),
            (Parameter::Number, _) => (None, "a number"),
            (Parameter::Boolean, _) => (None, "true or false"),
            (Parameter::Text, _) => (None, "text"),
        };
        if !needs.is_empty() {
            let found = term.ty.shown();
            let number = index + 1;
            self.error(format!(
                "value {number} of '{function}' needs {needs}, not {found}"
            ));
        }
        (term.code, passed.unwrap_or(Passed::Number))
    }

    fn invoke(&mut self, name: &str, function: &Function, passed: Vec<(Code, Passed)>) -> Term {
        let ty = match &function.returns {
            Returns::Number => Ty::Number,
            Returns::Boolean => Ty::Boolean,
            Returns::Text(texts) => Ty::Text(Arc::new(
                texts.iter().map(|t| Arc::from(t.as_str())).collect(),
            )),
        };
        // The texts it may return, with their numbers.
        let results: Vec<(String, u32)> = match &function.returns {
            Returns::Text(texts) => texts
                .iter()
                .map(|text| (text.clone(), self.compiler.symbol(text)))
                .collect(),
            _ => Vec::new(),
        };
        let returns = function.returns.clone();
        let body = function.body.clone();
        let name = name.to_string();
        Term::new(ty, move |env| {
            let mut values = Vec::with_capacity(passed.len());
            for (code, kind) in &passed {
                let value = code(env)?;
                values.push(match kind {
                    Passed::Number => Argument::Number(value),
                    Passed::Boolean => Argument::Boolean(value != 0.0),
                    Passed::Text(names) => Argument::Text(names.text(value).ok_or_else(|| {
                        Fault::new(format!("'{name}' was given a text that is not known"))
                    })?),
                });
            }
            let result =
                body(&values).map_err(|error| Fault::new(format!("'{name}' failed: {error}")))?;
            let wrong = |what: String| Fault::new(format!("'{name}' returned {what}"));
            match (&returns, result) {
                (Returns::Number, Scalar::Number(n)) if n.is_finite() => Ok(n),
                (Returns::Number, Scalar::Number(n)) => Err(wrong(format!("{n}"))),
                (Returns::Boolean, Scalar::Boolean(b)) => Ok(truth(b)),
                (Returns::Text(_), Scalar::Text(text)) => results
                    .iter()
                    .find(|(listed, _)| *listed == text)
                    .map(|&(_, symbol)| f64::from(symbol))
                    .ok_or_else(|| wrong(format!("'{text}', which is not one of its texts"))),
                (_, Scalar::Number(_)) => Err(wrong("a number".to_string())),
                (_, Scalar::Boolean(_)) => Err(wrong("a boolean".to_string())),
                (_, Scalar::Text(_)) => Err(wrong("text".to_string())),
            }
        })
    }

    fn not(&mut self, value: &Expr) -> Term {
        let value = self.term(value);
        self.require(&value, &Ty::Boolean, "'not'");
        let value = value.code;
        Term::new(Ty::Boolean, move |env| Ok(truth(value(env)? == 0.0)))
    }

    fn negate(&mut self, value: &Expr) -> Term {
        let value = self.term(value);
        self.require(&value, &Ty::Number, "'-'");
        let value = value.code;
        Term::new(Ty::Number, move |env| Ok(-value(env)?))
    }

    fn binary(&mut self, op: Op, left: &Expr, right: &Expr) -> Term {
        let first = self.term(left);
        let second = self.term(right);
        match op {
            Op::Equal | Op::NotEqual => {
                self.comparable(left, &first.ty, right, &second.ty);
            }
            _ => {
                let needed = match op {
                    Op::And | Op::Or => Ty::Boolean,
                    _ => Ty::Number,
                };
                let what = format!("'{}'", op.symbol());
                self.require(&first, &needed, &what);
                self.require(&second, &needed, &what);
            }
        }
        combine(op, first.code, second.code)
    }

    /// Checks the two sides of `==` or `!=`.
    fn comparable(&mut self, left: &Expr, first: &Ty, right: &Expr, second: &Ty) {
        match (first, second) {
            (Ty::Unknown, _) | (_, Ty::Unknown) => {}
            (Ty::Number, Ty::Number) | (Ty::Boolean, Ty::Boolean) => {}
            (Ty::Text(a), Ty::Text(b)) => {
                if a.is_disjoint(b) {
                    self.never_equal(left, a, right, b);
                }
            }
            _ => {
                let (first, second) = (first.shown(), second.shown());
                self.error(format!("cannot compare {first} with {second}"));
            }
        }
    }

    fn never_equal(&mut self, left: &Expr, first: &Texts, right: &Expr, second: &Texts) {
        // The side written out is the likely mistake, and the other side says
        // what was meant.
        let (literal, others) = match (left, right) {
            (_, Expr::Text(text)) => (Some(text), first),
            (Expr::Text(text), _) => (Some(text), second),
            _ => (None, first),
        };
        let message = match literal {
            Some(text) => {
                let hint = suggestion(text, others.iter().map(|other| &**other));
                format!("these can never be equal: the other side is never '{text}'{hint}")
            }
            None => "these can never be equal: they have no text in common".to_string(),
        };
        self.error(message);
    }
}

/// How a value is passed to a registered function.
enum Passed {
    Number,
    Boolean,
    Text(Names),
}

fn combine(op: Op, a: Code, b: Code) -> Term {
    let number = Ty::Number;
    let boolean = Ty::Boolean;
    match op {
        Op::And => Term::new(boolean, move |env| {
            Ok(truth(a(env)? != 0.0 && b(env)? != 0.0))
        }),
        Op::Or => Term::new(boolean, move |env| {
            Ok(truth(a(env)? != 0.0 || b(env)? != 0.0))
        }),
        Op::Equal => Term::new(boolean, move |env| Ok(truth(a(env)? == b(env)?))),
        Op::NotEqual => Term::new(boolean, move |env| Ok(truth(a(env)? != b(env)?))),
        Op::Less => Term::new(boolean, move |env| Ok(truth(a(env)? < b(env)?))),
        Op::LessEqual => Term::new(boolean, move |env| Ok(truth(a(env)? <= b(env)?))),
        Op::Greater => Term::new(boolean, move |env| Ok(truth(a(env)? > b(env)?))),
        Op::GreaterEqual => Term::new(boolean, move |env| Ok(truth(a(env)? >= b(env)?))),
        Op::Add => Term::new(number, move |env| finite(a(env)? + b(env)?)),
        Op::Subtract => Term::new(number, move |env| finite(a(env)? - b(env)?)),
        Op::Multiply => Term::new(number, move |env| finite(a(env)? * b(env)?)),
        Op::Divide => Term::new(number, move |env| {
            let (value, by) = (a(env)?, b(env)?);
            if by == 0.0 {
                return Err(Fault::new("division by zero"));
            }
            finite(value / by)
        }),
    }
}
