//! Reading typed values out of a YAML tree, collecting every problem.

use std::sync::Arc;

use indexmap::IndexMap;

use crate::error::{Error, suggestion};
use crate::project::{Formula, ModuleCall, Origin, Ref, Scalar, Setting, SettingKind, Value};
use crate::yaml::{Node, Yaml, line_of};

/// A node together with the file and field path that lead to it.
#[derive(Clone)]
pub(super) struct At<'a> {
    pub node: &'a Node,
    pub file: Arc<str>,
    pub path: String,
    /// Line of the key that holds this value, which is where a reader looks
    /// for a whole definition.
    line: u32,
}

impl<'a> At<'a> {
    pub fn root(node: &'a Node, file: Arc<str>) -> Self {
        Self {
            node,
            file,
            path: String::new(),
            line: line_of(node.referenced.line()),
        }
    }

    pub fn child(&self, key: &str, node: &'a Node, line: u32) -> At<'a> {
        let path = if self.path.is_empty() {
            key.to_string()
        } else {
            format!("{}.{key}", self.path)
        };
        At {
            node,
            file: self.file.clone(),
            path,
            line,
        }
    }

    pub fn origin(&self) -> Origin {
        Origin {
            file: self.file.clone(),
            path: self.path.clone(),
            line: self.line,
        }
    }

    pub fn is_null(&self) -> bool {
        matches!(self.node.value, Yaml::Null)
    }

    pub fn is_text(&self) -> bool {
        matches!(self.node.value, Yaml::Text(_))
    }

    fn kind(&self) -> &'static str {
        match self.node.value {
            Yaml::Null => "nothing",
            Yaml::Bool(_) => "a boolean",
            Yaml::Number(_) => "a number",
            Yaml::Text(_) => "text",
            Yaml::List(_) => "a list",
            Yaml::Map(_) => "a mapping",
        }
    }
}

/// The fields of a mapping whose keys are part of the format.
pub(super) struct Fields<'a> {
    pub at: At<'a>,
    map: IndexMap<String, At<'a>>,
}

impl<'a> Fields<'a> {
    pub fn get(&self, name: &str) -> Option<At<'a>> {
        self.map.get(name).cloned()
    }

    pub fn has(&self, name: &str) -> bool {
        self.map.contains_key(name)
    }
}

/// Whether `name` may name something in a project.
pub(crate) fn valid_name(name: &str) -> bool {
    name.starts_with(|c: char| c.is_ascii_lowercase())
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

/// Words with a meaning of their own in formulas.
pub(crate) const RESERVED: [&str; 6] = ["item", "and", "or", "not", "true", "false"];

/// The functions of formulas. State may share these names, since a call is told
/// apart by its `(`, but modules are called in the same way and may not.
pub(crate) const FUNCTIONS: [&str; 9] = [
    "count", "sum", "highest", "lowest", "tagged", "if", "min", "max", "floor",
];

/// The problems found so far.
#[derive(Default)]
pub(super) struct Reader {
    pub errors: Vec<Error>,
}

impl Reader {
    pub fn error(&mut self, at: &At, message: impl Into<String>) {
        self.errors.push(Error {
            file: at.file.to_string(),
            path: at.path.clone(),
            line: Some(at.line).filter(|&line| line > 0),
            message: message.into(),
        });
    }

    pub fn expected(&mut self, at: &At, what: &str) {
        let kind = at.kind();
        self.error(at, format!("expected {what}, found {kind}"));
    }

    /// The entries of a mapping in file order, without repeats. An empty value
    /// is an empty mapping.
    pub fn entries<'a>(&mut self, at: &At<'a>) -> IndexMap<String, At<'a>> {
        let mut entries = IndexMap::new();
        let pairs = match &at.node.value {
            Yaml::Map(pairs) => pairs,
            Yaml::Null => return entries,
            _ => {
                self.expected(at, "a mapping");
                return entries;
            }
        };
        for (key, value) in pairs {
            let name = match &key.value {
                Yaml::Text(text) => text.clone(),
                Yaml::Number(number) => number.to_string(),
                Yaml::Bool(flag) => flag.to_string(),
                _ => {
                    self.error(at, "a key must be a single value");
                    continue;
                }
            };
            let child = at.child(&name, value, line_of(key.referenced.line()));
            if entries.contains_key(&name) {
                self.error(&child, format!("'{name}' is defined twice"));
            } else {
                entries.insert(name, child);
            }
        }
        entries
    }

    /// A mapping from names the project chooses to their definitions. Bad names
    /// are reported but kept, so that uses of them are not reported as well.
    pub fn names<'a>(&mut self, at: &At<'a>) -> IndexMap<String, At<'a>> {
        let entries = self.entries(at);
        for (name, child) in &entries {
            self.check_name(child, name);
        }
        entries
    }

    pub fn check_name(&mut self, at: &At, name: &str) {
        if !valid_name(name) {
            self.error(
                at,
                format!(
                    "'{name}' is not a valid name: use lowercase letters, digits and '_', \
                     starting with a letter"
                ),
            );
        }
    }

    pub fn check_reserved(&mut self, at: &At, name: &str, what: &str) {
        let reserved = match what {
            "module" => RESERVED.contains(&name) || FUNCTIONS.contains(&name),
            _ => RESERVED.contains(&name),
        };
        if reserved {
            self.error(
                at,
                format!("'{name}' is reserved in formulas and cannot name a {what}"),
            );
        }
    }

    /// A mapping that may hold only the `allowed` fields and a `note`.
    /// Returns `None` if the value is not a mapping.
    pub fn fields<'a>(&mut self, at: &At<'a>, allowed: &[&str]) -> Option<Fields<'a>> {
        if !matches!(at.node.value, Yaml::Map(_) | Yaml::Null) {
            self.expected(at, "a mapping");
            return None;
        }
        let map = self.entries(at);
        for (key, child) in &map {
            if key == "note" {
                if !child.is_text() {
                    self.expected(child, "text");
                }
            } else if !allowed.contains(&key.as_str()) {
                let hint = suggestion(key, allowed.iter().copied());
                self.error(child, format!("unknown field '{key}'{hint}"));
            }
        }
        Some(Fields {
            at: at.clone(),
            map,
        })
    }

    pub fn required<'a>(&mut self, fields: &Fields<'a>, name: &str) -> Option<At<'a>> {
        let value = fields.get(name);
        if value.is_none() {
            self.error(&fields.at, format!("missing field '{name}'"));
        }
        value
    }

    pub fn list<'a>(&mut self, at: &At<'a>) -> Vec<At<'a>> {
        let Yaml::List(items) = &at.node.value else {
            self.expected(at, "a list");
            return Vec::new();
        };
        items
            .iter()
            .enumerate()
            .map(|(index, node)| At {
                node,
                file: at.file.clone(),
                path: format!("{}[{index}]", at.path),
                line: line_of(node.referenced.line()),
            })
            .collect()
    }

    pub fn text(&mut self, at: &At) -> Option<String> {
        match &at.node.value {
            Yaml::Text(text) => Some(text.clone()),
            _ => {
                self.expected(at, "text");
                None
            }
        }
    }

    /// A name that the project declares here.
    pub fn name(&mut self, at: &At) -> Option<String> {
        let name = self.text(at)?;
        self.check_name(at, &name);
        Some(name)
    }

    /// The use of a name declared elsewhere.
    pub fn reference(&mut self, at: &At) -> Option<Ref> {
        Some(Ref {
            name: self.text(at)?,
            origin: at.origin(),
        })
    }

    pub fn boolean(&mut self, at: &At) -> Option<bool> {
        match at.node.value {
            Yaml::Bool(flag) => Some(flag),
            _ => {
                self.expected(at, "true or false");
                None
            }
        }
    }

    pub fn positive(&mut self, at: &At) -> Option<u32> {
        if let Yaml::Number(n) = at.node.value
            && n >= 1.0
            && n <= f64::from(u32::MAX)
            && n.fract() == 0.0
        {
            return Some(n as u32);
        }
        self.error(at, "must be a whole number of 1 or more");
        None
    }

    pub fn scalar(&mut self, at: &At) -> Option<Scalar> {
        match &at.node.value {
            Yaml::Number(n) => Some(Scalar::Number(*n)),
            Yaml::Bool(flag) => Some(Scalar::Boolean(*flag)),
            Yaml::Text(text) => Some(Scalar::Text(text.clone())),
            _ => {
                self.expected(at, "a number, boolean or text");
                None
            }
        }
    }

    /// Anything allowed where a formula is allowed.
    pub fn value(&mut self, at: &At) -> Option<Value> {
        match &at.node.value {
            Yaml::Number(n) => Some(Value::Number(*n)),
            Yaml::Bool(flag) => Some(Value::Boolean(*flag)),
            Yaml::Text(source) => Some(Value::Formula(Formula {
                source: source.clone(),
                origin: at.origin(),
            })),
            _ => {
                self.expected(at, "a value or a formula");
                None
            }
        }
    }

    /// `true`, `false` or a formula.
    pub fn condition(&mut self, at: &At) -> Option<Value> {
        if matches!(at.node.value, Yaml::Number(_)) {
            self.expected(at, "true, false or a formula");
            return None;
        }
        self.value(at)
    }

    /// A number or a formula.
    pub fn number(&mut self, at: &At) -> Option<Value> {
        if matches!(at.node.value, Yaml::Bool(_)) {
            self.expected(at, "a number or a formula");
            return None;
        }
        self.value(at)
    }

    /// A relative weight: a number of 0 or more, or a formula.
    pub fn weight(&mut self, at: &At) -> Option<Value> {
        let weight = self.number(at)?;
        if matches!(weight, Value::Number(n) if n < 0.0) {
            self.error(at, "a weight cannot be negative");
        }
        Some(weight)
    }

    /// An entry of `with`, or a part of one. Only the module knows what it
    /// means. The YAML parser bounds how deeply it can nest.
    pub fn setting(&mut self, at: &At) -> Option<Setting> {
        let kind = match &at.node.value {
            Yaml::List(_) => {
                let entries = self.list(at);
                SettingKind::List(entries.iter().filter_map(|at| self.setting(at)).collect())
            }
            Yaml::Map(_) => {
                let entries = self.entries(at).into_iter();
                let read = entries.filter_map(|(key, at)| Some((key, self.setting(&at)?)));
                SettingKind::Map(read.collect())
            }
            _ => SettingKind::Value(self.value(at)?),
        };
        Some(Setting {
            origin: at.origin(),
            kind,
        })
    }

    /// The `module` and optional `with` of a module call.
    pub fn module_call(&mut self, module: &At, with: Option<At>) -> Option<ModuleCall> {
        let name = self.name(module);
        if let Some(name) = &name {
            self.check_reserved(module, name, "module");
        }
        let mut parameters = IndexMap::new();
        if let Some(at) = with {
            for (key, at) in self.names(&at) {
                if let Some(setting) = self.setting(&at) {
                    parameters.insert(key, setting);
                }
            }
        }
        Some(ModuleCall {
            module: Ref {
                name: name?,
                origin: module.origin(),
            },
            with: parameters,
        })
    }
}
