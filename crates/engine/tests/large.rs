//! A large game gives the same report on any number of threads.

#[path = "common/large.rs"]
mod large;

use std::num::{NonZeroU64, NonZeroUsize};

use mcbuilder_engine::runtime::Plan;

#[test]
fn a_large_game_is_the_same_on_any_threads() {
    let game = large::game(10);
    let report = |threads| {
        // Just over one chunk of runs, so that there are two to merge.
        let plan = Plan {
            policy: game.policy("greedy"),
            seed: 3,
            players: 1100,
            campaign: NonZeroU64::MIN,
            threads: NonZeroUsize::new(threads).unwrap(),
        };
        game.report(&plan, |_| {}).unwrap()
    };
    let one = report(1);
    assert_eq!(one, report(8));
    let metrics = &one.policies[0].metrics;
    assert!(metrics.iter().all(|metric| metric.all.count > 0));
}
