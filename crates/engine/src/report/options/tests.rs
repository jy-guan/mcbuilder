//! The options of Tower against the exact solver, from the very moments that
//! are tested.

use std::collections::HashMap;
use std::num::{NonZeroU64, NonZeroUsize};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;

use crate::runtime::{Model, Moments, Plan, Snapshot};
use crate::{Registry, load};

fn tower() -> Model {
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/tower");
    let registry = Registry::default();
    let loaded = load(&registry, |file| {
        std::fs::read_to_string(format!("{root}/{file}")).map_err(|e| e.to_string())
    });
    Model::new(&loaded.into_project().unwrap(), &registry).unwrap()
}

/// The exact chance of winning from a position, the mean floor reached, and the
/// variances of one continuation's.
fn exact(model: &Model, from: Snapshot) -> [f64; 4] {
    let solution = model.solve(from, 100_000_000).unwrap();
    assert_eq!(solution.unfinished, 0.0);
    let win = solution.chance(|end| model.outcome(end.node) == Some("win"));
    let floor = |state| match model.variable(state, "floor") {
        Some(crate::project::Scalar::Number(floor)) => floor,
        other => panic!("floor is {other:?}"),
    };
    let (mut mean, mut square) = (0.0, 0.0);
    for end in &solution.ends {
        let floor = floor(&end.state);
        mean += end.chance * floor;
        square += end.chance * floor * floor;
    }
    [
        win,
        mean,
        win * (1.0 - win),
        (square - mean * mean).max(0.0),
    ]
}

fn solve_all(model: &Model, positions: HashMap<String, Snapshot>) -> HashMap<String, [f64; 4]> {
    let positions: Vec<(String, Snapshot)> = positions.into_iter().collect();
    let next = AtomicUsize::new(0);
    let threads = thread::available_parallelism().map_or(1, NonZeroUsize::get);
    let work = || {
        let mut solved = Vec::new();
        while let Some((key, from)) = positions.get(next.fetch_add(1, Ordering::Relaxed)) {
            solved.push((key.clone(), exact(model, from.clone())));
        }
        solved
    };
    thread::scope(|scope| {
        let handles: Vec<_> = (0..threads).map(|_| scope.spawn(work)).collect();
        let solved = handles.into_iter().flat_map(|h| h.join().unwrap());
        solved.collect()
    })
}

/// Sums over the moments at which one option was available.
#[derive(Clone, Copy, Default)]
struct Sums {
    tests: u64,
    /// For the option, then for the policy's own choice.
    exact: [[f64; 4]; 2],
}

#[test]
fn tower_options_are_worth_what_the_exact_solver_says() {
    let model = tower();
    let (seed, runs) = (11, 200);
    for name in ["big_spender", "combo_seeker"] {
        let policy = model.policy(name);
        let plan = Plan {
            policy,
            seed,
            players: runs,
            campaign: NonZeroU64::MIN,
            threads: NonZeroUsize::new(4).unwrap(),
        };
        let report = model.options_report(&plan, &[policy], |_| {}).unwrap();
        let measures: Vec<&str> = report.measures.iter().map(|m| &*m.measure).collect();
        assert_eq!(&measures[..2], ["win", "floor_reached"]);
        let choices = &report.policies[0].choices;

        // The moments first, and the positions after their options, so that the
        // solving, which takes longest, can be shared between threads.
        let mut moments = Moments::new(&model, policy, seed);
        let mut positions = HashMap::new();
        let mut tests = Vec::new();
        for number in 0..runs {
            let mut run = model.start(policy, seed, number);
            moments.play(&mut run).unwrap();
            for index in 0..choices.len() {
                let Some(tried) = moments.tried(index).unwrap() else {
                    continue;
                };
                let keys: Vec<String> = tried
                    .options
                    .iter()
                    .map(|&(_, place)| {
                        let (key, after) = moments.after(index, place).unwrap();
                        positions.entry(key.clone()).or_insert(after);
                        key
                    })
                    .collect();
                tests.push((index, tried, keys));
            }
        }
        let solved = solve_all(&model, positions);
        let mut sums: HashMap<(usize, usize), Sums> = HashMap::new();
        for (index, tried, keys) in tests {
            for (position, &(option, _)) in tried.options.iter().enumerate() {
                let sums = sums.entry((index, option)).or_default();
                sums.tests += 1;
                for (side, taken) in [position, tried.own].into_iter().enumerate() {
                    for (sum, value) in sums.exact[side].iter_mut().zip(solved[&keys[taken]]) {
                        *sum += value;
                    }
                }
            }
        }

        let nodes: Vec<_> = model.choice_nodes().collect();
        let mut compared = 0;
        for ((index, option), sums) in sums {
            let found = &choices[index];
            let named = model.option_name(&nodes[index], option);
            let found = found.options.iter().find(|o| o.option.as_deref() == named);
            let found = found.unwrap();
            assert_eq!(found.tests, sums.tests, "{name} {named:?}");
            let n = sums.tests as f64;
            for measure in 0..2 {
                let [value, own] = [0, 1].map(|side| sums.exact[side][measure] / n);
                // The noise of the continuations only: the moments are these.
                let error = |side: usize| sums.exact[side][measure + 2].sqrt() / n;
                let result = &found.results[measure];
                let near = |found: f64, exact: f64, error: f64| {
                    assert!(
                        (found - exact).abs() <= 5.0 * error + 1e-9,
                        "{name} {named:?} {measure}: {found} is not {exact} within {error}"
                    );
                };
                near(result.mean, value, error(0));
                // The two share their random numbers, so this is generous.
                let both = error(0) + error(1);
                near(result.difference.difference, value - own, both);
                compared += 1;
            }
        }
        assert!(compared >= 16, "{compared}");
    }
}
