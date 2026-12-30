//! Solves projects exactly.

mod common;

use std::num::NonZeroUsize;

use mcbuilder_engine::project::Scalar;
use mcbuilder_engine::runtime::{End, Model, Snapshot, Solution, Unsolved};

use crate::common::{X, build, coinflip, main_graph, model, nested, project};

const MOST: usize = 100_000;

fn start(model: &Model) -> Snapshot {
    model.start(None, 0, 0).into_snapshot()
}

fn solve(model: &Model) -> Solution {
    model.solve(start(model), MOST).unwrap()
}

fn number(model: &Model, end: &End, name: &str) -> f64 {
    match model.variable(&end.state, name) {
        Some(Scalar::Number(n)) => n,
        other => panic!("{name} is {other:?}"),
    }
}

/// The chance of the ends where these variables have these values.
fn chance_of(model: &Model, solution: &Solution, values: &[(&str, f64)]) -> f64 {
    solution.chance(|end| {
        values
            .iter()
            .all(|&(name, n)| number(model, end, name) == n)
    })
}

#[track_caller]
fn close(found: f64, expected: f64) {
    assert!(
        (found - expected).abs() < 1e-12,
        "{found} is not {expected}"
    );
}

#[track_caller]
fn sums_to_one(solution: &Solution) {
    close(solution.chance(|_| true) + solution.unfinished, 1.0);
}

/// The chance of a win.
fn wins(model: &Model, solution: &Solution) -> f64 {
    solution.chance(|end| model.outcome(end.node) == Some("win"))
}

#[test]
fn coinflip_matches_the_hand_calculation() {
    let model = build(&coinflip());
    let solution = solve(&model);
    // With p = 0.6 and q = 0.4, the chance of a win is p^3 (1 + 3q + 6q^2) = 0.68256.
    close(wins(&model, &solution), 0.68256);
    // Each final score: the last flip decides it, after 2 of one side and any
    // number up to 2 of the other.
    let scores = [
        (3.0, 0.0, 0.216),   // p^3
        (3.0, 1.0, 0.2592),  // 3 p^3 q
        (3.0, 2.0, 0.20736), // 6 p^3 q^2
        (0.0, 3.0, 0.064),   // q^3
        (1.0, 3.0, 0.1152),  // 3 q^3 p
        (2.0, 3.0, 0.13824), // 6 q^3 p^2
    ];
    assert_eq!(solution.ends.len(), scores.len());
    for (heads, tails, chance) in scores {
        let score = [("heads", heads), ("tails", tails)];
        close(chance_of(&model, &solution, &score), chance);
    }
    // 3 flips: 0.216 + 0.064    = 0.28
    // 4 flips: 0.2592 + 0.1152  = 0.3744
    // 5 flips: 0.20736 + 0.13824 = 0.3456
    for (flips, chance) in [(3.0, 0.28), (4.0, 0.3744), (5.0, 0.3456)] {
        let found = solution
            .chance(|end| number(&model, end, "heads") + number(&model, end, "tails") == flips);
        close(found, chance);
    }
    assert_eq!(solution.unfinished, 0.0);
    sums_to_one(&solution);
}

#[test]
fn equal_states_are_merged() {
    // 40 tosses: 2^40 paths, but at most 41 counts of heads.
    let model = model(
        "  heads: { type: number, start: 0 }\n  tosses: { type: number, start: 0 }\n",
        "  a:
    type: chance
    outcomes:
      heads: { weight: 1, do: [{ add: heads, by: 1 }], next: b }
      tails: { weight: 1, next: b }
  b: { type: effect, do: [{ add: tosses, by: 1 }], next: c }
  c:
    type: check
    cases: [{ if: \"tosses < 40\", next: a }]
    else: d
  d: { type: end }
",
    );
    let solution = solve(&model);
    assert!(solution.states < 4000, "{}", solution.states);
    assert_eq!(solution.ends.len(), 41);
    // 40 choose k, over 2^40.
    let mut ways = 1.0;
    for k in 0..=40 {
        let heads = f64::from(k);
        let found = chance_of(&model, &solution, &[("heads", heads)]);
        close(found, ways / (1u64 << 40) as f64);
        ways *= (40.0 - heads) / (heads + 1.0);
    }
    sums_to_one(&solution);
}

/// Succeeds on each try with chance 1/4, with a limit of 5 steps.
fn retry() -> Model {
    let graph = main_graph(
        "  a:
    type: chance
    outcomes:
      again: { weight: 3, next: a }
      done: { weight: 1, next: b }
  b: { type: end }
",
    );
    build(&project(5, X, &[&graph]))
}

#[test]
fn the_step_limit_leaves_runs_unfinished() {
    // The end takes a step, so there are 4 tries, and all fail with chance 0.75^4.
    let solution = solve(&retry());
    assert_eq!(solution.unfinished, 0.31640625);
    assert_eq!(solution.chance(|_| true), 1.0 - 0.31640625);

    let endless = model(X, "  a: { type: effect, do: [], next: a }\n");
    let solution = solve(&endless);
    assert_eq!(solution.unfinished, 1.0);
    assert!(solution.ends.is_empty());
    assert_eq!(solution.states, 1000);
}

#[test]
fn weights_follow_the_state() {
    // Two draws from 3 red and 2 blue, without replacement.
    let model = model(
        "  red: { type: number, start: 3 }\n  blue: { type: number, start: 2 }\n",
        "  a:
    type: chance
    outcomes:
      red: { weight: \"red\", do: [{ add: red, by: -1 }], next: b }
      blue: { weight: \"blue\", do: [{ add: blue, by: -1 }], next: b }
  b:
    type: check
    cases: [{ if: \"red + blue > 3\", next: a }]
    else: c
  c: { type: end }
",
    );
    let solution = solve(&model);
    assert_eq!(solution.ends.len(), 3);
    // Two red: 3/5 * 2/4. Two blue: 2/5 * 1/4. One of each, in either order: the rest.
    close(chance_of(&model, &solution, &[("red", 1.0)]), 0.3);
    close(chance_of(&model, &solution, &[("blue", 0.0)]), 0.1);
    close(
        chance_of(&model, &solution, &[("red", 2.0), ("blue", 1.0)]),
        0.6,
    );
}

#[test]
fn different_call_stacks_are_not_merged() {
    let main = main_graph(
        "  a:
    type: chance
    outcomes:
      left: { weight: 1, next: b }
      right: { weight: 3, next: c }
  b: { type: call, graph: sub, next: d }
  c: { type: call, graph: sub, next: e }
  d: { type: end, outcome: left }
  e: { type: end, outcome: right }
",
    );
    let sub = "id: sub
entry: a
nodes:
  a: { type: effect, do: [], next: b }
  b: { type: end }
";
    let model = build(&project(100, X, &[&main, sub]));
    let solution = solve(&model);
    let of = |outcome| solution.chance(|end| model.outcome(end.node) == Some(outcome));
    assert_eq!((of("left"), of("right")), (0.25, 0.75));
}

#[test]
fn calls_nest_and_recurse() {
    let model = build(&nested());
    let solution = solve(&model);
    assert_eq!(solution.ends.len(), 2);
    for end in &solution.ends {
        assert_eq!(number(&model, end, "x"), 105.0);
        assert_eq!(number(&model, end, "returns"), 4.0);
        assert_eq!(end.chance, 0.5);
    }
}

#[test]
fn ends_after_different_numbers_of_steps_are_merged() {
    let model = model(
        X,
        "  a:
    type: chance
    outcomes:
      short: { weight: 1, next: c }
      long: { weight: 1, next: b }
  b: { type: effect, do: [], next: c }
  c: { type: end }
",
    );
    let solution = solve(&model);
    assert_eq!(solution.ends.len(), 1);
    assert_eq!(solution.ends[0].chance, 1.0);
}

/// Fails in a branch with this weight.
fn broken(weight: &str) -> Model {
    model(
        X,
        &format!(
            "  a:
    type: chance
    outcomes:
      fine: {{ weight: 1000000, next: b }}
      broken: {{ weight: {weight}, next: c }}
  b: {{ type: end }}
  c: {{ type: end, do: [{{ set: x, to: \"1 / x\" }}] }}
"
        ),
    )
}

#[test]
fn an_error_that_can_be_reached_is_reported() {
    let model = broken("1");
    let error = model.solve(start(&model), MOST).unwrap_err();
    assert!(
        error
            .to_string()
            .starts_with("g0.yaml: nodes.c.do[0].to: division by zero"),
        "{error}"
    );
    assert!(matches!(error, Unsolved::Failed(_)));
    assert_eq!(solve(&broken("0")).chance(|_| true), 1.0);
}

/// Asserts that the solver takes exactly `most`.
#[track_caller]
fn takes(model: &Model, most: usize) {
    assert!(model.solve(start(model), most).is_ok());
    assert_eq!(
        model.solve(start(model), most - 1),
        Err(Unsolved::TooLarge { most: most - 1 })
    );
}

#[test]
fn too_large_a_project_is_reported() {
    let coin = build(&coinflip());
    takes(&coin, solve(&coin).states);
    // `a` five times and `b` four times. What is left at the limit is not run,
    // so it does not count.
    let retry = retry();
    assert_eq!(solve(&retry).states, 9);
    takes(&retry, 9);

    let error = retry.solve(start(&retry), 8).unwrap_err();
    assert_eq!(
        error.to_string(),
        "there are more than 8 states to follow, \
         so the project can only be simulated, or needs a higher limit"
    );
}

/// A chance node with 100 outcomes, each with its own value of `x` and then
/// going to `b`, which these nodes start with.
fn fan(rest: &str) -> Model {
    let outcomes: String = (0..100)
        .map(|i| format!("      o{i}: {{ weight: 1, do: [{{ set: x, to: {i} }}], next: b }}\n"))
        .collect();
    let nodes = format!("  a:\n    type: chance\n    outcomes:\n{outcomes}{rest}");
    model(X, &nodes)
}

#[test]
fn many_outcomes_are_bounded() {
    // 1 state for `a`, then 100 for `b`, which give 100 ends.
    let direct = fan("  b: { type: end }\n");
    takes(&direct, 101);
    assert_eq!(solve(&direct).ends.len(), 100);
    // 1, then 100 for `b` and 100 for `c`.
    takes(
        &fan("  b: { type: effect, do: [], next: c }\n  c: { type: end }\n"),
        201,
    );
}

#[test]
fn solving_can_start_mid_run() {
    let coin = build(&coinflip());
    let mut run = coin.start(None, 1, 0);
    // To the end of the first toss: call, chance, end and effect.
    for _ in 0..4 {
        run.step().unwrap();
    }
    let heads = coin.variable(run.snapshot().state(), "heads") == Some(Scalar::Number(1.0));
    let solution = coin.solve(run.into_snapshot(), MOST).unwrap();
    // 2 more heads before 3 tails: p^2 (1 + 2q + 3q^2). Or 3 before 2: p^3 (1 + 3q).
    close(wins(&coin, &solution), if heads { 0.8208 } else { 0.4752 });

    // Steps already taken count: 2 of 5 leave 2 tries.
    let retry = retry();
    let failing = |steps| {
        (0..)
            .find_map(|number| {
                let mut run = retry.start(None, 0, number);
                (0..steps).for_each(|_| assert!(run.step().unwrap()));
                let snapshot = run.into_snapshot();
                let at = snapshot.position()?;
                (retry.name(at).1 == "a").then_some(snapshot)
            })
            .unwrap()
    };
    assert_eq!(retry.solve(failing(2), MOST).unwrap().unfinished, 0.5625);
    let spent = retry.solve(failing(5), 0).unwrap();
    assert_eq!((spent.unfinished, spent.states), (1.0, 0));
}

#[test]
fn a_finished_run_is_its_own_solution() {
    let coin = build(&coinflip());
    let mut run = coin.start(None, 0, 0);
    let node = run.finish().unwrap();
    let state = run.snapshot().state().clone();
    let solution = coin.solve(run.into_snapshot(), 1).unwrap();
    let end = End {
        node,
        state,
        chance: 1.0,
    };
    assert_eq!(solution.ends, [end]);
    assert_eq!((solution.unfinished, solution.states), (0.0, 0));
}

/// A fight: weights that follow the state, a loop and calls.
fn fight() -> Model {
    let main = main_graph(
        "  a: { type: call, graph: swing, next: { hit: hurt, miss: counter } }
  hurt: { type: effect, do: [{ add: foe, by: -1 }], next: over }
  counter:
    type: chance
    outcomes:
      block: { weight: \"1 + rage\", next: over }
      struck: { weight: 2, do: [{ add: hp, by: -1 }, { add: rage, by: 1 }], next: over }
  over:
    type: check
    cases:
      - { if: \"foe == 0\", next: win }
      - { if: \"hp == 0\", next: loss }
    else: a
  win: { type: end, outcome: win }
  loss: { type: end, outcome: loss }
",
    );
    let swing = "id: swing
entry: a
nodes:
  a:
    type: chance
    outcomes:
      hit: { weight: \"1 + rage\", next: hit }
      miss: { weight: \"foe\", next: miss }
  hit: { type: end, outcome: hit }
  miss: { type: end, outcome: miss }
";
    let variables = "  hp: { type: number, start: 3 }
  foe: { type: number, start: 3 }
  rage: { type: number, start: 0 }
";
    build(&project(1000, variables, &[&main, swing]))
}

#[test]
fn simulation_agrees_with_the_solver() {
    for model in [build(&coinflip()), fight()] {
        let solution = solve(&model);
        sums_to_one(&solution);
        let runs = 200_000;
        let counts = common::simulate(
            &model,
            None,
            2,
            runs,
            NonZeroUsize::new(4).unwrap(),
            || vec![0u64; solution.ends.len()],
            |counts, snapshot| {
                let same =
                    |end: &End| Some(end.node) == snapshot.end() && end.state == *snapshot.state();
                counts[solution.ends.iter().position(same).unwrap()] += 1;
            },
            |counts, part| {
                for (count, part) in counts.iter_mut().zip(part) {
                    *count += part;
                }
            },
        )
        .unwrap();
        for (end, count) in solution.ends.iter().zip(counts) {
            let share = count as f64 / runs as f64;
            let error = (end.chance * (1.0 - end.chance) / runs as f64).sqrt();
            assert!(
                (share - end.chance).abs() < 5.0 * error,
                "{share} is not within {} of {}",
                5.0 * error,
                end.chance
            );
        }
    }
}

#[test]
fn solving_twice_gives_the_same_result() {
    let model = fight();
    assert_eq!(solve(&model), solve(&model));
}

#[test]
fn a_solve_from_a_spread_of_one_state_is_that_from_the_state() {
    let model = build(&coinflip());
    let start = model.start(None, 0, 0).into_snapshot();
    let mut run = model.start(None, 0, 0);
    for _ in 0..6 {
        run.step().unwrap();
    }
    let later = run.into_snapshot();
    for snapshot in [&start, &later] {
        let alone = model.solve(snapshot.clone(), 1000).unwrap();
        let spread = [(snapshot.clone(), 1.0)];
        assert_eq!(model.solve_spread(&spread, 1000).unwrap(), alone);
    }
    // Two states with different numbers of steps, each with its chance.
    let found = model
        .solve_spread(&[(start.clone(), 0.25), (later.clone(), 0.75)], 1000)
        .unwrap();
    let won = |solution: Solution| solution.chance(|end| model.outcome(end.node) == Some("win"));
    let expected = 0.25 * won(model.solve(start, 1000).unwrap())
        + 0.75 * won(model.solve(later, 1000).unwrap());
    assert!((won(found) - expected).abs() < 1e-12);
}
