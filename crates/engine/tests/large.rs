//! A large model gives the same report on any number of threads.

#[path = "common/large.rs"]
mod large;

use std::num::{NonZeroU64, NonZeroUsize};

use mcbuilder_engine::runtime::Plan;

#[test]
fn a_large_model_is_the_same_on_any_threads() {
    let model = large::model(10);
    let report = |threads| {
        // Just over one chunk of runs, so that there are two to merge.
        let plan = Plan {
            policy: model.policy("greedy"),
            seed: 3,
            players: 1100,
            campaign: NonZeroU64::MIN,
            threads: NonZeroUsize::new(threads).unwrap(),
        };
        model.report(&plan, |_| {}).unwrap()
    };
    let one = report(1);
    assert_eq!(one, report(8));
    let metrics = &one.policies[0].metrics;
    assert!(metrics.iter().all(|metric| metric.all.count > 0));
}
