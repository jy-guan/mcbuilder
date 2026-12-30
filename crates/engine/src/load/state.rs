//! State files.

use std::collections::HashMap;

use super::reader::{At, Reader, valid_name};
use crate::project::{Collection, Lasts, Project, Ref, Scalar, Table, TableKey, VarType, Variable};
use crate::yaml::{Yaml, line_of};

/// The most items a collection can start with. Every run gets its own copy, so a
/// mistyped number could use up all the memory.
const MOST_AT_FIRST: u64 = 10_000;

/// Where each variable, collection and table was declared. The three share the
/// syntax of formulas, so they share names.
pub(super) type Declared = HashMap<String, (&'static str, String)>;

pub(super) fn read(reader: &mut Reader, root: &At, project: &mut Project, declared: &mut Declared) {
    let Some(fields) = reader.fields(root, &["variables", "collections", "tables"]) else {
        return;
    };
    for (section, kind) in [
        ("variables", "variable"),
        ("collections", "collection"),
        ("tables", "table"),
    ] {
        let Some(at) = fields.get(section) else {
            continue;
        };
        for (name, at) in reader.names(&at) {
            reader.check_reserved(&at, &name, kind);
            if kind == "collection" && name == "items" {
                let message = "a collection cannot be called 'items', which a draw takes to mean \
                               every item";
                reader.error(&at, message);
            }
            if let Some((other, file)) = declared.get(&name) {
                let message = format!("'{name}' is already a {other} in {file}");
                reader.error(&at, message);
                continue;
            }
            declared.insert(name.clone(), (kind, at.file.to_string()));
            match kind {
                "variable" => {
                    let variable = variable(reader, &at);
                    project.variables.insert(name, variable);
                }
                "collection" => {
                    let collection = collection(reader, &at);
                    project.collections.insert(name, collection);
                }
                _ => {
                    let table = table(reader, &at);
                    project.tables.insert(name, table);
                }
            }
        }
    }
}

fn lasts(reader: &mut Reader, at: Option<At>) -> Lasts {
    let Some(at) = at else {
        return Lasts::Run;
    };
    match reader.text(&at).as_deref() {
        Some("campaign") => Lasts::Campaign,
        Some("run") | None => Lasts::Run,
        Some(other) => {
            let message = format!("'{other}' is not 'run' or 'campaign'");
            reader.error(&at, message);
            Lasts::Run
        }
    }
}

fn variable(reader: &mut Reader, at: &At) -> Variable {
    let mut variable = Variable {
        ty: VarType::Invalid,
        start: None,
        lasts: Lasts::Run,
    };
    let Some(fields) = reader.fields(at, &["type", "values", "start", "lasts"]) else {
        return variable;
    };
    variable.lasts = lasts(reader, fields.get("lasts"));

    if let Some(at) = reader.required(&fields, "type") {
        variable.ty = match reader.text(&at).as_deref() {
            Some("number") => VarType::Number,
            Some("boolean") => VarType::Boolean,
            Some("text") => VarType::Text { values: Vec::new() },
            Some(other) => {
                let message = format!("'{other}' is not 'number', 'boolean' or 'text'");
                reader.error(&at, message);
                VarType::Invalid
            }
            None => VarType::Invalid,
        };
    }

    if let VarType::Text { values } = &mut variable.ty {
        if let Some(at) = reader.required(&fields, "values") {
            for item in reader.list(&at) {
                if let Some(text) = reader.text(&item) {
                    if values.contains(&text) {
                        reader.error(&item, format!("'{text}' is listed twice"));
                    } else {
                        values.push(text);
                    }
                }
            }
            if values.is_empty() {
                reader.error(&at, "needs at least one text");
            }
        }
    } else if variable.ty != VarType::Invalid
        && let Some(at) = fields.get("values")
    {
        reader.error(&at, "only a text variable has 'values'");
    }

    if let Some(at) = reader.required(&fields, "start")
        && let Some(start) = reader.scalar(&at)
    {
        match (&variable.ty, &start) {
            (VarType::Number, Scalar::Number(_))
            | (VarType::Boolean, Scalar::Boolean(_))
            | (VarType::Invalid, _) => {}
            (VarType::Text { values }, Scalar::Text(text)) => {
                if !values.is_empty() && !values.contains(text) {
                    reader.error(&at, format!("'{text}' is not one of the values"));
                }
            }
            (ty, _) => {
                let what = match ty {
                    VarType::Number => "a number",
                    VarType::Boolean => "true or false",
                    _ => "text",
                };
                reader.expected(&at, what);
            }
        }
        variable.start = Some(start);
    }
    variable
}

fn collection(reader: &mut Reader, at: &At) -> Collection {
    let mut collection = Collection {
        active: false,
        capacity: None,
        lasts: Lasts::Run,
        start: Vec::new(),
    };
    let Some(fields) = reader.fields(at, &["active", "capacity", "lasts", "start"]) else {
        return collection;
    };
    if let Some(at) = fields.get("active") {
        collection.active = reader.boolean(&at).unwrap_or(false);
    }
    if let Some(at) = fields.get("capacity") {
        collection.capacity = reader.positive(&at);
    }
    collection.lasts = lasts(reader, fields.get("lasts"));
    if let Some(at) = fields.get("start") {
        let mut total = 0;
        for (name, at) in reader.entries(&at) {
            if let Some(number) = reader.positive(&at) {
                total += u64::from(number);
                let origin = at.origin();
                collection.start.push((Ref { name, origin }, number));
            }
        }
        if let Some(capacity) = collection.capacity
            && total > u64::from(capacity)
        {
            let message = format!("holds {total} items at first, but at most {capacity}");
            reader.error(&at, message);
        } else if total > MOST_AT_FIRST {
            let message = format!("holds {total} items at first; the limit is {MOST_AT_FIRST}");
            reader.error(&at, message);
        }
    }
    collection
}

/// Table keys are data rather than names, and `1` differs from `"1"`.
fn table(reader: &mut Reader, at: &At) -> Table {
    let mut table = Table::default();
    let pairs = match &at.node.value {
        Yaml::Map(pairs) => pairs,
        Yaml::Null => return table,
        _ => {
            reader.expected(at, "a mapping");
            return table;
        }
    };
    let mut noted = false;
    for (key, value) in pairs {
        let (key_value, shown) = match &key.value {
            Yaml::Number(n) => (TableKey::Number(*n), n.to_string()),
            Yaml::Text(text) => (TableKey::Text(text.clone()), text.clone()),
            _ => {
                reader.error(at, "a table key must be a number or text");
                continue;
            }
        };
        let at = at.child(&shown, value, line_of(key.referenced.line()));
        // Values are numbers, so a text `note` cannot be an entry.
        if shown == "note" && at.is_text() {
            if noted {
                reader.error(&at, "'note' is defined twice");
            }
            noted = true;
            continue;
        }
        if table.entries.iter().any(|(k, _)| *k == key_value) {
            reader.error(&at, format!("'{shown}' is defined twice"));
            continue;
        }
        match at.node.value {
            Yaml::Number(n) => table.entries.push((key_value, n)),
            _ => reader.expected(&at, "a number"),
        }
    }
    table
}

/// Names usable as schema enums.
pub(crate) fn usable<'a>(names: impl Iterator<Item = &'a String>) -> Vec<&'a str> {
    names
        .map(String::as_str)
        .filter(|name| valid_name(name))
        .collect()
}
