//! Graph files.

use indexmap::IndexMap;

use super::items::effects;
use super::reader::{At, Fields, Reader};
use crate::model::{CallNext, Case, Choice, Effect, Graph, Node, NodeKind, Outcome, Ref, Value};
use crate::yaml::Yaml;

/// Reads a graph file, returning its id if it has one.
pub(super) fn read(reader: &mut Reader, root: &At) -> (Option<String>, Graph) {
    let mut graph = Graph {
        file: root.file.clone(),
        entry: None,
        nodes: IndexMap::new(),
    };
    let Some(fields) = reader.fields(root, &["id", "entry", "nodes"]) else {
        return (None, graph);
    };
    let id = reader
        .required(&fields, "id")
        .and_then(|at| reader.name(&at));
    graph.entry = reader
        .required(&fields, "entry")
        .and_then(|at| reader.reference(&at));
    if let Some(at) = reader.required(&fields, "nodes") {
        for (name, at) in reader.names(&at) {
            let node = Node {
                origin: at.origin(),
                kind: node(reader, &at),
            };
            graph.nodes.insert(name, node);
        }
    }
    (id, graph)
}

fn node(reader: &mut Reader, at: &At) -> NodeKind {
    let entries = reader.entries(at);
    let Some(type_at) = entries.get("type") else {
        if matches!(at.node.value, Yaml::Map(_) | Yaml::Null) {
            reader.error(at, "missing field 'type'");
        }
        return NodeKind::Invalid;
    };
    let Some(kind) = reader.text(type_at) else {
        return NodeKind::Invalid;
    };
    // Exactly one of the two forms of `chance` and `choice`.
    let form = |reader: &mut Reader, first: &str, second: &str| match (
        entries.contains_key(first),
        entries.contains_key(second),
    ) {
        (true, false) => Some(true),
        (false, true) => Some(false),
        _ => {
            let message = format!("a {kind} node has exactly one of '{first}' or '{second}'");
            reader.error(at, message);
            None
        }
    };
    let allowed: &[&str] = match kind.as_str() {
        "effect" => &["do", "next"],
        "check" => &["cases", "else"],
        "chance" => match form(reader, "outcomes", "draw") {
            Some(true) => &["outcomes", "next", "module", "with"],
            Some(false) => &["draw", "next", "module", "with"],
            None => return NodeKind::Invalid,
        },
        "choice" => match form(reader, "options", "pick") {
            Some(true) => &["options", "next"],
            Some(false) => &["pick", "do", "next", "pass"],
            None => return NodeKind::Invalid,
        },
        "call" => &["graph", "next"],
        "end" => &["outcome", "do"],
        other => {
            let message = format!(
                "'{other}' is not a node type: use effect, check, chance, choice, call or end"
            );
            reader.error(type_at, message);
            return NodeKind::Invalid;
        }
    };
    let allowed: Vec<&str> = allowed.iter().copied().chain(["type"]).collect();
    let Some(fields) = reader.fields(at, &allowed) else {
        return NodeKind::Invalid;
    };
    match kind.as_str() {
        "effect" => NodeKind::Effect {
            effects: reader
                .required(&fields, "do")
                .map(|at| effects(reader, &at))
                .unwrap_or_default(),
            next: required_ref(reader, &fields, "next"),
        },
        "check" => check(reader, &fields),
        "chance" if fields.has("outcomes") => chance(reader, &fields),
        "chance" => draw(reader, &fields),
        "choice" if fields.has("options") => choice(reader, &fields),
        "choice" => pick(reader, &fields),
        "call" => call(reader, &fields),
        _ => NodeKind::End {
            outcome: fields.get("outcome").and_then(|at| reader.name(&at)),
            effects: optional_effects(reader, &fields),
        },
    }
}

fn required_ref(reader: &mut Reader, fields: &Fields, name: &str) -> Option<Ref> {
    let at = reader.required(fields, name)?;
    reader.reference(&at)
}

fn optional_ref(reader: &mut Reader, fields: &Fields, name: &str) -> Option<Ref> {
    let at = fields.get(name)?;
    reader.reference(&at)
}

fn optional_effects(reader: &mut Reader, fields: &Fields) -> Vec<Effect> {
    fields
        .get("do")
        .map(|at| effects(reader, &at))
        .unwrap_or_default()
}

fn optional_condition(reader: &mut Reader, fields: &Fields) -> Option<Value> {
    let at = fields.get("if")?;
    reader.condition(&at)
}

fn check(reader: &mut Reader, fields: &Fields) -> NodeKind {
    let mut cases = Vec::new();
    if let Some(at) = reader.required(fields, "cases") {
        let entries = reader.list(&at);
        if entries.is_empty() && !at.is_null() {
            reader.error(&at, "needs at least one case");
        }
        for at in entries {
            let Some(fields) = reader.fields(&at, &["if", "next"]) else {
                continue;
            };
            let condition = reader
                .required(&fields, "if")
                .and_then(|at| reader.condition(&at));
            let next = required_ref(reader, &fields, "next");
            cases.push(Case { condition, next });
        }
    }
    NodeKind::Check {
        cases,
        otherwise: required_ref(reader, fields, "else"),
    }
}

/// Reports a branch that has nowhere to go.
fn needs_next(reader: &mut Reader, node: &Fields, branch: &Fields) {
    if !node.has("next") && !branch.has("next") {
        reader.error(&branch.at, "needs 'next', here or on the node");
    }
}

fn chance(reader: &mut Reader, fields: &Fields) -> NodeKind {
    let by_module = fields.has("module");
    let module = match fields.get("module") {
        Some(at) => reader.module_call(&at, fields.get("with")),
        None => {
            if let Some(at) = fields.get("with") {
                reader.error(&at, "'with' needs 'module'");
            }
            None
        }
    };
    let mut outcomes = IndexMap::new();
    if let Some(at) = fields.get("outcomes") {
        let entries = reader.names(&at);
        if entries.is_empty() {
            reader.error(&at, "needs at least one outcome");
        }
        for (name, at) in entries {
            let mut outcome = Outcome {
                weight: None,
                effects: Vec::new(),
                next: None,
            };
            if let Some(branch) = reader.fields(&at, &["weight", "do", "next"]) {
                if !by_module {
                    outcome.weight = reader
                        .required(&branch, "weight")
                        .and_then(|at| reader.weight(&at));
                } else if let Some(at) = branch.get("weight") {
                    reader.error(&at, "the module picks the outcome, so there is no 'weight'");
                }
                outcome.effects = optional_effects(reader, &branch);
                outcome.next = optional_ref(reader, &branch, "next");
                needs_next(reader, fields, &branch);
            }
            outcomes.insert(name, outcome);
        }
        let all_zero = outcomes
            .values()
            .all(|o| matches!(o.weight, Some(Value::Number(0.0))));
        if !outcomes.is_empty() && all_zero {
            reader.error(&at, "the weights are all zero");
        }
    }
    NodeKind::Chance {
        module,
        outcomes,
        next: optional_ref(reader, fields, "next"),
    }
}

fn draw(reader: &mut Reader, fields: &Fields) -> NodeKind {
    for field in ["module", "with"] {
        if let Some(at) = fields.get(field) {
            reader.error(&at, format!("'{field}' cannot be used with 'draw'"));
        }
    }
    let mut count = 1;
    let mut into = None;
    let mut exclude = Vec::new();
    let mut weight = None;
    let mut keep = None;
    if let Some(at) = fields.get("draw")
        && let Some(draw) =
            reader.fields(&at, &["from", "count", "into", "exclude", "weight", "keep"])
    {
        if let Some(at) = reader.required(&draw, "from")
            && reader.text(&at).is_some_and(|from| from != "items")
        {
            reader.error(&at, "can only draw from 'items'");
        }
        if let Some(at) = reader.required(&draw, "count") {
            count = reader.positive(&at).unwrap_or(1);
        }
        into = required_ref(reader, &draw, "into");
        if let Some(at) = draw.get("exclude") {
            for at in reader.list(&at) {
                exclude.extend(reader.reference(&at));
            }
        }
        if let Some(at) = draw.get("weight") {
            weight = reader.weight(&at);
            if matches!(weight, Some(Value::Number(0.0))) {
                reader.error(&at, "the weights are all zero");
            }
        }
        if let Some(at) = draw.get("keep") {
            keep = reader.condition(&at);
        }
    }
    NodeKind::Draw {
        count,
        into,
        exclude,
        weight,
        keep,
        next: required_ref(reader, fields, "next"),
    }
}

fn choice(reader: &mut Reader, fields: &Fields) -> NodeKind {
    let mut options = IndexMap::new();
    if let Some(at) = fields.get("options") {
        let entries = reader.names(&at);
        if entries.is_empty() {
            reader.error(&at, "needs at least one option");
        }
        for (name, at) in entries {
            let mut option = Choice {
                condition: None,
                effects: Vec::new(),
                next: None,
            };
            if let Some(branch) = reader.fields(&at, &["if", "do", "next"]) {
                option.condition = optional_condition(reader, &branch);
                option.effects = optional_effects(reader, &branch);
                option.next = optional_ref(reader, &branch, "next");
                needs_next(reader, fields, &branch);
            }
            options.insert(name, option);
        }
    }
    NodeKind::Choice {
        options,
        next: optional_ref(reader, fields, "next"),
    }
}

fn pick(reader: &mut Reader, fields: &Fields) -> NodeKind {
    let mut from = None;
    let mut condition = None;
    if let Some(at) = fields.get("pick")
        && let Some(pick) = reader.fields(&at, &["from", "if"])
    {
        from = required_ref(reader, &pick, "from");
        condition = optional_condition(reader, &pick);
    }
    NodeKind::Pick {
        from,
        condition,
        effects: optional_effects(reader, fields),
        next: required_ref(reader, fields, "next"),
        pass: required_ref(reader, fields, "pass"),
    }
}

fn call(reader: &mut Reader, fields: &Fields) -> NodeKind {
    let graph = required_ref(reader, fields, "graph");
    let next = match reader.required(fields, "next") {
        Some(at) if at.is_text() => reader
            .reference(&at)
            .map_or(CallNext::Invalid, CallNext::One),
        Some(at) => {
            let entries = reader.entries(&at);
            let mut targets = IndexMap::new();
            for (outcome, at) in entries {
                if let Some(target) = reader.reference(&at) {
                    targets.insert(outcome, target);
                }
            }
            if targets.is_empty() {
                reader.error(&at, "needs a node, or a node for each outcome");
                CallNext::Invalid
            } else {
                CallNext::ByOutcome {
                    targets,
                    origin: at.origin(),
                }
            }
        }
        None => CallNext::Invalid,
    };
    NodeKind::Call { graph, next }
}
