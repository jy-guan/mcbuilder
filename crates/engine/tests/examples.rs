//! The example projects, loaded from disk. `examples/dice` and
//! `examples/balatro` need their own modules, so each is tested in its own
//! crate.

mod common;

use std::num::NonZeroUsize;

use mcbuilder_engine::Loaded;
use mcbuilder_engine::runtime::Model;
use serde_json::Value;

use crate::common::{build, close, example};

const EXAMPLES: [&str; 5] = ["coinflip", "tower", "shop", "target", "deck"];

fn model(name: &str) -> Model {
    build(&example(name).into_project().unwrap())
}

#[test]
fn every_example_is_valid_and_can_be_built() {
    for name in EXAMPLES {
        assert_eq!(example(name).errors(), [], "{name}");
        model(name);
    }
    for (name, module) in [("dice", "best_die"), ("balatro", "poker_")] {
        let errors = example(name).into_project().unwrap_err();
        let expected = format!("no module called '{module}");
        assert!(errors[0].message.starts_with(&expected), "{errors:#?}");
    }
}

#[test]
fn the_new_examples_run_under_every_policy() {
    for name in ["shop", "target"] {
        let model = model(name);
        let policies: Vec<&str> = model.policies().collect();
        assert!(policies.len() > 1);
        for policy in policies {
            let wins = win_rate(&model, policy, 2000);
            assert!(wins > 0.0, "{name} {policy}");
        }
    }
}

#[test]
fn the_shop_has_the_chances_its_note_gives() {
    let model = model("shop");
    for (policy, expected) in [
        ("priciest", 1.0),
        ("cheapest", 5.0 / 12.0),
        ("random", 1.0 / 3.0),
    ] {
        let start = model.start(model.policy(policy), 0, 0).into_snapshot();
        let solution = model.solve(start, 1000).unwrap();
        close(
            solution.chance(|end| model.outcome(end.node) == Some("win")),
            expected,
        );
    }
}

fn win_rate(model: &Model, policy: &str, runs: u64) -> f64 {
    let wins = common::simulate(
        model,
        model.policy(policy),
        1,
        runs,
        NonZeroUsize::new(8).unwrap(),
        || 0u64,
        |wins, snapshot| {
            *wins += u64::from(model.outcome(snapshot.end().unwrap()) == Some("win"));
        },
        |wins, part| *wins += part,
    )
    .unwrap();
    wins as f64 / runs as f64
}

#[test]
fn tower_wins_as_often_as_an_independent_script_says() {
    let model = model("tower");
    let runs = 200_000;
    // The script played 60,000 runs, so both samples have an error. Its
    // results are rounded to a tenth of a percent.
    for (policy, expected) in [("big_spender", 0.113), ("random", 0.021)] {
        let found = win_rate(&model, policy, runs);
        let spread: f64 = expected * (1.0 - expected);
        let error = (spread / 60_000.0 + spread / runs as f64).sqrt();
        assert!(
            (found - expected).abs() < 4.0 * error + 0.0005,
            "{policy}: {found} against {expected}"
        );
    }
}

/// Whether `text`, as YAML, passes the schema that `loaded` has for `file`.
fn passes(loaded: &Loaded, file: &str, text: &str) -> bool {
    let schemas = loaded.schemas().expect("readable files");
    let schema = schemas
        .iter()
        .find(|s| s.applies_to.iter().any(|f| f == file))
        .unwrap_or_else(|| panic!("no schema for {file}"));
    let schema: Value = serde_json::from_str(&schema.content).unwrap();
    assert!(jsonschema::draft7::meta::is_valid(&schema), "{file}");
    let options = serde_saphyr::options! { strict_booleans: true };
    let instance: Value = serde_saphyr::from_str_with_options(text, options).unwrap();
    jsonschema::draft7::new(&schema)
        .unwrap()
        .is_valid(&instance)
}

fn read(name: &str, file: &str) -> String {
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples");
    std::fs::read_to_string(format!("{root}/{name}/{file}"))
        .unwrap()
        .replace("\r\n", "\n")
}

#[test]
fn every_example_passes_its_own_schemas() {
    for name in EXAMPLES {
        let loaded = example(name);
        let schemas = loaded.schemas().unwrap();
        for file in schemas.iter().flat_map(|schema| &schema.applies_to) {
            assert!(
                passes(&loaded, file, &read(name, file)),
                "{name}/{file} fails its schema"
            );
        }
    }
}

#[test]
fn schemas_offer_the_names_of_items_and_abilities() {
    let loaded = example("deck");
    let fails = |file: &str, from: &str, to: &str| {
        let good = read("deck", file);
        assert!(good.contains(from), "{from}");
        let text = good.replacen(from, to, 1);
        assert!(!passes(&loaded, file, &text), "{to:?} passed");
    };
    fails("state.yaml", "jab: 4", "jap: 4");
    fails("items.yaml", "add: item.hits", "add: item.hit");
    fails("items.yaml", "set: item.hits", "set: item.cost");
    fails("items.yaml", "hits: 0 }", "hits: none }");
    fails("items.yaml", "add: block, by: 5", "add: item.block, by: 5");
    fails("graphs/fight.yaml", "add: turn", "add: item.hits");
    fails("state.yaml", "jab: 4", "jab: 0");
    fails("state.yaml", "  spent:", "  items:");
    let fight = "graphs/fight.yaml";
    fails(fight, "use: play", "use: plan");
    fails(fight, "from: deck", "from: dock");
    fails(fight, "from: discard", "from: dis");
    fails(fight, "move: all", "move: some");
    fails(
        fight,
        "[{ move: all, from: discard, to: deck }]",
        "[{ use: play }]",
    );
    fails("items.yaml", "to: powers", "to: power");
    fails("items.yaml", "{ add: block, by: 5 }", "{ use: play }");
    fails(
        "items.yaml",
        "do: [{ add: foe, by: -3 }]",
        "do: [{ move: all, from: deck, to: hand }]",
    );
}

#[test]
fn schemas_check_the_entries_of_a_module() {
    let loaded = example("target");
    let file = "graphs/range.yaml";
    let good = read("target", file);
    let fails = |from: &str, to: &str| {
        assert!(good.contains(from), "{from}");
        let text = good.replacen(from, to, 1);
        assert!(!passes(&loaded, file, &text), "{to:?} passed");
    };
    fails("radius: 0.4", "radus: 0.4");
    fails("radius: 0.4", "radius: [1]");
    fails(", radius: 0.4", "");
    fails("circle:", "cirle:");
    fails("aim: { x: 0,", "aim: {");
    fails("hits: { focus: 1 }", "hits: {}");
    fails("hits: { focus: 1 }", "hits: { focus: 1, bands: [] }");
    fails("outline: [0.8", "outline: [true");
    fails("      outside: miss\n", "");
    fails("    with:\n", "    wit:\n");
    fails("module: spatial", "module: spatail");
    fails("module: spatial", "module: table");

    // Which outcomes there are is left for loading to check.
    let text = good.replacen("outside: miss", "outside: nothing", 1);
    assert!(passes(&loaded, file, &text));
}

#[test]
fn an_unknown_module_does_not_stop_schemas() {
    let loaded = example("dice");
    assert!(!loaded.errors().is_empty());
    assert!(loaded.schemas().is_some());
    // The registry has no such module, so the file does not pass.
    assert!(!passes(
        &loaded,
        "graphs/turn.yaml",
        &read("dice", "graphs/turn.yaml")
    ));
}
