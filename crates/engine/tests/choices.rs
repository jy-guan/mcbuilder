//! Choice nodes, policies and moves of items.

mod common;

use std::num::NonZeroUsize;

use mcbuilder_engine::module::{ChanceCall, EffectCall, Input, Module, Use};
use mcbuilder_engine::runtime::{Model, Snapshot, Solution, Unsolved};
use mcbuilder_engine::{Error, Registry};

use crate::common::{Small, agrees, close, held, number};

const STATE: &str = "variables:
  x: { type: number, start: 0 }
  n: { type: number, start: 0 }
collections:
  offers: {}
  owned: { active: true, capacity: 1 }
  bag: {}
";

/// Items `a`, `b` and `c`, with `v` of 1, 2 and 3.
const ITEMS: &str = "a: { attrs: { v: 1 } }\nb: { attrs: { v: 2 } }\nc: { attrs: { v: 3 } }\n";

fn small<'a>(policies: &'a str, nodes: &'a str) -> Small<'a> {
    Small {
        state: STATE,
        items: ITEMS,
        policies,
        nodes,
        ..Small::default()
    }
}

fn solve(model: &Model, policy: &str) -> Solution {
    let start = model.start(model.policy(policy), 0, 0).into_snapshot();
    model.solve(start, 100_000).unwrap()
}

fn finish(model: &Model, policy: &str, run: u64) -> Snapshot {
    let mut run = model.start(model.policy(policy), 1, run);
    run.finish().unwrap();
    run.into_snapshot()
}

fn fail(model: &Model, policy: &str) -> Error {
    model
        .start(model.policy(policy), 1, 0)
        .finish()
        .unwrap_err()
}

/// The chance that `variable` ends as `value`.
fn chance(model: &Model, solution: &Solution, variable: &str, value: f64) -> f64 {
    solution.chance(|end| number(model, &end.state, variable) == value)
}

const RANDOM: &str = "r: { type: random }\n";

#[test]
fn a_random_policy_picks_evenly_among_the_available_options() {
    let nodes = "  a:
    type: choice
    next: b
    options:
      one: { do: [{ set: x, to: 1 }] }
      never: { if: \"x > 0\", do: [{ set: x, to: 2 }] }
      three: { if: \"x == 0\", do: [{ set: x, to: 3 }] }
  b: { type: end }
";
    let model = small(RANDOM, nodes).build();
    let solution = solve(&model, "r");
    assert_eq!(solution.ends.len(), 2);
    close(chance(&model, &solution, "x", 1.0), 0.5);
    close(chance(&model, &solution, "x", 3.0), 0.5);
    agrees(&model, model.policy("r"), &solution);
}

#[test]
fn passing_is_one_option_among_the_items() {
    // The policy cannot pick `b`, so `a`, `c` and a pass have a third each.
    let nodes = "  a: { type: chance, draw: { from: items, count: 3, into: offers }, next: b }
  b:
    type: choice
    pick: { from: offers, if: \"item.v != 2\" }
    do: [{ set: x, to: \"item.v\" }]
    next: c
    pass: c
  c: { type: end }
";
    let model = small(RANDOM, nodes).build();
    let solution = solve(&model, "r");
    for x in [0.0, 1.0, 3.0] {
        close(chance(&model, &solution, "x", x), 1.0 / 3.0);
    }
    agrees(&model, model.policy("r"), &solution);
}

#[test]
fn the_highest_score_wins_and_the_first_of_a_tie() {
    let policies = "w:
  type: weighted
  scores:
    main.a: { low: 1, first: 2, second: 2 }
    main.c: { pick: \"if(item.v > 1, 5, 0)\", pass: 5 }
p:
  type: weighted
  scores:
    main.a: { low: 3, first: 2, second: 2 }
    main.c: { pick: \"item.v\", pass: \"3.5\" }
";
    let nodes = "  a:
    type: choice
    next: b
    options:
      low: { do: [{ set: n, to: 1 }] }
      first: { do: [{ set: n, to: 2 }] }
      second: { do: [{ set: n, to: 3 }] }
  b: { type: chance, draw: { from: items, count: 3, into: offers, weight: \"item.v\" }, next: c }
  c:
    type: choice
    pick: { from: offers }
    do: [{ set: x, to: \"item.v\" }]
    next: d
    pass: d
  d: { type: end }
";
    let model = small(policies, nodes).build();
    assert_eq!(model.policies().collect::<Vec<_>>(), ["w", "p"]);
    assert!(model.policy("none").is_none());
    let mut first = [0; 2];
    for run in 0..50 {
        let end = finish(&model, "w", run);
        assert_eq!(number(&model, end.state(), "n"), 2.0);
        // `b` and `c` tie with each other and with a pass, so the policy picks the earlier of the
        // two in the collection.
        let order = held(&model, end.state(), "offers");
        let picked = *order.iter().find(|&&item| item != "a").unwrap();
        let value = if picked == "b" { 2.0 } else { 3.0 };
        assert_eq!(number(&model, end.state(), "x"), value);
        first[usize::from(picked == "c")] += 1;

        // Every item scores below a pass.
        let end = finish(&model, "p", run);
        assert_eq!(number(&model, end.state(), "n"), 1.0);
        assert_eq!(number(&model, end.state(), "x"), 0.0);
    }
    assert!(first[0] > 0 && first[1] > 0);
}

#[test]
fn what_is_not_available_is_not_scored() {
    let policies = "w:
  type: weighted
  scores:
    main.a: { bad: \"1 / x\", good: 1 }
    main.c: { pick: \"1 / (item.v - 1)\", pass: 0 }
";
    let nodes = "  a:
    type: choice
    next: b
    options:
      bad: { if: \"x != 0\" }
      good: {}
  b: { type: chance, draw: { from: items, count: 3, into: offers }, next: c }
  c:
    type: choice
    pick: { from: offers, if: \"item.v > 1\" }
    do: [{ set: n, to: \"item.v\" }]
    next: d
    pass: d
  d: { type: end }
";
    let model = small(policies, nodes).build();
    assert_eq!(number(&model, finish(&model, "w", 0).state(), "n"), 2.0);

    // An available option's score can fail, at the formula.
    let nodes = nodes.replace("if: \"x != 0\"", "if: true");
    let error = fail(&small(policies, &nodes).build(), "w");
    assert_eq!(error.message, "division by zero");
    assert_eq!(error.path, "w.scores.main.a.bad");
}

#[test]
fn a_choice_needs_a_policy_and_an_available_option() {
    let choice = "  a: { type: choice, options: { o: { if: \"x > 0\", next: b } } }
  b: { type: end }
";
    let model = small(RANDOM, choice).build();
    let pick = "  a: { type: choice, pick: { from: offers }, next: b, pass: b }
  b: { type: end }
";
    for model in [&model, &small(RANDOM, pick).build()] {
        let error = model.start(None, 0, 0).finish().unwrap_err();
        assert_eq!(error.message, "a policy is needed to choose here");
        assert_eq!(error.path, "nodes.a");
        let solved = model.solve(model.start(None, 0, 0).into_snapshot(), 10);
        assert_eq!(solved, Err(Unsolved::Failed(error)));
    }
    let weighted = "w: { type: weighted, scores: { main.a: { o: 1 } } }\n";
    for (model, policy) in [(model, "r"), (small(weighted, choice).build(), "w")] {
        let error = fail(&model, policy);
        assert_eq!(error.message, "no option is available");
        assert_eq!(error.path, "nodes.a");
    }
}

/// Appends a roll of 1 to 1000 to `x`, at a node or in a `do` list.
struct Roller;

impl Module for Roller {
    fn inputs(&self) -> Vec<Input> {
        Vec::new()
    }

    fn uses(&self) -> Vec<Use> {
        vec![Use::Effects]
    }

    fn effects(&self, call: &mut EffectCall) -> Result<(), String> {
        let roll = (call.random() * 1000.0).floor() + 1.0;
        call.add("x", roll);
        Ok(())
    }
}

/// Weighs one outcome.
struct Always;

impl Module for Always {
    fn inputs(&self) -> Vec<Input> {
        Vec::new()
    }

    fn uses(&self) -> Vec<Use> {
        vec![Use::Chance]
    }

    fn chance(&self, call: &mut ChanceCall) -> Result<(), String> {
        call.weigh("o", 1.0);
        Ok(())
    }
}

fn registry() -> Registry {
    let mut registry = Registry::default();
    registry.register_module("roll", Roller);
    registry.register_module("always", Always);
    registry
}

#[test]
fn a_weighted_choice_rolls_nothing() {
    let policies =
        "w: { type: weighted, scores: { main.a: { o: 1, p: 0 } } }\nr: { type: random }\n";
    let roll = "[{ module: roll }]";
    let choice = format!(
        "  a: {{ type: choice, options: {{ o: {{ do: {roll} }}, p: {{ if: \"false\" }} }}, \
         next: b }}\n  b: {{ type: end }}\n"
    );
    let effect = format!("  a: {{ type: effect, do: {roll}, next: b }}\n  b: {{ type: end }}\n");
    let choice = small(policies, &choice).build_with(&registry());
    let effect = small("", &effect).build_with(&registry());
    let mut carried_on = 0;
    for run in 0..100 {
        let mut plain = effect.start(None, 1, run);
        plain.finish().unwrap();
        let plain = number(&effect, plain.snapshot().state(), "x");
        let scored = finish(&choice, "w", run);
        assert_eq!(number(&choice, scored.state(), "x"), plain);
        // A random choice takes the first number of the visit for itself.
        let random = finish(&choice, "r", run);
        carried_on += u32::from(number(&choice, random.state(), "x") != plain);
    }
    assert!(carried_on > 90);
    for policy in ["w", "r"] {
        let start = choice.start(choice.policy(policy), 0, 0).into_snapshot();
        assert!(matches!(choice.solve(start, 10), Err(Unsolved::Random(_))));
    }
}

#[test]
fn moving_takes_the_first_copy() {
    // `fill` builds [a, b, a] in `bag`. `again` then moves items within `bag`.
    let policies = "fill:
  type: weighted
  scores:
    main.b: { pick: 1, pass: 0 }
    main.d: { pick: 1, pass: 0 }
    main.f: { pick: 1, pass: 0 }
    main.g: { pick: 1, pass: 0 }
r: { type: random }
";
    let draw = |item: u32, next: &str| {
        format!(
            "{{ type: chance, draw: {{ from: items, count: 1, into: offers, \
             weight: \"if(item.v == {item}, 1, 0)\" }}, next: {next} }}"
        )
    };
    let take = |from: &str, to: &str, next: &str| {
        format!(
            "{{ type: choice, pick: {{ from: {from} }}, do: [{{ move: item, to: {to} }}], \
             next: {next}, pass: {next} }}"
        )
    };
    let nodes = format!(
        "  a: {}\n  b: {}\n  c: {}\n  d: {}\n  e: {}\n  f: {}\n  g: {}\n  h: {{ type: end }}\n",
        draw(1, "b"),
        take("offers", "bag", "c"),
        draw(2, "d"),
        take("offers", "bag", "e"),
        draw(1, "f"),
        take("offers", "bag", "g"),
        take("bag", "bag", "h"),
    );
    let model = small(policies, &nodes).build();
    let mut run = model.start(model.policy("fill"), 0, 0);
    for _ in 0..6 {
        run.step().unwrap();
    }
    assert_eq!(held(&model, run.snapshot().state(), "bag"), ["a", "b", "a"]);
    assert!(held(&model, run.snapshot().state(), "offers").is_empty());

    // Another policy chooses from here: each place, or a pass, has 1/4. A pick of either `a` moves
    // the first one to the end.
    let snapshot = run.into_snapshot().with_policy(model.policy("r"));
    assert_eq!(snapshot.policy(), model.policy("r"));
    let solution = model.solve(snapshot, 100).unwrap();
    let order = |items: [&str; 3]| solution.chance(|end| held(&model, &end.state, "bag") == items);
    close(order(["b", "a", "a"]), 0.5);
    close(order(["a", "a", "b"]), 0.25);
    close(order(["a", "b", "a"]), 0.25);
}

#[test]
fn a_full_collection_refuses_an_item() {
    let policies = "w:
  type: weighted
  scores:
    main.b: { pick: 1, pass: 0 }
";
    let nodes = |to: &str| {
        format!(
            "  a: {{ type: chance, draw: {{ from: items, count: 3, into: offers }}, next: b }}
  b: {{ type: choice, pick: {{ from: offers }}, do: [{{ move: item, to: {to} }}], next: b, pass: c }}
  c: {{ type: end }}
"
        )
    };
    // `owned` holds one, so the second pick fails.
    let error = fail(&small(policies, &nodes("owned")).build(), "w");
    assert_eq!(
        error.message,
        "'owned' is full: it holds at most 1; guard this with an 'if' on the pick"
    );
    assert_eq!(error.path, "nodes.b.do[0].to");
    assert!(error.line.is_some());

    // A move within a full collection is fine.
    let state = STATE.replace("offers: {}", "offers: { capacity: 3 }");
    let nodes = nodes("offers").replace("next: b, pass: c", "next: c, pass: c");
    let model = Small {
        state: &state,
        ..small(policies, &nodes)
    }
    .build();
    let end = finish(&model, "w", 0);
    let offers = held(&model, end.state(), "offers");
    assert_eq!(offers.len(), 3);
}

#[test]
fn what_follows_a_move_sees_it() {
    let items = "a:
  attrs: { v: 7 }
  modifiers: [{ event: tick, do: [{ add: n, by: 1 }] }]
";
    let policies = "w: { type: weighted, scores: { main.b: { pick: 1, pass: 0 } } }\n";
    let nodes = "  a: { type: chance, draw: { from: items, count: 1, into: offers }, next: b }
  b:
    type: choice
    pick: { from: offers }
    do:
      - { emit: tick }
      - { move: item, to: owned }
      - { emit: tick }
      - { set: x, to: \"item.v + 10 * count(owned)\" }
    next: c
    pass: c
  c: { type: end }
";
    let model = Small {
        items,
        ..small(policies, nodes)
    }
    .build();
    let end = finish(&model, "w", 0);
    // Only the second event finds the item in an active collection.
    assert_eq!(number(&model, end.state(), "n"), 1.0);
    assert_eq!(number(&model, end.state(), "x"), 17.0);
}

#[test]
fn an_item_moves_only_once() {
    let nodes = "  a:
    type: choice
    pick: { from: offers }
    do: [{ move: item, to: bag }, { move: item, to: owned }]
    next: b
    pass: b
  b: { type: end }
";
    let errors = small("", nodes).load(&Registry::default());
    let errors: Vec<String> = errors.errors().iter().map(ToString::to_string).collect();
    assert_eq!(
        errors,
        ["main.yaml: nodes.a.do[1].to: an item can only be moved once (line 7)"]
    );
}

/// A model with random choices, weighted rolls and picks in a loop.
fn looping() -> Model {
    let nodes = "  a: { type: chance, draw: { from: items, count: 2, into: offers }, next: b }
  b:
    type: choice
    pick: { from: offers, if: \"x < 6\" }
    do: [{ add: x, by: \"item.v\" }, { move: item, to: bag }]
    next: b
    pass: c
  c:
    type: choice
    options:
      again: { if: \"n < 2\", do: [{ add: n, by: 1 }], next: a }
      roll: { next: d }
  d:
    type: chance
    outcomes:
      one: { weight: 1, next: e }
      two: { weight: 2, do: [{ add: x, by: 100 }], next: e }
  e: { type: end }
";
    small(RANDOM, nodes).build()
}

#[test]
fn simulating_random_choices_agrees_with_solving() {
    let model = looping();
    let solution = solve(&model, "r");
    close(solution.chance(|_| true), 1.0);
    assert!(solution.ends.len() > 20);
    agrees(&model, model.policy("r"), &solution);
}

#[test]
fn choices_are_the_same_on_any_threads_and_after_resuming() {
    let model = looping();
    let all = |threads| {
        common::simulate(
            &model,
            model.policy("r"),
            3,
            5000,
            NonZeroUsize::new(threads).unwrap(),
            Vec::new,
            |all: &mut Vec<Snapshot>, snapshot| all.push(snapshot.clone()),
            |all, part| all.extend(part),
        )
        .unwrap()
    };
    let one = all(1);
    assert_eq!(all(8), one);
    for (number, expected) in one.iter().enumerate().take(50) {
        let mut run = model.start(model.policy("r"), 3, number as u64);
        loop {
            let mut resumed = model.resume(run.snapshot().clone());
            resumed.finish().unwrap();
            assert_eq!(resumed.snapshot(), expected);
            if !run.step().unwrap() {
                break;
            }
        }
    }
}
