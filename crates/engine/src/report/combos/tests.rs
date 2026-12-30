//! The combos of Tower against the exact solver, from runs that were given the
//! items.

use std::num::{NonZeroU64, NonZeroUsize};

use super::ComboSettings;
use crate::formula::ItemId;
use crate::runtime::{Model, Plan, PolicyId};
use crate::{Registry, load};

fn tower() -> Model {
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/tower");
    let registry = Registry::default();
    let loaded = load(&registry, |file| {
        std::fs::read_to_string(format!("{root}/{file}")).map_err(|e| e.to_string())
    });
    Model::new(&loaded.into_project().unwrap(), &registry).unwrap()
}

/// The exact chance of winning a run that is given these items.
fn exact(model: &Model, policy: Option<PolicyId>, items: &[usize]) -> f64 {
    let into = model.combos.as_ref().unwrap().into;
    let mut run = model.start(policy, 0, 0);
    let items: Vec<ItemId> = items.iter().map(|&item| ItemId(item)).collect();
    run.give(into, &items);
    let solution = model.solve(run.into_snapshot(), 20_000_000).unwrap();
    assert_eq!(solution.unfinished, 0.0);
    solution.chance(|end| model.outcome(end.node) == Some("win"))
}

/// The standard policies only: the random one has too many states to solve
/// in the time of a test.
#[test]
fn tower_combos_are_what_the_exact_solver_says() {
    let model = tower();
    let policies = ["big_spender", "combo_seeker"].map(|name| model.policy(name));
    let plan = Plan {
        policy: None,
        seed: 3,
        players: 10_000,
        campaign: NonZeroU64::MIN,
        threads: NonZeroUsize::new(4).unwrap(),
    };
    let settings = ComboSettings {
        screen: NonZeroU64::new(2000).unwrap(),
        top: NonZeroU64::new(10).unwrap(),
        measure: None,
    };
    let report = model.combos_report(&plan, &policies, &settings, |_| {});
    let report = report.unwrap();
    assert_eq!((report.screen, report.tried), (0, 10));
    // The normal quantile for 10 intervals at once.
    let z = 2.807_033_768;
    let near = |found: &super::Difference, exact: f64, z: f64, what: &str| {
        let error = (found.high.unwrap() - found.low.unwrap()) / 2.0 / z;
        assert!(
            (found.difference - exact).abs() <= 4.0 * error,
            "{what}: {} is not {exact} within {error}",
            found.difference
        );
    };
    for (&policy, found) in policies.iter().zip(&report.policies) {
        let neither = exact(&model, policy, &[]);
        let normal = found.normal.as_ref().unwrap();
        let error = (neither * (1.0 - neither) / 10_000.0).sqrt();
        assert!((normal.mean - neither).abs() <= 4.0 * error);
        let single: Vec<f64> = (0..5).map(|a| exact(&model, policy, &[a])).collect();
        assert_eq!(found.pairs.len(), 10);
        for pair in &found.pairs {
            let [a, b] = pair.items.each_ref().map(|name| {
                let item = report.items.iter().position(|item| item == name);
                item.unwrap()
            });
            assert!(a < b);
            let both = exact(&model, policy, &[a, b]);
            let combo = both - single[a] - single[b] + neither;
            let what = format!("{:?} {:?}", found.policy, pair.items);
            println!(
                "exact {what}: neither {neither:.6} a {:.6} b {:.6} both {both:.6} combo {combo:.6}",
                single[a], single[b]
            );
            near(pair.combo.as_ref().unwrap(), combo, z, &what);
            near(pair.both.as_ref().unwrap(), both - neither, 1.96, &what);
            let alone = pair.alone.as_ref().unwrap();
            near(&alone[0], single[a] - neither, 1.96, &what);
            near(&alone[1], single[b] - neither, 1.96, &what);
        }
    }
}
