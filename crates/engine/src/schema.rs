//! JSON Schemas (draft-07) that carry a project's own names, so that an editor
//! can offer them.

use serde_json::{Map, Value as Json, json};

use crate::check::{choice_nodes, outcomes};
use crate::formula::Registry;
use crate::load::reader::{FUNCTIONS, RESERVED, valid_name};
use crate::load::state::usable;
use crate::model::{Graph, Project, VarType};
use crate::module::Use;

/// One generated schema.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SchemaFile {
    /// Where to write it, relative to the schema folder.
    pub path: String,
    /// The project files it describes, relative to the project folder.
    pub applies_to: Vec<String>,
    /// The schema as JSON text.
    pub content: String,
}

const NAME: &str = "^[a-z][a-z0-9_]*$";

/// The names of the modules that can be used in each place.
#[derive(Debug)]
pub(crate) struct Modules {
    effects: Vec<String>,
    stacking: Vec<String>,
}

impl Modules {
    pub fn new(registry: &Registry) -> Self {
        let names = |used| registry.module_names(used).map(str::to_string).collect();
        Self {
            effects: names(Use::Effects),
            stacking: names(Use::Stacking),
        }
    }
}

pub(crate) fn generate(project: &Project, modules: &Modules) -> Vec<SchemaFile> {
    let names = Names::new(project, modules);
    let files = &project.files;
    let mut schemas = vec![
        file("game", vec!["game.yaml".into()], game(&names)),
        file("state", files.state.clone(), state()),
        file("items", files.items.clone(), items(&names)),
        file("statuses", files.statuses.clone(), statuses(&names)),
        file("policies", files.policies.clone(), policies(project)),
        file("metrics", files.metrics.clone(), metrics(&names)),
    ];
    for (id, graph) in &project.graphs {
        // Named after the file, which is safe and unique even if ids are not.
        schemas.push(file(
            &format!("graph/{}", graph.file),
            vec![graph.file.to_string()],
            graph_schema(project, &names, id, graph),
        ));
    }
    schemas
}

fn file(name: &str, applies_to: Vec<String>, mut schema: Json) -> SchemaFile {
    schema["$schema"] = json!("http://json-schema.org/draft-07/schema#");
    let mut content = format!("{schema:#}");
    content.push('\n');
    SchemaFile {
        path: format!("{name}.schema.json"),
        applies_to,
        content,
    }
}

/// The names of a project, in file order.
struct Names<'a> {
    events: Vec<&'a str>,
    statuses: Vec<&'a str>,
    collections: Vec<&'a str>,
    variables: Vec<&'a str>,
    numbers: Vec<&'a str>,
    graphs: Vec<&'a str>,
    do_modules: Vec<&'a str>,
    stacking_modules: Vec<&'a str>,
}

impl<'a> Names<'a> {
    fn new(project: &'a Project, modules: &'a Modules) -> Self {
        let numbers = project
            .variables
            .iter()
            .filter(|(_, v)| matches!(v.ty, VarType::Number | VarType::Invalid))
            .map(|(name, _)| name);
        Self {
            events: usable(project.events.iter()),
            statuses: usable(project.statuses.keys()),
            collections: usable(project.collections.keys()),
            variables: usable(project.variables.keys()),
            numbers: usable(numbers),
            graphs: usable(project.graphs.keys()),
            do_modules: modules.effects.iter().map(String::as_str).collect(),
            stacking_modules: modules.stacking.iter().map(String::as_str).collect(),
        }
    }
}

/// A string limited to `names`. With none declared there is nothing to offer,
/// and `mcb validate` reports the use.
fn one_of(names: &[&str], description: &str) -> Json {
    if names.is_empty() {
        json!({ "type": "string", "description": description })
    } else {
        json!({ "type": "string", "enum": names, "description": description })
    }
}

/// A mapping with exactly these properties.
fn object(properties: Json, required: &[&str], description: &str) -> Json {
    let mut properties = properties;
    if properties.get("note").is_none() {
        properties["note"] = json!({
            "type": "string",
            "description": "A comment that survives the file being rewritten."
        });
    }
    let mut schema = json!({
        "type": "object",
        "description": description,
        "properties": properties,
        "additionalProperties": false,
    });
    if !required.is_empty() {
        schema["required"] = json!(required);
    }
    schema
}

/// A mapping from names chosen here to definitions. It may be left empty.
fn named(definition: Json, description: &str) -> Json {
    json!({
        "type": ["object", "null"],
        "description": description,
        "propertyNames": { "pattern": NAME },
        "additionalProperties": definition,
    })
}

/// A definition whose fields depend on its `type`.
///
/// The YAML language server offers the values of only the best-matching branch
/// of an `anyOf`, so every type is also listed beside it.
fn by_type(kinds: Vec<Json>, types: &[&str], description: &str) -> Json {
    json!({
        "type": "object",
        "required": ["type"],
        "properties": {
            "type": { "type": "string", "enum": types, "description": description },
        },
        "anyOf": kinds,
    })
}

/// A mapping whose names formulas use, so some words are taken.
fn formula_names(definition: Json, description: &str) -> Json {
    let mut schema = named(definition, description);
    schema["propertyNames"]["not"] = json!({ "enum": RESERVED });
    schema
}

/// Lets a definition with only optional fields be left empty.
fn or_empty(mut schema: Json) -> Json {
    schema["type"] = json!(["object", "null"]);
    schema
}

fn name(description: &str) -> Json {
    json!({ "type": "string", "pattern": NAME, "description": description })
}

fn list(items: Json, description: &str) -> Json {
    json!({ "type": "array", "items": items, "description": description })
}

fn positive(description: &str) -> Json {
    json!({ "type": "integer", "minimum": 1, "description": description })
}

fn number(description: &str) -> Json {
    json!({ "type": ["number", "string"], "description": description })
}

fn condition(description: &str) -> Json {
    json!({ "type": ["boolean", "string"], "description": description })
}

fn weight() -> Json {
    json!({
        "type": ["number", "string"],
        "minimum": 0,
        "description": "Relative weight: a number of 0 or more, or a formula."
    })
}

fn value(description: &str) -> Json {
    json!({ "type": ["number", "boolean", "string"], "description": description })
}

fn game(names: &Names) -> Json {
    let files = |description: &str| {
        json!({
            "type": ["string", "array"],
            "items": { "type": "string" },
            "minItems": 1,
            "description": description,
        })
    };
    let include = object(
        json!({
            "state": files("State files: variables, collections and tables."),
            "items": files("Item files."),
            "statuses": files("Status files."),
            "graphs": files("Graph files, one graph each."),
            "policies": files("Policy files."),
            "metrics": files("Metric files."),
        }),
        &["state", "graphs"],
        "Files that make up the project, relative to this one.",
    );
    let mut event = name("An event the project raises. 'run_end' is built in.");
    event["not"] = json!({ "const": "run_end" });
    object(
        json!({
            "version": { "const": 1, "description": "Format version." },
            "name": { "type": "string", "description": "Display name." },
            "start": one_of(&names.graphs, "Graph where a run begins."),
            "include": include,
            "events": list(event, "Every event the project raises."),
            "limits": object(
                json!({
                    "steps": positive("Steps per run; default 10000."),
                    "event_depth": positive("Events raised within events; default 10."),
                }),
                &[],
                "Exceeding a limit is an error.",
            ),
        }),
        &["version", "start", "include"],
        "An mcbuilder project.",
    )
}

fn state() -> Json {
    let lasts = json!({
        "enum": ["run", "campaign"],
        "description": "How long it persists; default run."
    });
    let variable = |ty: &str, start: Json| {
        let mut properties = json!({
            "type": { "const": ty, "description": "The type of the variable." },
            "start": start,
            "lasts": lasts,
        });
        let mut required = vec!["type", "start"];
        if ty == "text" {
            properties["values"] = json!({
                "type": "array",
                "items": { "type": "string" },
                "minItems": 1,
                "uniqueItems": true,
                "description": "Every allowed text."
            });
            required.push("values");
        }
        object(properties, &required, "A variable.")
    };
    let start = |ty: &str| json!({ "type": ty, "description": "The initial value." });
    let collection = or_empty(object(
        json!({
            "active": { "type": "boolean", "description": "Whether its items react to events; default false." },
            "capacity": positive("Maximum number of items."),
            "lasts": lasts,
        }),
        &[],
        "An ordered list of items.",
    ));
    let table = json!({
        "type": ["object", "null"],
        "description": "A lookup from a number or text key to a number.",
        "properties": { "note": { "type": ["string", "number"] } },
        "additionalProperties": { "type": "number" },
    });
    or_empty(object(
        json!({
            "variables": formula_names(
                by_type(
                    vec![
                        variable("number", start("number")),
                        variable("boolean", start("boolean")),
                        variable("text", start("string")),
                    ],
                    &["number", "boolean", "text"],
                    "The type of the variable.",
                ),
                "State variables.",
            ),
            "collections": formula_names(collection, "Item collections."),
            "tables": formula_names(table, "Lookup tables, read as table[key]."),
        }),
        &[],
        "A state file.",
    ))
}

fn module_name(description: &str) -> Json {
    let mut schema = name(description);
    schema["not"] = json!({ "enum": ([&RESERVED[..], &FUNCTIONS[..]].concat()) });
    schema
}

fn parameters() -> Json {
    named(
        value("A value, or a formula worked out each time the module runs."),
        "Parameters of the module.",
    )
}

/// The effects allowed in a `do` list.
fn effects(names: &Names, may_move: bool) -> Json {
    let effect = |key: &str, subject: Json, other: Option<(&str, Json)>, description: &str| {
        let mut properties = Map::new();
        properties.insert(key.into(), subject);
        let mut required = vec![key];
        if let Some((other, schema)) = other {
            properties.insert(other.into(), schema);
            required.push(other);
        }
        object(Json::Object(properties), &required, description)
    };
    let mut kinds = vec![
        effect(
            "set",
            one_of(&names.variables, "The variable to replace."),
            Some(("to", value("The new value, or a formula."))),
            "Replace a variable.",
        ),
        effect(
            "add",
            one_of(&names.numbers, "The number variable to add to."),
            Some(("by", number("The amount, or a formula."))),
            "Add to a number variable.",
        ),
        effect(
            "emit",
            one_of(&names.events, "The event to raise."),
            None,
            "Raise an event.",
        ),
        effect(
            "gain",
            one_of(&names.statuses, "The status to gain."),
            None,
            "Add one stack of a status.",
        ),
    ];
    kinds.push(effect(
        "module",
        one_of(
            &names.do_modules,
            "The module to run; it returns effects to apply.",
        ),
        None,
        "Run a module.",
    ));
    // `with` is optional, unlike the second field of the other effects.
    if let Some(module) = kinds.last_mut() {
        module["properties"]["with"] = parameters();
    }
    if may_move {
        kinds.push(effect(
            "move",
            json!({ "const": "item", "description": "The picked item." }),
            Some((
                "to",
                one_of(&names.collections, "The destination collection."),
            )),
            "Move the picked item.",
        ));
    }
    list(json!({ "anyOf": kinds }), "Effects, run in order.")
}

fn modifiers(names: &Names) -> Json {
    list(
        object(
            json!({
                "event": one_of(&names.events, "The event reacted to."),
                "if": condition("React only when true."),
                "do": effects(names, false),
            }),
            &["event", "do"],
            "A reaction to an event.",
        ),
        "Reactions to events.",
    )
}

fn items(names: &Names) -> Json {
    let item = or_empty(object(
        json!({
            "tags": list(name("A tag."), "Tags, for count() and tagged()."),
            "attrs": named(
                json!({ "type": ["number", "boolean", "string"] }),
                "Fixed values, read as item.name. A name has one type across items.",
            ),
            "modifiers": modifiers(names),
        }),
        &[],
        "An item.",
    ));
    named(item, "Items by name.")
}

fn statuses(names: &Names) -> Json {
    let expires = object(
        json!({
            "after": {
                "type": ["integer", "string"],
                "minimum": 1,
                "description": "How many of the event a stack lasts: a whole number of 1 or more, \
                                or a formula worked out when the stack is gained."
            },
            "event": one_of(&names.events, "The event counted."),
        }),
        &["after", "event"],
        "When stacks end.",
    );
    let stacking = object(
        json!({
            "module": one_of(
                &names.stacking_modules,
                "A built-in stacking rule or a module of the project.",
            ),
            "with": parameters(),
        }),
        &["module"],
        "How stacks end; the default is 'separate'.",
    );
    let status = object(
        json!({ "modifiers": modifiers(names), "expires": expires, "stacking": stacking }),
        &["modifiers", "expires"],
        "A status. Each gain adds a stack with its own countdown.",
    );
    named(status, "Statuses by name.")
}

fn policies(project: &Project) -> Json {
    let mut scores = Map::new();
    let mut required = Vec::new();
    for (key, options) in choice_nodes(project) {
        let options: Vec<&str> = options.into_iter().filter(|o| valid_name(o)).collect();
        let properties: Map<String, Json> = options
            .iter()
            .map(|option| {
                let description = format!("Score of '{option}': a number or a formula.");
                ((*option).to_string(), number(&description))
            })
            .collect();
        let schema = object(
            Json::Object(properties),
            &options,
            &format!("A score for each option of {key}."),
        );
        required.push(key.clone());
        scores.insert(key, schema);
    }
    let required: Vec<&str> = required.iter().map(String::as_str).collect();
    let random = object(
        json!({ "type": { "const": "random" } }),
        &["type"],
        "Picks evenly among the available options.",
    );
    let weighted = object(
        json!({
            "type": { "const": "weighted" },
            "scores": object(
                Json::Object(scores),
                &required,
                "Scores for every choice node, as graph.node.",
            ),
        }),
        &["type", "scores"],
        "Picks the highest score; the first wins a tie.",
    );
    let policy = by_type(
        vec![random, weighted],
        &["random", "weighted"],
        "How the policy chooses.",
    );
    named(policy, "Policies by name.")
}

fn metrics(names: &Names) -> Json {
    let mut at = names.events.clone();
    at.push("run_end");
    let metric = object(
        json!({
            "value": value("What to record: a formula or a plain value."),
            "at": one_of(&at, "The event at which to record."),
            "by": value("A formula to group results by."),
        }),
        &["value", "at"],
        "A recorded value.",
    );
    named(metric, "Metrics by name.")
}

fn graph_schema(project: &Project, names: &Names, id: &str, graph: &Graph) -> Json {
    let nodes = usable(graph.nodes.keys());
    let node = |description: &str| one_of(&nodes, description);
    let next = || node("The following node.");
    let kind = |kind: &str, mut properties: Json, required: &[&str], description: &str| {
        properties["type"] = json!({ "const": kind, "description": description });
        let required: Vec<&str> = ["type"].iter().chain(required).copied().collect();
        object(properties, &required, description)
    };

    let case = object(
        json!({ "if": condition("Taken when true."), "next": node("The node to go to.") }),
        &["if", "next"],
        "A case; the first match wins.",
    );
    let outcome = object(
        json!({ "weight": weight(), "do": effects(names, false), "next": next() }),
        &["weight"],
        "A random outcome.",
    );
    let chosen = or_empty(object(
        json!({ "do": effects(names, false), "next": next() }),
        &[],
        "An outcome the module may pick.",
    ));
    let draw = object(
        json!({
            "from": { "const": "items" },
            "count": positive("How many to draw."),
            "into": one_of(&names.collections, "Emptied, then filled."),
            "exclude": list(
                one_of(&names.collections, "A collection."),
                "Items in these collections cannot be drawn.",
            ),
            "weight": weight(),
        }),
        &["from", "count", "into"],
        "Draws items without replacement.",
    );
    let option = or_empty(object(
        json!({
            "if": condition("Whether the option is available."),
            "do": effects(names, false),
            "next": next(),
        }),
        &[],
        "An option.",
    ));
    let pick = object(
        json!({
            "from": one_of(&names.collections, "The collection picked from."),
            "if": condition("Which items may be picked."),
        }),
        &["from"],
        "Choose an item.",
    );
    let branches = |definition: Json, description: &str| {
        let mut schema = named(definition, description);
        schema["type"] = json!("object");
        schema["minProperties"] = json!(1);
        schema
    };

    let mut kinds = vec![
        kind(
            "effect",
            json!({ "do": effects(names, false), "next": next() }),
            &["do", "next"],
            "Runs effects.",
        ),
        kind(
            "check",
            json!({
                "cases": list(case, "Tried in order."),
                "else": node("The node when no case matches."),
            }),
            &["cases", "else"],
            "Branches on conditions.",
        ),
        kind(
            "chance",
            json!({
                "outcomes": branches(outcome, "Named outcomes."),
                "next": node("Default for outcomes without 'next'."),
            }),
            &["outcomes"],
            "A weighted random outcome.",
        ),
        kind(
            "chance",
            json!({
                "module": module_name("The module that picks an outcome."),
                "with": parameters(),
                "outcomes": branches(chosen, "Named outcomes, without weights."),
                "next": node("Default for outcomes without 'next'."),
            }),
            &["module", "outcomes"],
            "An outcome picked by a module.",
        ),
        kind(
            "chance",
            json!({ "draw": draw, "next": next() }),
            &["draw", "next"],
            "Draws items at random.",
        ),
        kind(
            "choice",
            json!({
                "options": branches(option, "Named options."),
                "next": node("Default for options without 'next'."),
            }),
            &["options"],
            "A choice between options.",
        ),
        kind(
            "choice",
            json!({
                "pick": pick,
                "do": effects(names, true),
                "next": node("The node after picking."),
                "pass": node("The node when nothing is picked."),
            }),
            &["pick", "next", "pass"],
            "A choice of an item.",
        ),
        kind(
            "end",
            json!({
                "outcome": name("The outcome reported to the caller."),
                "do": effects(names, false),
            }),
            &[],
            "Ends the graph.",
        ),
    ];
    // One shape per graph, so that its outcomes can be offered.
    for target in &names.graphs {
        let (outcomes, unnamed) = outcomes(&project.graphs[*target]);
        let mut after = vec![node("The node to return to.")];
        let outcomes: Vec<&str> = outcomes.into_iter().filter(|o| valid_name(o)).collect();
        if !unnamed && !outcomes.is_empty() {
            let properties: Map<String, Json> = outcomes
                .iter()
                .map(|outcome| {
                    let description = format!("The node after outcome '{outcome}'.");
                    ((*outcome).to_string(), node(&description))
                })
                .collect();
            after.push(json!({
                "type": "object",
                "description": "A node for each outcome.",
                "properties": properties,
                "required": outcomes,
                "additionalProperties": false,
            }));
        }
        kinds.push(kind(
            "call",
            json!({
                "graph": { "const": target, "description": "The graph to run." },
                "next": { "anyOf": after },
            }),
            &["graph", "next"],
            "Runs another graph.",
        ));
    }

    let graph_id = if valid_name(id) {
        json!({ "const": id, "description": "The name of this graph." })
    } else {
        name("The name of this graph.")
    };
    let node_kinds = by_type(
        kinds,
        &["effect", "check", "chance", "choice", "call", "end"],
        "What the node does.",
    );
    let mut definitions = named(node_kinds, "The nodes of the graph.");
    definitions["type"] = json!("object");
    object(
        json!({
            "id": graph_id,
            "entry": node("The first node."),
            "nodes": definitions,
        }),
        &["id", "entry", "nodes"],
        "A graph. Nodes link only within it.",
    )
}
