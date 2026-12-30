//! The project, loaded from this folder with its own module.

#[path = "../../../crates/engine/tests/common/mod.rs"]
mod common;

use std::sync::Arc;

use mcbuilder_engine::runtime::Model;
use mcbuilder_engine::{Loaded, Registry, load};

const ROOT: &str = env!("CARGO_MANIFEST_DIR");

fn read(file: &str) -> String {
    std::fs::read_to_string(format!("{ROOT}/{file}")).unwrap()
}

fn loaded(registry: &Registry) -> Loaded {
    load(registry, |file| Ok(read(file)))
}

#[test]
fn the_solver_matches_the_hand_calculation() {
    let registry = mcbuilder_example_dice::registry();
    let project = loaded(&registry).into_project().unwrap();
    let model = Model::new(&project, &registry).unwrap();
    // A roll of 3, 2 or 1 dice succeeds with chance 1 - (4/6)^n: 19/27, 5/9
    // and 1/3. Bold needs the first two, greedy all three. Random also tosses
    // for each choice: 1/2 * 19/27 * 1/2 * 5/9 to reach 2 points, and from
    // there stops (1/2) or makes the last roll (1/2 * 1/3).
    let cases = [
        ("bold", 19.0 / 27.0 * 5.0 / 9.0),
        ("greedy", 19.0 / 27.0 * 5.0 / 9.0 / 3.0),
        (
            "random",
            0.5 * 19.0 / 27.0 * 0.5 * 5.0 / 9.0 * (0.5 + 0.5 / 3.0),
        ),
    ];
    for (name, expected) in cases {
        let start = model.start(model.policy(name), 0, 0).into_snapshot();
        let solution = model.solve(start, 1000).unwrap();
        let wins = solution.chance(|end| model.outcome(end.node) == Some("win"));
        assert!((wins - expected).abs() < 1e-12, "{name}: {wins}");
    }
}

#[test]
fn the_built_in_modules_are_not_enough() {
    let errors = loaded(&Registry::default()).into_project().unwrap_err();
    assert_eq!(errors.len(), 1, "{errors:#?}");
    assert_eq!(errors[0].path, "nodes.roll.module");
    assert!(errors[0].message.starts_with("no module called 'best_die'"));
}

#[test]
fn the_project_passes_its_own_schemas() {
    let registry = mcbuilder_example_dice::registry();
    for schema in loaded(&registry).schemas().unwrap() {
        let parsed: serde_json::Value = serde_json::from_str(&schema.content).unwrap();
        let validator = jsonschema::draft7::new(&parsed).unwrap();
        for file in &schema.applies_to {
            let options = serde_saphyr::options! { strict_booleans: true };
            let instance: serde_json::Value =
                serde_saphyr::from_str_with_options(&read(file), options).unwrap();
            assert!(validator.is_valid(&instance), "{file}");
        }
    }
}

#[test]
fn the_ends_of_a_tree_add_up_to_those_of_a_report() {
    let registry = mcbuilder_example_dice::registry();
    let project = loaded(&registry).into_project().unwrap();
    let model = Arc::new(Model::new(&project, &registry).unwrap());
    common::ends_add_up(&model, 3000, &[]);
}
