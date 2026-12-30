//! `mcb tree` on `examples/balatro`.

#[path = "../../../crates/engine/tests/common/mod.rs"]
mod common;

use std::collections::BTreeMap;
use std::sync::Arc;

use mcbuilder_engine::load;
use mcbuilder_engine::report::ExactBasis;
use mcbuilder_engine::runtime::Model;

use crate::common::{all_policies, ends_add_up, leaves, plan, tree};

fn balatro() -> Arc<Model> {
    let registry = mcbuilder_example_balatro::registry();
    let root = env!("CARGO_MANIFEST_DIR");
    let loaded = load(&registry, |file| {
        std::fs::read_to_string(format!("{root}/{file}")).map_err(|e| e.to_string())
    });
    Arc::new(Model::new(&loaded.into_project().unwrap(), &registry).unwrap())
}

#[test]
fn the_ends_add_up_to_those_of_a_report() {
    ends_add_up(&balatro(), 500, &[]);
}

#[test]
fn folded_the_chain_of_blinds_gives_the_blinds_beaten_of_a_report() {
    let model = balatro();
    let runs = 500;
    let policies = all_policies(&model);
    let report = model
        .report_policies(&plan(None, 1, runs, 4), &policies, |_| {})
        .unwrap();
    let leaves = leaves(&tree(&model, runs, &[]));
    for (index, policy) in report.policies.iter().enumerate() {
        let mut found = BTreeMap::new();
        for (path, held) in &leaves {
            let beaten = path
                .iter()
                .filter(|step| step.node == "run.play_round" && step.way == "beaten")
                .count();
            *found.entry(beaten).or_insert(0) += held[index];
        }
        found.retain(|_, runs| *runs > 0);
        let metric = policy.metrics.iter().find(|m| m.metric == "blinds_beaten");
        let values = metric.unwrap().all.values.as_ref().expect("few values");
        let expected: BTreeMap<usize, u64> = values
            .iter()
            .map(|v| (v.value as usize, (v.share * runs as f64).round() as u64))
            .collect();
        assert_eq!(found, expected, "{:?}", policy.policy);
    }
}

#[test]
fn the_shuffle_leaves_the_chances_sampled_and_says_so() {
    let tree = tree(&balatro(), 200, &[]);
    let root = tree.open(&[], |_| {}).unwrap();
    for held in &root.policies {
        let ExactBasis::None { why } = &held.exact.basis else {
            panic!("{:?}", held.exact.basis);
        };
        assert!(why.contains("poker_deal"), "{why}");
    }
    assert!(
        root.children
            .iter()
            .all(|c| c.policies.iter().all(|p| p.exact.is_none()))
    );
}
