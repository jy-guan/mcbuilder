//! JSON Schemas (draft-07) that carry a project's own names, so that an editor
//! can offer them.

use indexmap::IndexSet;
use serde_json::{Map, Value as Json, json};

use crate::check::{Place, choice_nodes, outcomes};
use crate::formula::{Parameter, Registry};
use crate::load::reader::{FUNCTIONS, RESERVED, valid_name};
use crate::load::state::usable;
use crate::module::{Input, Shape, Use};
use crate::project::{Graph, Metric, Project, VarType};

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

/// The modules that can be used in each place, with their inputs.
#[derive(Debug)]
pub(crate) struct Modules {
    effects: Vec<Usable>,
    chance: Vec<Usable>,
    stacking: Vec<Usable>,
}

#[derive(Debug)]
struct Usable {
    name: String,
    inputs: Vec<Input>,
}

impl Modules {
    pub fn new(registry: &Registry) -> Self {
        let usable = |used| {
            let modules = registry.usable(used);
            let modules = modules.map(|(name, inputs)| Usable {
                name: name.to_string(),
                inputs: inputs.to_vec(),
            });
            modules.collect()
        };
        Self {
            effects: usable(Use::Effects),
            chance: usable(Use::Chance),
            stacking: usable(Use::Stacking),
        }
    }
}

pub(crate) fn generate(project: &Project, modules: &Modules) -> Vec<SchemaFile> {
    let names = Names::new(project, modules);
    let files = &project.files;
    let mut schemas = vec![
        file(
            "project",
            vec!["project.yaml".into()],
            main_file(&names, project),
        ),
        file("state", files.state.clone(), state(&names)),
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
    /// The counters of all items, as effects name them.
    counters: Vec<String>,
    graphs: Vec<&'a str>,
    items: Vec<&'a str>,
    /// The ability names of all items.
    abilities: Vec<&'a str>,
    modules: &'a Modules,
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
            counters: {
                let items = project.items.values();
                let counters = items.flat_map(|item| item.counters.keys());
                let counters = usable(counters.collect::<IndexSet<_>>().into_iter());
                counters.iter().map(|name| format!("item.{name}")).collect()
            },
            graphs: usable(project.graphs.keys()),
            items: usable(project.items.keys()),
            abilities: {
                let items = project.items.values();
                let abilities = items.flat_map(|item| item.abilities.keys());
                usable(abilities.collect::<IndexSet<_>>().into_iter())
            },
            modules,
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

/// A mapping from names chosen here to definitions. It may be empty.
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
/// The YAML language server offers the values of only the best branch of an `anyOf`, so every type
/// also appears beside it.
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

/// A mapping with names that formulas use, so some words are not allowed.
fn formula_names(definition: Json, description: &str) -> Json {
    let mut schema = named(definition, description);
    schema["propertyNames"]["not"] = json!({ "enum": RESERVED });
    schema
}

/// Collections cannot be called `items`, which a draw takes to mean every item.
fn collection_names(definition: Json) -> Json {
    let mut schema = formula_names(definition, "Item collections.");
    let taken: Vec<&str> = RESERVED.into_iter().chain(["items"]).collect();
    schema["propertyNames"]["not"] = json!({ "enum": taken });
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

fn signals(project: &Project) -> Json {
    let start = project.start.as_ref();
    let start = start.and_then(|start| project.graphs.get(&start.name));
    let wins: Vec<&str> = start.map_or_else(Vec::new, |graph| {
        let names = outcomes(graph).0.into_iter();
        names.filter(|name| valid_name(name)).collect()
    });
    let metrics = |wanted: fn(&Metric) -> bool| {
        let metrics = project.metrics.iter().filter(|(_, m)| wanted(m));
        usable(metrics.map(|(name, _)| name))
    };
    let at_end = metrics(|m| m.at.as_ref().is_some_and(|at| at.name == "run_end"));
    let by = metrics(|m| m.by.is_some());
    let mut schema = object(
        json!({
            "win": one_of(&wins, "The outcome that counts as success."),
            "progress": one_of(&at_end, "A number at run_end: how far a run got."),
            "margin": one_of(&at_end, "A number at run_end: below 0 is a loss."),
            "near": {
                "type": "number",
                "minimum": 0,
                "description": "A loss with a margin of this much below 0 is a near miss."
            },
            "power": one_of(&by, "A metric whose `by` is the level."),
        }),
        &[],
        "Which outcome and metrics show how close and how varied the results are.",
    );
    schema["dependencies"] = json!({ "near": ["margin"] });
    schema
}

fn combos(names: &Names, project: &Project) -> Json {
    let tags: IndexSet<&str> = project
        .items
        .values()
        .flat_map(|item| item.tags.iter().map(String::as_str))
        .collect();
    let tags: Vec<&str> = tags.into_iter().collect();
    let nodes: Vec<String> = project
        .graphs
        .iter()
        .filter(|(id, _)| valid_name(id))
        .flat_map(|(id, graph)| {
            let names = graph.nodes.keys().filter(|name| valid_name(name));
            names.map(move |name| format!("{id}.{name}"))
        })
        .collect();
    let nodes: Vec<&str> = nodes.iter().map(String::as_str).collect();
    let signals = project.signals.as_ref();
    let win = signals.is_some_and(|signals| signals.win.is_some());
    let metrics = project
        .metrics
        .iter()
        .filter(|(name, m)| *name != "win" && m.at.as_ref().is_some_and(|at| at.name == "run_end"))
        .map(|(name, _)| name);
    let measures: Vec<&str> = win
        .then_some("win")
        .into_iter()
        .chain(usable(metrics))
        .collect();
    object(
        json!({
            "into": one_of(&names.collections, "The collection that receives the items."),
            "tag": one_of(&tags, "Only items with this tag are tried."),
            "at": one_of(&nodes, "Give the items before this node. Without it, at the start of a run."),
            "measure": one_of(&measures, "What to compare."),
        }),
        &["into"],
        "Which items `mcb combos` tries in pairs, and where they go.",
    )
}

fn main_file(names: &Names, project: &Project) -> Json {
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
                    "steps": positive("Steps per run. The default is 10000."),
                    "event_depth": positive("Events raised within events. The default is 10."),
                }),
                &[],
                "Exceeding a limit is an error.",
            ),
            "signals": signals(project),
            "combos": combos(names, project),
        }),
        &["version", "start", "include"],
        "An mcbuilder project.",
    )
}

fn state(names: &Names) -> Json {
    let lasts = json!({
        "enum": ["run", "campaign"],
        "description": "How long it persists. The default is run."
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
    let number_held = positive("How many it holds at first.");
    let held: Map<String, Json> = names
        .items
        .iter()
        .map(|item| ((*item).to_string(), number_held.clone()))
        .collect();
    let at_first = json!({
        "type": ["object", "null"],
        "description": "The items it holds at first, and how many of each.",
        "properties": held,
        "additionalProperties": false,
    });
    let mut collections = object(
        json!({
            "active": { "type": "boolean", "description": "Whether its items react to events. The default is false." },
            "capacity": positive("Maximum number of items."),
            "lasts": lasts,
            "start": at_first,
        }),
        &[],
        "An ordered list of items.",
    );
    collections = or_empty(collections);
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
            "collections": collection_names(collections),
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

/// The name of one of these modules. With none there is nothing to offer, and
/// `mcb validate` reports the use.
fn module_names(modules: &[Usable], description: &str) -> Json {
    let names: Vec<&str> = modules.iter().map(|m| m.name.as_str()).collect();
    if names.is_empty() {
        module_name(description)
    } else {
        one_of(&names, description)
    }
}

/// A mapping that uses a module: `module`, its own `with`, and these other fields.
///
/// With no module, any name and any entries are let through.
fn module_use(module: Option<&Usable>, mut properties: Json, description: &str) -> Json {
    let mut required = vec!["module"];
    match module {
        Some(module) => {
            properties["module"] = json!({ "const": module.name, "description": description });
            let needed = module.inputs.iter().any(|input| input.required);
            let mut with = fields_schema(&module.inputs);
            if needed {
                required.push("with");
            } else {
                with["type"] = json!(["object", "null"]);
            }
            properties["with"] = with;
        }
        None => {
            properties["module"] = module_name(description);
            properties["with"] = named(
                json!({ "description": "A value, or what the module takes." }),
                "Parameters of the module.",
            );
        }
    }
    object(properties, &required, description)
}

/// One use for each module, or one for any name if there is none.
fn each_module(modules: &[Usable]) -> Vec<Option<&Usable>> {
    if modules.is_empty() {
        vec![None]
    } else {
        modules.iter().map(Some).collect()
    }
}

/// A mapping with exactly the fields of the inputs of a module.
fn fields_schema(inputs: &[Input]) -> Json {
    let properties: Map<String, Json> = inputs
        .iter()
        .map(|input| (input.name.clone(), shape_schema(&input.shape)))
        .collect();
    let required: Vec<&str> = inputs
        .iter()
        .filter(|input| input.required)
        .map(|input| input.name.as_str())
        .collect();
    let mut schema = json!({
        "type": "object",
        "properties": properties,
        "additionalProperties": false,
    });
    if !required.is_empty() {
        schema["required"] = json!(required);
    }
    schema
}

/// What a `with` entry of this shape may hold. This does not limit names of outcomes, because the
/// load checks them.
fn shape_schema(shape: &Shape) -> Json {
    let mapping = |inner| json!({ "type": "object", "additionalProperties": shape_schema(inner) });
    match shape {
        Shape::Value(Parameter::Number) => number("A number, or a formula."),
        Shape::Value(Parameter::Boolean) => condition("True, false, or a formula."),
        Shape::Value(Parameter::Text) => json!({ "type": "string", "description": "A formula." }),
        Shape::Outcome => json!({ "type": "string", "description": "An outcome of the node." }),
        Shape::List(inner) => json!({ "type": "array", "items": shape_schema(inner) }),
        Shape::Map(inner) | Shape::Outcomes(inner) => mapping(inner),
        Shape::Fields(fields) => fields_schema(fields),
        Shape::OneOf(choices) => {
            let mut schema = fields_schema(choices);
            // Which are required does not matter here: exactly one is given.
            if let Some(map) = schema.as_object_mut() {
                map.remove("required");
            }
            schema["minProperties"] = json!(1);
            schema["maxProperties"] = json!(1);
            schema
        }
    }
}

/// The effects allowed in a `do` list.
fn effects(names: &Names, place: Place, has_item: bool) -> Json {
    // Where there is an item, its counters can be changed too.
    let counters = names.counters.iter().map(String::as_str);
    let counters: Vec<&str> = counters.filter(|_| has_item).collect();
    let variables = [&names.variables[..], &counters].concat();
    let numbers = [&names.numbers[..], &counters].concat();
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
            one_of(&variables, "The variable or counter to replace."),
            Some(("to", value("The new value, or a formula."))),
            "Replace a variable.",
        ),
        effect(
            "add",
            one_of(&numbers, "The number variable or counter to add to."),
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
    let modules = &names.modules.effects;
    for module in each_module(modules) {
        kinds.push(module_use(module, json!({}), "Run a module."));
    }
    if place == Place::Pick {
        kinds.push(effect(
            "use",
            one_of(&names.abilities, "The ability of the picked item to run."),
            None,
            "Run an ability of the picked item.",
        ));
    }
    let destination = || one_of(&names.collections, "The destination collection.");
    if matches!(place, Place::Pick | Place::Ability) {
        kinds.push(effect(
            "move",
            json!({ "const": "item", "description": "The picked item." }),
            Some(("to", destination())),
            "Move the picked item.",
        ));
    }
    if place != Place::Modifier {
        kinds.push(object(
            json!({
                "move": { "const": "all", "description": "Every item of a collection." },
                "from": one_of(&names.collections, "The collection emptied."),
                "to": destination(),
                "if": condition("Move only the items for which this is true."),
            }),
            &["move", "from", "to"],
            "Move every item of a collection to the end of another.",
        ));
    }
    let mut effect = json!({ "anyOf": kinds });
    if !modules.is_empty() {
        // Beside the branches, so that every module is offered.
        let names = module_names(modules, "The module to run. It returns effects to apply.");
        effect["properties"] = json!({ "module": names });
    }
    list(effect, "Effects, run in order.")
}

fn modifiers(names: &Names, has_item: bool) -> Json {
    list(
        object(
            json!({
                "event": one_of(&names.events, "The event reacted to."),
                "if": condition("React only when true."),
                "do": effects(names, Place::Modifier, has_item),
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
            "counters": named(
                json!({ "type": "number" }),
                "Numbers that each copy has, with their start values.",
            ),
            "modifiers": modifiers(names, true),
            "abilities": named(
                object(
                    json!({
                        "if": condition("Whether it can be used."),
                        "do": effects(names, Place::Ability, true),
                    }),
                    &["do"],
                    "What the item does when used.",
                ),
                "What the player can do with it, by name.",
            ),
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
    let modules = &names.modules.stacking;
    let description = "How stacks end. The default is 'separate'.";
    let uses: Vec<Json> = each_module(modules)
        .into_iter()
        .map(|module| module_use(module, json!({}), description))
        .collect();
    let stacking = json!({
        "type": "object",
        "description": description,
        "required": ["module"],
        "properties": {
            "module": module_names(modules, "A built-in stacking rule or a module of the project."),
        },
        "anyOf": uses,
    });
    let status = object(
        json!({ "modifiers": modifiers(names, false), "expires": expires, "stacking": stacking }),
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
        "Picks the highest score. The first one wins a tie.",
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
        json!({ "weight": weight(), "do": effects(names, Place::Node, false), "next": next() }),
        &["weight"],
        "A random outcome.",
    );
    let chosen = or_empty(object(
        json!({ "do": effects(names, Place::Node, false), "next": next() }),
        &[],
        "An outcome the module may pick.",
    ));
    let sources: Vec<&str> = ["items"]
        .into_iter()
        .chain(names.collections.iter().copied())
        .collect();
    let draw = object(
        json!({
            "from": one_of(&sources, "All the project's items, or a collection to take from."),
            "count": positive("How many to draw."),
            "into": one_of(&names.collections, "Emptied, then filled, unless keeping."),
            "exclude": list(
                one_of(&names.collections, "A collection."),
                "Items in these collections cannot be drawn.",
            ),
            "weight": weight(),
            "keep": condition("Whether to add to 'into' and not empty it first."),
        }),
        &["from", "count", "into"],
        "Draws items without replacement.",
    );
    let option = or_empty(object(
        json!({
            "if": condition("Whether the option is available."),
            "do": effects(names, Place::Node, false),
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
            json!({ "do": effects(names, Place::Node, false), "next": next() }),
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
                "do": effects(names, Place::Pick, true),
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
                "do": effects(names, Place::Node, false),
            }),
            &[],
            "Ends the graph.",
        ),
    ];
    let chance_modules = &names.modules.chance;
    for module in each_module(chance_modules) {
        let properties = json!({
            "type": { "const": "chance", "description": "An outcome weighed by a module." },
            "outcomes": branches(chosen.clone(), "Named outcomes, without weights."),
            "next": node("Default for outcomes without 'next'."),
        });
        let mut schema = module_use(module, properties, "An outcome weighed by a module.");
        if let Some(required) = schema["required"].as_array_mut() {
            required.extend([json!("type"), json!("outcomes")]);
        }
        kinds.push(schema);
    }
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
    let mut node_kinds = by_type(
        kinds,
        &["effect", "check", "chance", "choice", "call", "end"],
        "What the node does.",
    );
    if !chance_modules.is_empty() {
        let names = module_names(chance_modules, "The module that weighs the outcomes.");
        node_kinds["properties"]["module"] = names;
    }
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
