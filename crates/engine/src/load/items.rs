//! Item and status files, and the modifiers and effects they share with graphs.

use indexmap::IndexMap;

use super::reader::{At, Reader};
use crate::model::{Effect, Expires, Item, Modifier, Status, Value};

pub(super) fn item(reader: &mut Reader, at: &At) -> Item {
    let mut item = Item::default();
    let Some(fields) = reader.fields(at, &["tags", "attrs", "modifiers"]) else {
        return item;
    };
    if let Some(at) = fields.get("tags") {
        for entry in reader.list(&at) {
            if let Some(tag) = reader.name(&entry) {
                if item.tags.contains(&tag) {
                    reader.error(&entry, format!("'{tag}' is listed twice"));
                } else {
                    item.tags.push(tag);
                }
            }
        }
    }
    if let Some(at) = fields.get("attrs") {
        let mut attrs = IndexMap::new();
        for (name, at) in reader.names(&at) {
            if let Some(value) = reader.scalar(&at) {
                attrs.insert(name, (value, at.origin()));
            }
        }
        item.attrs = attrs;
    }
    if let Some(at) = fields.get("modifiers") {
        item.modifiers = modifiers(reader, &at);
    }
    item
}

pub(super) fn status(reader: &mut Reader, at: &At) -> Status {
    let mut status = Status {
        modifiers: Vec::new(),
        expires: None,
        stacking: None,
    };
    let Some(fields) = reader.fields(at, &["modifiers", "expires", "stacking"]) else {
        return status;
    };
    if let Some(at) = reader.required(&fields, "modifiers") {
        status.modifiers = modifiers(reader, &at);
    }
    if let Some(at) = reader.required(&fields, "expires") {
        status.expires = expires(reader, &at);
    }
    if let Some(at) = fields.get("stacking")
        && let Some(stacking) = reader.fields(&at, &["module", "with"])
        && let Some(module) = reader.required(&stacking, "module")
    {
        status.stacking = reader.module_call(&module, stacking.get("with"));
    }
    status
}

fn expires(reader: &mut Reader, at: &At) -> Option<Expires> {
    let fields = reader.fields(at, &["after", "event"])?;
    let after = reader.required(&fields, "after").and_then(|at| {
        if at.is_text() {
            reader.value(&at)
        } else {
            reader.positive(&at).map(|n| Value::Number(f64::from(n)))
        }
    });
    let event = reader
        .required(&fields, "event")
        .and_then(|at| reader.reference(&at));
    Some(Expires {
        after: after?,
        event: event?,
    })
}

fn modifiers(reader: &mut Reader, at: &At) -> Vec<Modifier> {
    let mut modifiers = Vec::new();
    for at in reader.list(at) {
        let Some(fields) = reader.fields(&at, &["event", "if", "do"]) else {
            continue;
        };
        let event = reader
            .required(&fields, "event")
            .and_then(|at| reader.reference(&at));
        let condition = fields.get("if").and_then(|at| reader.condition(&at));
        let effects = reader
            .required(&fields, "do")
            .map(|at| effects(reader, &at))
            .unwrap_or_default();
        modifiers.push(Modifier {
            event,
            condition,
            effects,
        });
    }
    modifiers
}

const KINDS: [&str; 6] = ["set", "add", "emit", "gain", "move", "module"];

/// A `do` list.
pub(super) fn effects(reader: &mut Reader, at: &At) -> Vec<Effect> {
    let entries = reader.list(at);
    entries.iter().filter_map(|at| effect(reader, at)).collect()
}

fn effect(reader: &mut Reader, at: &At) -> Option<Effect> {
    let all: Vec<&str> = KINDS.into_iter().chain(["to", "by", "with"]).collect();
    let fields = reader.fields(at, &all)?;
    let mut kinds = KINDS.into_iter().filter(|kind| fields.has(kind));
    let (Some(kind), None) = (kinds.next(), kinds.next()) else {
        reader.error(
            at,
            "an effect has exactly one of set, add, emit, gain, move or module",
        );
        return None;
    };
    // The field that goes with this kind of effect.
    let other = match kind {
        "set" | "move" => Some("to"),
        "add" => Some("by"),
        "module" => Some("with"),
        _ => None,
    };
    for extra in ["to", "by", "with"] {
        if Some(extra) != other
            && let Some(at) = fields.get(extra)
        {
            reader.error(&at, format!("'{kind}' takes no '{extra}'"));
        }
    }
    let subject = fields.get(kind)?;
    match kind {
        "set" | "add" => {
            let variable = reader.reference(&subject);
            let at = reader.required(&fields, other?)?;
            let value = reader.value(&at)?;
            let origin = at.origin();
            Some(if kind == "set" {
                Effect::Set {
                    variable: variable?,
                    to: value,
                    to_origin: origin,
                }
            } else {
                Effect::Add {
                    variable: variable?,
                    by: value,
                    by_origin: origin,
                }
            })
        }
        "emit" => reader.reference(&subject).map(Effect::Emit),
        "gain" => reader.reference(&subject).map(Effect::Gain),
        "module" => reader
            .module_call(&subject, fields.get("with"))
            .map(Effect::Module),
        _ => {
            if reader.text(&subject).is_some_and(|text| text != "item") {
                reader.error(&subject, "only 'item', the picked item, can be moved");
            }
            let at = reader.required(&fields, "to")?;
            reader.reference(&at).map(|to| Effect::Move { to })
        }
    }
}
