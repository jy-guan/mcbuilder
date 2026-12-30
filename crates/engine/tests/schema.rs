//! The generated JSON Schemas, checked with a real validator.

mod common;

use common::Tower;
use mcbuilder_engine::SchemaFile;
use mcbuilder_engine::formula::Parameter;
use mcbuilder_engine::module::{Input, Module, Use};
use serde_json::Value;

fn schemas(tower: &Tower) -> Vec<SchemaFile> {
    tower.load().schemas().expect("readable files")
}

fn schema_for<'a>(schemas: &'a [SchemaFile], file: &str) -> &'a SchemaFile {
    schemas
        .iter()
        .find(|s| s.applies_to.iter().any(|f| f == file))
        .unwrap_or_else(|| panic!("no schema for {file}"))
}

/// Whether `file` of `tower` passes the schema that `schemas` has for it.
fn passes(schemas: &[SchemaFile], tower: &Tower, file: &str) -> bool {
    let schema: Value = serde_json::from_str(&schema_for(schemas, file).content).unwrap();
    assert!(jsonschema::draft7::meta::is_valid(&schema), "{file}");
    let validator = jsonschema::draft7::new(&schema).unwrap();
    let options = serde_saphyr::options! { strict_booleans: true };
    let instance: Value = serde_saphyr::from_str_with_options(&tower.0[file], options).unwrap();
    validator.is_valid(&instance)
}

#[test]
fn tower_passes_its_own_schemas() {
    let tower = Tower::new();
    let schemas = schemas(&tower);
    for file in common::FILES {
        assert!(passes(&schemas, &tower, file), "{file}");
    }
}

#[test]
fn schemas_are_stable() {
    assert_eq!(schemas(&Tower::new()), schemas(&Tower::new()));
}

#[test]
fn every_type_is_offered_beside_the_branches() {
    let schemas = schemas(&Tower::new());
    let cases = [
        (
            "graphs/climb.yaml",
            "/properties/nodes/additionalProperties",
            &["effect", "check", "chance", "choice", "call", "end"][..],
        ),
        (
            "state.yaml",
            "/properties/variables/additionalProperties",
            &["number", "boolean", "text"],
        ),
        (
            "policies.yaml",
            "/additionalProperties",
            &["random", "weighted"],
        ),
    ];
    for (file, pointer, types) in cases {
        let schema: Value = serde_json::from_str(&schema_for(&schemas, file).content).unwrap();
        let union = schema.pointer(pointer).unwrap();
        assert!(union["anyOf"].is_array(), "{file}");
        assert_eq!(union["type"], "object");
        assert_eq!(union["required"], serde_json::json!(["type"]));
        assert_eq!(
            union["properties"]["type"]["enum"],
            serde_json::json!(types)
        );
    }
}

#[test]
fn wrong_names_and_values_fail() {
    let good = schemas(&Tower::new());
    #[rustfmt::skip]
    let edits = [
        ("project.yaml", "start: climb", "start: climbb"),
        ("project.yaml", "fight_end]", "fight_end, run_end]"),
        ("project.yaml", "version: 1", "version: 2"),
        ("project.yaml", "limits:", "limit:"),
        // Signals.
        ("project.yaml", "win: win", "win: lose"),
        ("project.yaml", "progress: floor_reached", "progress: fight_margin"),
        ("project.yaml", "margin: final_margin", "margin: nope"),
        ("project.yaml", "power: fight_margin", "power: gold_left"),
        ("project.yaml", "near: 3", "near: -1"),
        ("project.yaml", "near: 3", "near: \"3\""),
        ("project.yaml", "  margin: final_margin", "  note: without one"),
        ("project.yaml", "near: 3", "nearly: 3"),
        // Events.
        ("items.yaml", "event: strike", "event: strik"),
        ("items.yaml", "event: strike", "event: run_end"),
        ("statuses.yaml", "event: fight_end", "event: nope"),
        ("metrics.yaml", "at: run_end", "at: nope"),
        ("graphs/fight.yaml", "emit: strike", "emit: nope"),
        // Variables, statuses and collections.
        ("items.yaml", "add: damage", "add: nope"),
        ("items.yaml", "add: damage", "add: crit"),
        ("items.yaml", "set: mult", "set: nope"),
        ("graphs/climb.yaml", "gain: focused", "gain: nope"),
        ("graphs/shop.yaml", "exclude: [owned]", "exclude: [nope]"),
        ("graphs/shop.yaml", "into: offers", "into: nope"),
        ("graphs/shop.yaml", "from: offers", "from: nope"),
        ("graphs/shop.yaml", "to: owned", "to: nope"),
        // Move outside a pick node.
        ("graphs/climb.yaml", "{ add: floor, by: 1 }", "{ move: item, to: owned }"),
        // Nodes: an unknown one, and one of another graph.
        ("graphs/climb.yaml", "next: at_top", "next: nope"),
        ("graphs/climb.yaml", "next: at_top", "next: swing"),
        ("graphs/shop.yaml", "pass: leave", "pass: between"),
        ("graphs/fight.yaml", "entry: ready", "entry: stock"),
        // Graphs and outcomes.
        ("graphs/climb.yaml", "graph: fight", "graph: nope"),
        ("graphs/climb.yaml", "failed: lose", "faild: lose"),
        ("graphs/climb.yaml", ", failed: lose", ""),
        // Policy keys and options.
        ("policies.yaml", "climb.between:", "climb.betwen:"),
        ("policies.yaml", "train: \"4\"", "trian: \"4\""),
        ("policies.yaml", "pass: \"0\"", "skip: \"0\""),
        // Words of formulas.
        ("state.yaml", "floor: {", "item: {"),
        ("state.yaml", "offers:", "or:"),
        ("state.yaml", "floor_target:", "not:"),
        // Unknown fields and wrong types.
        ("state.yaml", "start: 4", "start: \"4\""),
        ("state.yaml", "capacity: 3", "capacty: 3"),
        ("items.yaml", "tags: [blade]", "tag: [blade]"),
        ("statuses.yaml", "after: 2", "after: 0"),
        ("statuses.yaml", "after: 2", "after: true"),
        ("statuses.yaml", "after: 2", "after: 2, together: true"),
        ("graphs/fight.yaml", "weight: 30", "weight: -1"),
        ("graphs/shop.yaml", "count: 2", "count: 0"),
        ("graphs/shop.yaml", "count: 2", "count: 2\n      keep: 1"),
    ];
    for (file, from, to) in edits {
        let tower = Tower::new().edit(file, from, to);
        assert!(!passes(&good, &tower, file), "{file}: {to:?} passed");
    }
}

#[test]
fn a_draw_may_say_whether_to_keep() {
    for value in ["true", "\"gold > 0\""] {
        let keep = format!("count: 2\n      keep: {value}");
        let tower = Tower::new().edit("graphs/shop.yaml", "count: 2", &keep);
        assert!(
            passes(&schemas(&tower), &tower, "graphs/shop.yaml"),
            "{value}"
        );
    }
}

#[test]
fn formula_expiry_passes() {
    let tower = Tower::new()
        .edit("items.yaml", "tags: [speed]", "tags: [speed, lasting]")
        .edit(
            "statuses.yaml",
            "after: 2",
            "after: \"2 + count(owned, 'lasting')\"",
        );
    assert!(tower.errors().is_empty());
    assert!(passes(&schemas(&tower), &tower, "statuses.yaml"));
}

#[test]
fn module_uses_pass() {
    let tower = Tower::with_modules();
    let schemas = schemas(&tower);
    for file in common::FILES {
        assert!(passes(&schemas, &tower, file), "{file}");
    }
    // A project may supply its own stacking module.
    let own = tower.edit("statuses.yaml", "module: together", "module: highest_only");
    assert!(!passes(&schemas, &own, "statuses.yaml"));
    let mut registry = common::registry();
    registry.register_module("highest_only", HighestOnly);
    let registered = own.load_with(&registry).schemas().unwrap();
    assert!(passes(&registered, &own, "statuses.yaml"));
}

struct HighestOnly;

impl Module for HighestOnly {
    fn inputs(&self) -> Vec<Input> {
        vec![Input::optional("when", Parameter::Boolean)]
    }

    fn uses(&self) -> Vec<Use> {
        vec![Use::Stacking]
    }
}

#[test]
fn each_place_offers_its_own_modules() {
    let schemas = schemas(&Tower::new());
    let climb = &schema_for(&schemas, "graphs/climb.yaml").content;
    let statuses = &schema_for(&schemas, "statuses.yaml").content;
    for (schema, names) in [
        (climb, serde_json::json!(["bonus"])),
        (statuses, serde_json::json!(["separate", "together"])),
    ] {
        let schema: Value = serde_json::from_str(schema).unwrap();
        assert!(holds(&schema, &names), "{names}");
    }
}

/// Whether `wanted` is the `enum` of some part of a schema.
fn holds(schema: &Value, wanted: &Value) -> bool {
    match schema {
        Value::Object(map) => {
            map.get("enum") == Some(wanted) || map.values().any(|value| holds(value, wanted))
        }
        Value::Array(list) => list.iter().any(|value| holds(value, wanted)),
        _ => false,
    }
}

#[test]
fn wrong_module_uses_fail() {
    let good = schemas(&Tower::new());
    #[rustfmt::skip]
    let edits = [
        ("graphs/fight.yaml", "miss: { ", "miss: { weight: 1, "),
        ("graphs/fight.yaml", "module: swing_table", "module: floor"),
        ("graphs/fight.yaml", "module: swing_table", "modul: swing_table"),
        ("graphs/climb.yaml", "{ module: bonus }", "{ module: bonus, to: 1 }"),
        ("statuses.yaml", "module: together,", "module: together, when: 1,"),
        ("statuses.yaml", "module: together", "module: Together"),
    ];
    for (file, from, to) in edits {
        let tower = Tower::with_modules().edit(file, from, to);
        assert!(!passes(&good, &tower, file), "{file}: {to:?} passed");
    }
    #[rustfmt::skip]
    let edits = [
        ("graphs/shop.yaml", "    draw:\n", "    module: my_draw\n    draw:\n"),
        ("graphs/fight.yaml", "    outcomes:\n", "    with: {}\n    outcomes:\n"),
    ];
    for (file, from, to) in edits {
        let tower = Tower::new().edit(file, from, to);
        assert!(!passes(&good, &tower, file), "{file}: {to:?} passed");
    }
}

#[test]
fn broken_names_do_not_block_schemas() {
    let tower = Tower::new()
        .edit("project.yaml", "start: climb", "start: nope")
        .edit("graphs/climb.yaml", "next: at_top", "next: nope")
        .edit("graphs/shop.yaml", "type: end", "type: nope")
        .edit("items.yaml", "event: strike", "event: nope")
        .edit(
            "state.yaml",
            "type: number, start: 4",
            "type: nmber, start: 4",
        )
        .edit("graphs/fight.yaml", "id: fight", "id: ../../x");
    assert!(!tower.errors().is_empty());
    let schemas = schemas(&tower);
    // The schemas still offer names, those of broken definitions too.
    let shop = &schema_for(&schemas, "graphs/shop.yaml").content;
    assert!(shop.contains("\"leave\""));
    assert!(
        schema_for(&schemas, "items.yaml")
            .content
            .contains("\"gold\"")
    );
    // Bad names never become file names.
    assert!(schemas.iter().all(|s| !s.path.contains("..")));
    for file in common::FILES {
        passes(&schemas, &tower, file);
    }
}

#[test]
fn a_project_with_nothing_declared_has_usable_schemas() {
    let tower = Tower::new()
        .set(
            "project.yaml",
            "version: 1\nstart: a\ninclude: { state: state.yaml, graphs: graphs/fight.yaml }\n",
        )
        .set("state.yaml", "")
        .set(
            "graphs/fight.yaml",
            "id: a\nentry: b\nnodes:\n  b: { type: end }\n",
        );
    assert!(tower.errors().is_empty(), "{:?}", tower.errors());
    let schemas = schemas(&tower);
    for file in ["project.yaml", "state.yaml", "graphs/fight.yaml"] {
        assert!(passes(&schemas, &tower, file), "{file}");
    }
}
