//! Running projects.

mod common;

use std::num::NonZeroUsize;

use mcbuilder_engine::model::{Project, Scalar};
use mcbuilder_engine::runtime::{Game, Snapshot};
use mcbuilder_engine::{Error, Registry, load};

use crate::common::{Tower, example};

fn coinflip() -> Project {
    example("coinflip").into_project().unwrap()
}

fn build(project: &Project) -> Game {
    Game::new(project, &Registry::default()).unwrap()
}

/// A project with these variables and graphs, starting in graph `main`.
fn project(limit: u32, variables: &str, graphs: &[&str]) -> Project {
    let files: Vec<String> = (0..graphs.len()).map(|i| format!("g{i}.yaml")).collect();
    let game = format!(
        "version: 1\nstart: main\nlimits: {{ steps: {limit} }}\n\
         include: {{ state: state.yaml, graphs: [{}] }}\n",
        files.join(", ")
    );
    let state = format!("variables:\n{variables}");
    let loaded = load(&Registry::default(), |file| {
        Ok(match file {
            "game.yaml" => game.clone(),
            "state.yaml" => state.clone(),
            _ => graphs[files.iter().position(|f| f == file).unwrap()].to_string(),
        })
    });
    loaded.into_project().unwrap()
}

/// A game of one graph, `main`, with these nodes; `entry` is `a`.
fn game(variables: &str, nodes: &str) -> Game {
    build(&project(1000, variables, &[&main_graph(nodes)]))
}

fn main_graph(nodes: &str) -> String {
    format!("id: main\nentry: a\nnodes:\n{nodes}")
}

const X: &str = "  x: { type: number, start: 0 }\n";

fn number(game: &Game, snapshot: &Snapshot, name: &str) -> f64 {
    match game.variable(snapshot, name) {
        Some(Scalar::Number(n)) => n,
        other => panic!("{name} is {other:?}"),
    }
}

fn finish(game: &Game, seed: u64, run: u64) -> Snapshot {
    let mut run = game.start(seed, run);
    run.finish().unwrap();
    run.into_snapshot()
}

fn fail(game: &Game) -> Error {
    game.start(0, 0).finish().unwrap_err()
}

fn threads(count: usize) -> NonZeroUsize {
    NonZeroUsize::new(count).unwrap()
}

/// Every final snapshot, and a sum that depends on the order of addition.
fn all_runs(game: &Game, runs: u64, count: usize) -> (Vec<Snapshot>, f64) {
    game.simulate(
        7,
        runs,
        threads(count),
        || (Vec::new(), 0.0),
        |total: &mut (Vec<Snapshot>, f64), snapshot| {
            total.0.push(snapshot.clone());
            total.1 += 1.0 / (snapshot.run() + 1) as f64 * f64::from(snapshot.steps());
        },
        |total, part| {
            total.0.extend(part.0);
            total.1 += part.1;
        },
    )
    .unwrap()
}

#[track_caller]
fn near(count: u64, runs: u64, chance: f64) {
    let share = count as f64 / runs as f64;
    let error = (chance * (1.0 - chance) / runs as f64).sqrt();
    assert!(
        (share - chance).abs() < 5.0 * error,
        "{share} is not within {} of {chance}",
        5.0 * error
    );
}

#[test]
fn coinflip_matches_the_hand_calculation() {
    let game = build(&coinflip());
    let runs = 200_000;
    // Wins, then matches of 3, 4 and 5 flips.
    let counts = game
        .simulate(
            1,
            runs,
            threads(4),
            || [0u64; 4],
            |counts, snapshot| {
                let won = game.outcome(snapshot.end().unwrap()) == Some("win");
                counts[0] += u64::from(won);
                let flips = number(&game, snapshot, "heads") + number(&game, snapshot, "tails");
                counts[flips as usize - 2] += 1;
            },
            |counts, part| {
                for (count, part) in counts.iter_mut().zip(part) {
                    *count += part;
                }
            },
        )
        .unwrap();
    // With p = 0.6 and q = 0.4, winning is p^3 (1 + 3q + 6q^2) = 0.68256.
    near(counts[0], runs, 0.68256);
    // 3 flips: p^3 + q^3                   = 0.216 + 0.064   = 0.28
    // 4 flips: 3 p^3 q + 3 q^3 p           = 0.2592 + 0.1152 = 0.3744
    // 5 flips: 6 p^2 q^2, whoever wins it  = 6 * 0.0576      = 0.3456
    near(counts[1], runs, 0.28);
    near(counts[2], runs, 0.3744);
    near(counts[3], runs, 0.3456);
}

#[test]
fn any_number_of_threads_gives_the_same_result() {
    let game = build(&coinflip());
    let one = all_runs(&game, 20_000, 1);
    assert_eq!(one.0.len(), 20_000);
    assert!(one.0.iter().enumerate().all(|(i, s)| s.run() == i as u64));
    // The sum really depends on the order it is added in.
    let backwards: f64 = one
        .0
        .iter()
        .rev()
        .map(|s| 1.0 / (s.run() + 1) as f64 * f64::from(s.steps()))
        .sum();
    assert_ne!(one.1.to_bits(), backwards.to_bits());
    for count in [3, 8] {
        let many = all_runs(&game, 20_000, count);
        assert_eq!(many.0, one.0);
        assert_eq!(many.1.to_bits(), one.1.to_bits());
    }
    // Reusing a thread's memory changes nothing.
    assert!(one.0.iter().all(|s| *s == finish(&game, 7, s.run())));
}

#[test]
fn no_runs_give_the_initial_value() {
    let game = build(&coinflip());
    let total = game.simulate(0, 0, threads(4), || 5, |_, _| panic!(), |_, _| panic!());
    assert_eq!(total, Ok(5));
}

#[test]
#[should_panic(expected = "from each")]
fn a_panic_is_passed_on() {
    let game = build(&coinflip());
    let _ = game.simulate(
        0,
        10,
        threads(2),
        || (),
        |_, _| panic!("from each"),
        |_, _| {},
    );
}

#[test]
fn a_resumed_snapshot_matches_the_original() {
    let coin = build(&coinflip());
    let nested = build(&nested());
    for game in [&coin, &nested] {
        for number in 0..20 {
            let whole = finish(game, 3, number);
            let mut run = game.start(3, number);
            loop {
                let saved = run.snapshot().clone();
                let mut resumed = game.resume(saved);
                resumed.finish().unwrap();
                assert_eq!(*resumed.snapshot(), whole);
                if !run.step().unwrap() {
                    break;
                }
            }
            assert_eq!(*run.snapshot(), whole);
        }
    }
}

#[test]
fn another_run_number_gives_other_rolls_from_the_same_position() {
    let game = build(&coinflip());
    let mut run = game.start(1, 0);
    // To the second toss.
    for _ in 0..6 {
        run.step().unwrap();
    }
    let saved = run.into_snapshot();
    assert_eq!(saved.clone().with_run(1, 0), saved);

    let ends: Vec<Snapshot> = (0..50)
        .map(|number| {
            let other = saved.clone().with_run(1, number);
            assert_eq!(other.state(), saved.state());
            assert_eq!(other.position(), saved.position());
            assert_eq!(other.steps(), saved.steps());
            let mut run = game.resume(other);
            run.finish().unwrap();
            run.into_snapshot()
        })
        .collect();
    assert!(ends.iter().any(|end| end.state() != ends[0].state()));
}

#[test]
fn a_finished_run_does_not_step() {
    let game = build(&coinflip());
    let mut run = game.start(0, 0);
    assert_eq!(run.snapshot().end(), None);
    let end = run.finish().unwrap();
    let finished = run.snapshot().clone();
    assert_eq!(finished.end(), Some(end));
    assert_eq!(finished.position(), None);
    assert_eq!(game.name(end).0, "match");
    assert_eq!(run.step(), Ok(false));
    assert_eq!(run.finish(), Ok(end));
    assert_eq!(*run.snapshot(), finished);
}

#[test]
fn other_nodes_do_not_move_the_rolls() {
    let original = build(&coinflip());
    let flip = "id: flip
entry: coin
nodes:
  tails: { type: end, outcome: tails }
  extra: { type: end, outcome: heads }
  heads: { type: end, outcome: heads }
  unused:
    type: chance
    outcomes:
      one: { weight: 1, next: extra }
  coin:
    type: chance
    outcomes:
      heads: { weight: 60, next: gate }
      tails: { weight: 40, next: tails }
  gate:
    type: check
    cases: [{ if: \"false\", next: unused }]
    else: heads
";
    let read = |file: &str| {
        let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/coinflip");
        std::fs::read_to_string(format!("{root}/{file}")).map_err(|e| e.to_string())
    };
    let changed = load(&Registry::default(), |file| match file {
        "graphs/flip.yaml" => Ok(flip.to_string()),
        // The new graph comes first, so every node is numbered differently.
        "game.yaml" => Ok(read(file)?.replace("[graphs/match", "[graphs/aside.yaml, graphs/match")),
        "graphs/aside.yaml" => Ok("id: aside\nentry: a\nnodes:\n  a: { type: end }\n".into()),
        _ => read(file),
    });
    let changed = build(&changed.into_project().unwrap());

    for number in 0..500 {
        let before = finish(&original, 5, number);
        let after = finish(&changed, 5, number);
        assert_eq!(before.state(), after.state());
        assert_eq!(
            original.name(before.end().unwrap()),
            changed.name(after.end().unwrap())
        );
    }
}

#[test]
fn a_run_may_use_exactly_the_step_limit() {
    let graph = main_graph(
        "  a: { type: effect, do: [], next: b }
  b: { type: effect, do: [], next: c }
  c: { type: end }
",
    );
    let exact = build(&project(3, X, &[&graph]));
    assert_eq!(finish(&exact, 0, 0).steps(), 3);

    let short = build(&project(2, X, &[&graph]));
    let error = fail(&short);
    assert_eq!(error.message, "the run passed the limit of 2 steps");
    assert_eq!(
        (error.file.as_str(), error.path.as_str()),
        ("g0.yaml", "nodes.c")
    );
}

#[test]
fn an_endless_loop_is_reported() {
    let game = game(
        X,
        "  a: { type: effect, do: [], next: b }
  b:
    type: check
    cases: [{ if: \"x > 0\", next: c }]
    else: a
  c: { type: end }
",
    );
    assert_eq!(
        fail(&game).message,
        "the run passed the limit of 1000 steps"
    );
}

#[test]
fn effects_run_in_order() {
    let game = game(
        X,
        "  a:
    type: end
    do: [{ add: x, by: 2 }, { set: x, to: \"x * 10\" }, { add: x, by: \"x\" }]
",
    );
    assert_eq!(number(&game, &finish(&game, 0, 0), "x"), 40.0);
}

#[test]
fn minus_zero_is_never_stored() {
    let game = game(
        "  x: { type: number, start: -0.0 }\n  y: { type: number, start: 1 }\n  z: { type: number, start: -0.0 }\n",
        "  a: { type: end, do: [{ set: y, to: \"0 * -1\" }, { add: z, by: -0.0 }] }\n",
    );
    let end = finish(&game, 0, 0);
    for name in ["x", "y", "z"] {
        assert_eq!(number(&game, &end, name).to_bits(), 0, "{name}");
    }
}

#[test]
fn variables_come_back_in_their_own_type() {
    let game = game(
        "  mood: { type: text, values: [calm, angry], start: calm }
  seen: { type: text, values: [calm, angry], start: calm }
  done: { type: boolean, start: false }
",
        "  a:
    type: end
    do: [{ set: seen, to: mood }, { set: mood, to: \"'angry'\" }, { set: done, to: true }]
",
    );
    let text = |text: &str| Some(Scalar::Text(text.to_string()));
    let start = game.start(0, 0);
    assert_eq!(game.variable(start.snapshot(), "mood"), text("calm"));
    let end = finish(&game, 0, 0);
    assert_eq!(game.variable(&end, "mood"), text("angry"));
    assert_eq!(game.variable(&end, "seen"), text("calm"));
    assert_eq!(game.variable(&end, "done"), Some(Scalar::Boolean(true)));
    assert_eq!(game.variable(&end, "other"), None);
}

/// A chance between two outcomes, with these weights.
fn weighted(first: &str, second: &str) -> Game {
    game(
        "  w: { type: number, start: -3 }\n  z: { type: number, start: 0 }\n",
        &format!(
            "  a:
    type: chance
    outcomes:
      one: {{ weight: {first}, next: b }}
      two: {{ weight: {second}, next: c }}
  b: {{ type: end, outcome: one }}
  c: {{ type: end, outcome: two }}
"
        ),
    )
}

#[test]
fn bad_weights_are_reported() {
    let error = fail(&weighted("1", "\"w\""));
    assert_eq!(error.message, "a weight cannot be negative: -3");
    assert_eq!(error.path, "nodes.a.outcomes.two.weight");
    assert!(error.line.is_some());

    let error = fail(&weighted("\"z\"", "\"z\""));
    assert_eq!(error.message, "the weights are all zero");
    assert_eq!(error.path, "nodes.a");

    let huge = "1e308";
    let error = fail(&weighted(huge, huge));
    assert_eq!(error.message, "the weights are too large to add up");
}

#[test]
fn a_zero_weight_is_never_picked() {
    for (first, second, only) in [
        ("0", "1", "two"),
        ("\"z\"", "0.1", "two"),
        ("1", "0", "one"),
    ] {
        let game = weighted(first, second);
        for number in 0..2000 {
            let end = finish(&game, 0, number).end().unwrap();
            assert_eq!(game.outcome(end), Some(only));
        }
    }
}

#[test]
fn an_outcome_next_overrides_the_nodes() {
    let game = game(
        X,
        "  a:
    type: chance
    next: b
    outcomes:
      default: { weight: 1 }
      own: { weight: 1, do: [{ set: x, to: 1 }], next: c }
  b: { type: end, outcome: default }
  c: { type: end, outcome: own }
",
    );
    let mut own = 0;
    for run in 0..200 {
        let end = finish(&game, 0, run);
        let x = number(&game, &end, "x");
        let expected = if x == 1.0 { "own" } else { "default" };
        assert_eq!(game.outcome(end.end().unwrap()), Some(expected));
        own += u32::from(x == 1.0);
    }
    assert!((50..150).contains(&own));
}

/// `main` calls `count`, which calls itself until `x` is 5 and then `leaf`.
fn nested() -> Project {
    let main = main_graph(
        "  a: { type: call, graph: count, next: { odd: b, even: c } }
  b: { type: end, outcome: odd }
  c: { type: end, outcome: even }
",
    );
    let count = "id: count
entry: more
nodes:
  more: { type: effect, do: [{ add: x, by: 1 }], next: enough }
  enough:
    type: check
    cases: [{ if: \"x < 5\", next: again }]
    else: last
  again: { type: call, graph: count, next: { odd: back_odd, even: back_even } }
  back_odd: { type: effect, do: [{ add: returns, by: 1 }], next: odd }
  back_even: { type: effect, do: [{ add: returns, by: 1 }], next: even }
  last: { type: call, graph: leaf, next: pick }
  pick:
    type: chance
    outcomes:
      odd: { weight: 1, next: odd }
      even: { weight: 1, next: even }
  odd: { type: end, outcome: odd }
  even: { type: end, outcome: even }
";
    let leaf = "id: leaf
entry: a
nodes:
  a: { type: end, do: [{ add: x, by: 100 }] }
";
    let variables = format!("{X}  returns: {{ type: number, start: 0 }}\n");
    project(1000, &variables, &[&main, count, leaf])
}

#[test]
fn calls_nest_and_recurse() {
    let game = build(&nested());
    let mut seen = [false; 2];
    for run in 0..20 {
        let end = finish(&game, 0, run);
        assert_eq!(number(&game, &end, "x"), 105.0);
        assert_eq!(number(&game, &end, "returns"), 4.0);
        let outcome = game.outcome(end.end().unwrap()).unwrap();
        seen[usize::from(outcome == "even")] = true;
    }
    assert_eq!(seen, [true, true]);
}

#[test]
fn endless_recursion_meets_the_step_limit() {
    let main = main_graph("  a: { type: call, graph: main, next: b }\n  b: { type: end }\n");
    let game = build(&project(50, X, &[&main]));
    assert_eq!(fail(&game).message, "the run passed the limit of 50 steps");
}

#[test]
fn a_fault_names_the_file_field_and_line() {
    let game = game(
        X,
        "  a:
    type: end
    do:
      - { add: x, by: \"1 / x\" }
",
    );
    let error = fail(&game);
    assert_eq!(
        error.to_string(),
        "g0.yaml: nodes.a.do[0].by: division by zero (line 7)"
    );
}

#[test]
fn a_sum_too_large_is_reported() {
    let game = game(
        "  x: { type: number, start: 1e308 }\n",
        "  a: { type: end, do: [{ add: x, by: 1e308 }] }\n",
    );
    let error = fail(&game);
    assert_eq!(error.message, "the result is too large to represent");
    assert_eq!(error.path, "nodes.a.do[0].by");
}

#[test]
fn the_lowest_failing_run_is_reported() {
    let game = game(
        X,
        "  a:
    type: chance
    outcomes:
      fine: { weight: 2000, next: b }
      broken: { weight: 1, next: c }
  b: { type: end }
  c: { type: end, do: [{ set: x, to: \"1 / x\" }] }
",
    );
    let first = (0..).find(|&run| game.start(11, run).finish().is_err());
    let failure = |count| {
        game.simulate(11, 100_000, threads(count), || (), |_, _| {}, |_, _| {})
            .unwrap_err()
    };
    let one = failure(1);
    assert_eq!(Some(one.run), first);
    assert_eq!(one.error.message, "division by zero");
    assert!(one.to_string().starts_with(&format!("run {}: ", one.run)));
    for _ in 0..20 {
        assert_eq!(failure(8), one);
    }
}

#[test]
fn what_cannot_be_simulated_is_reported() {
    let errors = |tower: Tower| -> Vec<String> {
        let project = tower.load().into_project().unwrap();
        Game::new(&project, &Registry::default())
            .unwrap_err()
            .iter()
            .map(ToString::to_string)
            .collect()
    };
    let count = |errors: &[String], what: &str| {
        let message = format!("'{what}' cannot be simulated yet");
        errors.iter().filter(|e| e.contains(&message)).count()
    };

    let found = errors(Tower::new());
    let expected = [
        ("choice", 1),
        ("pick", 1),
        ("draw", 1),
        ("gain", 1),
        ("emit", 4),
        ("move", 1),
    ];
    for (what, times) in expected {
        assert_eq!(count(&found, what), times, "{what} in {found:#?}");
    }
    assert_eq!(found.len(), 9, "{found:#?}");

    // The module effect and the module picking a chance outcome.
    let found = errors(Tower::with_modules());
    assert_eq!(count(&found, "module"), 2, "{found:#?}");
    assert_eq!(found.len(), 11, "{found:#?}");
}

#[test]
fn an_invalid_project_gives_errors() {
    // `into_project` refuses invalid files, so break a valid project by hand.
    let mut project = coinflip();
    project.start = None;
    project.variables["heads"].start = None;
    project.graphs["match"].entry = None;
    project.graphs["flip"].nodes.shift_remove("tails");
    let errors = Game::new(&project, &Registry::default()).unwrap_err();
    for message in [
        "missing 'start'",
        "missing 'entry'",
        "no node called 'tails'",
    ] {
        assert!(errors.iter().any(|e| e.message == message), "{errors:#?}");
    }
}
