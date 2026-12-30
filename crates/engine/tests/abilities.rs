//! Items with abilities, the items at the start of a collection, moves of items, and draws from a
//! collection.

mod common;

use std::num::NonZeroU64;

use mcbuilder_engine::Registry;
use mcbuilder_engine::formula::State;
use mcbuilder_engine::runtime::{Model, Plan, Solution, What};

use crate::common::{Small, agrees, build, close, example, finish, held, number, plan};

const ITEMS: &str = "a: { attrs: { w: 1 } }
b: { attrs: { w: 3 } }
c: { attrs: { w: 0 } }
";

const X: &str = "variables:
  x: { type: number, start: 0 }
  energy: { type: number, start: 1 }
";

fn state(collections: &str) -> String {
    format!("{X}collections:\n{collections}")
}

fn small<'a>(state: &'a str, items: &'a str, nodes: &'a str) -> Small<'a> {
    Small {
        state,
        items,
        nodes,
        ..Small::default()
    }
}

fn solve(model: &Model) -> Solution {
    let start = model.start(None, 0, 0).into_snapshot();
    model.solve(start, 100_000).unwrap()
}

fn random(model: &Model) -> Solution {
    let start = model.start(model.policy("random"), 0, 0).into_snapshot();
    model.solve(start, 100_000).unwrap()
}

const RANDOM: &str = "random: { type: random }\n";

/// A scored policy for the pick node `main.a`.
fn scored(pick: &str) -> String {
    format!(
        "p: {{ type: weighted, scores: {{ main.a: {{ pick: \"{pick}\", pass: \"-100\" }} }} }}\n"
    )
}

/// The chance of an end with exactly these in a collection.
fn chance(model: &Model, solution: &Solution, collection: &str, items: &[&str]) -> f64 {
    solution.chance(|end| held(model, &end.state, collection) == items)
}

#[test]
fn a_collection_starts_with_its_items_in_map_order() {
    let state = state("  hand: { start: { b: 2, a: 1 } }\n  other: {}\n");
    let model = small(&state, ITEMS, "  a: { type: end }\n").build();
    let end = finish(&model, 1, 0);
    assert_eq!(held(&model, end.state(), "hand"), ["b", "b", "a"]);
    assert_eq!(held(&model, end.state(), "other"), [""; 0]);
    let trace = model.trace(None, 1, 0, NonZeroU64::MIN);
    assert_eq!(trace.start.len(), 1);
    assert_eq!(trace.start["hand"], ["b", "b", "a"]);
    assert!(trace.steps.iter().all(|step| step.events.is_empty()));
}

#[test]
fn a_campaign_gives_the_starting_items_to_new_players_only() {
    let state = state(
        "  kept: { lasts: campaign, start: { a: 2 } }\n  \
         lost: { start: { b: 1 } }\n  out: { lasts: campaign }\n",
    );
    // Each run moves one `a` out of `kept`, and everything out of `lost`.
    let nodes = "  a: { type: choice, pick: { from: kept }, do: [{ move: item, to: out }], next: b, pass: b }
  b: { type: end, do: [{ move: all, from: lost, to: out }] }
";
    let policies = scored("1");
    let model = Small {
        policies: &policies,
        ..small(&state, ITEMS, nodes)
    }
    .build();
    let campaign = NonZeroU64::new(3).unwrap();
    let plan = Plan {
        campaign,
        ..plan(model.policy("p"), 1, 2, 1)
    };
    let ends = model
        .simulate(
            &plan,
            Vec::new,
            |ends, run| {
                let state = run.snapshot().state();
                let held = |name| held(&model, state, name).join(" ");
                ends.push([held("kept"), held("lost"), held("out")]);
            },
            |ends, part| ends.extend(part),
            |_| {},
        )
        .unwrap();
    let player = [["a", "", "a b"], ["", "", "a b a b"], ["", "", "a b a b b"]];
    assert_eq!(ends, [player, player].concat());
    let third = model.trace(model.policy("p"), 1, 2, campaign);
    assert!(!third.start.contains_key("kept"));
    assert_eq!(third.start["lost"], ["b"]);
    assert_eq!(third.start["out"], ["a", "b", "a", "b"]);
}

#[test]
fn a_pick_that_uses_offers_only_what_can_be_used() {
    // `b` fails the pick's `if`, so its ability's, which cannot be worked out,
    // is never looked at. `c` has no `play`, and `d` cannot play now.
    let items = "a: { attrs: { w: 1 }, abilities: { play: { do: [{ add: x, by: 1 }] } } }
b: { attrs: { w: 0 }, abilities: { play: { if: \"1 / item.w > 0\", do: [] } } }
c: { attrs: { w: 1 }, abilities: { rest: { do: [] } } }
d: { attrs: { w: 1 }, abilities: { play: { if: \"energy > 5\", do: [] } } }
";
    let state = state("  hand: { start: { d: 1, c: 1, b: 1, a: 1 } }\n");
    let nodes = "  a: { type: choice, pick: { from: hand, if: \"item.w > 0\" }, do: [{ use: play }], next: b, pass: b }
  b: { type: end }
";
    let model = Small {
        policies: RANDOM,
        ..small(&state, items, nodes)
    }
    .build();
    let solution = random(&model);
    // Only `a` and a pass.
    close(
        solution.chance(|end| number(&model, &end.state, "x") == 1.0),
        0.5,
    );
    let trace = model.trace(model.policy("random"), 1, 0, NonZeroU64::MIN);
    let What::Choice { options, .. } = &trace.steps[0].events[0].what else {
        panic!("not a choice");
    };
    let available: Vec<bool> = options.iter().map(|o| o.available).collect();
    assert_eq!(available, [false, false, false, true, true]);
}

#[test]
fn an_ability_used_does_not_check_its_if_again() {
    let items = "a: { abilities: { play: { if: \"energy >= 1\", do: [{ add: x, by: 1 }] } } }\n";
    let state = state("  hand: { start: { a: 1 } }\n");
    let nodes = "  a: { type: choice, pick: { from: hand }, do: [{ add: energy, by: -1 }, { use: play }], next: b, pass: b }
  b: { type: end }
";
    let policies = scored("1");
    let model = Small {
        policies: &policies,
        ..small(&state, items, nodes)
    }
    .build();
    let mut run = model.start(model.policy("p"), 1, 0);
    run.finish().unwrap();
    assert_eq!(number(&model, run.snapshot().state(), "x"), 1.0);
}

/// `hand` holds `a`, `b` and `a`, and `a` can use itself up.
const PILES: &str = "  hand: { start: { a: 1, b: 1 } }
  extra: { start: { a: 1 } }
  discard: { start: { a: 1, b: 1 } }
  spent: {}
";

const GATHER: &str = "  a: { type: effect, do: [{ move: all, from: extra, to: hand }], next: b }\n";

#[test]
fn copies_are_taken_from_the_first() {
    let state = state(PILES);
    let nodes = format!(
        "{GATHER}  b: {{ type: choice, pick: {{ from: hand }}, do: [{{ move: item, to: spent }}], next: c, pass: c }}
  c: {{ type: end }}
"
    );
    let model = Small {
        policies: RANDOM,
        ..small(&state, ITEMS, &nodes)
    }
    .build();
    let solution = random(&model);
    // Either copy of `a` leads to the same state.
    assert_eq!(solution.ends.len(), 3);
    close(chance(&model, &solution, "hand", &["b", "a"]), 0.5);
    close(chance(&model, &solution, "hand", &["a", "a"]), 0.25);
    close(chance(&model, &solution, "hand", &["a", "b", "a"]), 0.25);
    agrees(&model, model.policy("random"), &solution);
}

#[test]
fn a_used_up_item_moves_twice() {
    let items = "a: { abilities: { play: { do: [{ move: item, to: spent }] } } }\nb: {}\n";
    let state = state(PILES);
    let nodes = format!(
        "{GATHER}  b: {{ type: choice, pick: {{ from: hand }}, do: [{{ move: item, to: discard }}, {{ use: play }}], next: c, pass: c }}
  c: {{ type: end }}
"
    );
    let policies = "p: { type: weighted, scores: { main.b: { pick: \"1\", pass: \"0\" } } }\n";
    let model = Small {
        policies,
        ..small(&state, items, &nodes)
    }
    .build();
    let mut run = model.start(model.policy("p"), 1, 0);
    run.finish().unwrap();
    let state = run.snapshot().state();
    assert_eq!(held(&model, state, "hand"), ["b", "a"]);
    // The first copy in `discard` goes on, not the one just put there.
    assert_eq!(held(&model, state, "discard"), ["b", "a"]);
    assert_eq!(held(&model, state, "spent"), ["a"]);

    let trace = model.trace(model.policy("p"), 1, 0, NonZeroU64::MIN);
    let used: Vec<(u32, &What)> = trace.steps[1]
        .events
        .iter()
        .map(|entry| (entry.depth, &entry.what))
        .collect();
    let ability = What::Ability {
        item: "a".to_string(),
        ability: "play".to_string(),
    };
    let at = used.iter().position(|(_, what)| **what == ability).unwrap();
    assert_eq!(used[at].0, 0);
    assert!(used[at + 1..].iter().all(|(depth, _)| *depth == 1));
    assert_eq!(used.len(), at + 3);
}

#[test]
fn moving_an_item_to_its_own_collection_puts_it_at_the_end() {
    let state = state("  hand: { capacity: 2, start: { a: 1, b: 1 } }\n");
    let nodes = "  a: { type: choice, pick: { from: hand }, do: [{ move: item, to: hand }], next: b, pass: b }
  b: { type: end }
";
    let policies = scored("2 - item.w");
    let model = Small {
        policies: &policies,
        ..small(&state, ITEMS, nodes)
    }
    .build();
    let mut run = model.start(model.policy("p"), 1, 0);
    run.finish().unwrap();
    assert_eq!(held(&model, run.snapshot().state(), "hand"), ["b", "a"]);
}

#[test]
fn every_kind_of_node_can_move_everything() {
    let state = state("  one: { start: { a: 1, b: 1 } }\n  two: { start: { c: 1 } }\n");
    let there = "{ move: all, from: one, to: two }";
    let back = "{ move: all, from: two, to: one }";
    let nodes = format!(
        "  a: {{ type: effect, do: [{there}], next: b }}
  b: {{ type: chance, outcomes: {{ only: {{ weight: 1, do: [{back}], next: c }} }} }}
  c: {{ type: choice, options: {{ only: {{ do: [{there}], next: d }} }} }}
  d: {{ type: choice, pick: {{ from: two }}, do: [{back}], next: e, pass: e }}
  e: {{ type: end, do: [{there}] }}
"
    );
    let policies =
        "p: { type: weighted, scores: { main.c: { only: 1 }, main.d: { pick: 1, pass: 0 } } }\n";
    let model = Small {
        policies,
        ..small(&state, ITEMS, &nodes)
    }
    .build();
    let mut run = model.start(model.policy("p"), 1, 0);
    run.finish().unwrap();
    let state = run.snapshot().state();
    assert_eq!(held(&model, state, "one"), [""; 0]);
    // Order is kept: `c a b`, then `c a b` back and forth.
    assert_eq!(held(&model, state, "two"), ["c", "a", "b"]);
}

/// The error of the first run of `model` under policy `p`.
#[track_caller]
fn stops(model: &Model, expected: &[&str]) {
    let mut run = model.start(model.policy("p"), 1, 0);
    let error = run.finish().unwrap_err().to_string();
    for part in expected {
        assert!(error.contains(part), "{error}");
    }
    let start = model.start(model.policy("p"), 0, 0).into_snapshot();
    assert_eq!(model.solve(start, 100).unwrap_err().to_string(), error);
}

#[test]
fn moving_an_item_that_is_gone_is_an_error() {
    let state = state("  hand: { start: { a: 1 } }\n  other: {}\n");
    let nodes = "  a: { type: choice, pick: { from: hand }, do: [{ move: all, from: hand, to: other }, { move: item, to: hand }], next: b, pass: b }
  b: { type: end }
";
    let policies = scored("1");
    let model = Small {
        policies: &policies,
        ..small(&state, ITEMS, nodes)
    }
    .build();
    stops(
        &model,
        &[
            "nodes.a.do[1].to",
            "'a' is no longer in 'hand'",
            "'move: all'",
        ],
    );
}

#[test]
fn moving_into_too_little_room_is_an_error_and_moves_nothing() {
    let state = state("  hand: { start: { a: 2 } }\n  small: { capacity: 2, start: { b: 1 } }\n");
    let nodes = "  a: { type: effect, do: [{ move: all, from: hand, to: small }], next: b }
  b: { type: end }
";
    let policies = scored("1").replace("main.a: { pick: \"1\", pass: \"-100\" }", "");
    let model = Small {
        policies: &policies,
        ..small(&state, ITEMS, nodes)
    }
    .build();
    stops(&model, &["'small' is full", "nothing was moved"]);
    let trace = model.trace(model.policy("p"), 1, 0, NonZeroU64::MIN);
    assert!(trace.steps[0].events.is_empty());

    // The same when an ability moves the picked item.
    let items = "a: { abilities: { play: { do: [{ move: item, to: small }] } } }\nb: {}\n";
    let state = state.replace("capacity: 2", "capacity: 1");
    let nodes = "  a: { type: choice, pick: { from: hand }, do: [{ use: play }], next: b, pass: b }
  b: { type: end }
";
    let policies = scored("1");
    let model = Small {
        policies: &policies,
        ..small(&state, items, nodes)
    }
    .build();
    stops(&model, &["a.abilities.play.do[0].to", "'small' is full"]);
}

/// Draws into `hand` from `deck`, with these entries of `draw`.
fn pile(collections: &str, entries: &str) -> Model {
    let state = state(collections);
    let nodes = format!(
        "  a: {{ type: chance, draw: {{ from: deck, into: hand, {entries} }}, next: b }}
  b: {{ type: end }}
"
    );
    small(&state, ITEMS, &nodes).build()
}

const DECK: &str = "  deck: { start: { a: 2, b: 1 } }\n  hand: {}\n";

#[test]
fn drawing_from_a_pile_takes_the_copies_out() {
    let model = pile(DECK, "count: 2");
    let solution = solve(&model);
    assert_eq!(solution.ends.len(), 3);
    for (hand, deck) in [(["a", "a"], "b"), (["a", "b"], "a"), (["b", "a"], "a")] {
        close(chance(&model, &solution, "hand", &hand), 1.0 / 3.0);
        let same = |end: &mcbuilder_engine::runtime::End| {
            held(&model, &end.state, "hand") == hand && held(&model, &end.state, "deck") == [deck]
        };
        close(solution.chance(same), 1.0 / 3.0);
    }
    agrees(&model, None, &solution);
}

#[test]
fn each_copy_in_a_pile_has_its_weight() {
    let model = pile(DECK, "count: 2, weight: \"item.w\"");
    let solution = solve(&model);
    close(
        chance(&model, &solution, "hand", &["a", "a"]),
        2.0 / 5.0 / 4.0,
    );
    close(
        chance(&model, &solution, "hand", &["a", "b"]),
        2.0 / 5.0 * 3.0 / 4.0,
    );
    close(chance(&model, &solution, "hand", &["b", "a"]), 3.0 / 5.0);
    agrees(&model, None, &solution);
}

#[test]
fn a_pile_gives_what_it_has() {
    // `c` weighs nothing, so it stays.
    let collections = "  deck: { start: { c: 1, a: 1 } }\n  hand: {}\n";
    let model = pile(collections, "count: 5, weight: \"item.w\"");
    let end = finish(&model, 1, 0);
    assert_eq!(held(&model, end.state(), "hand"), ["a"]);
    assert_eq!(held(&model, end.state(), "deck"), ["c"]);

    // Excluded by name, though it is another copy that `other` holds.
    let collections =
        "  deck: { start: { a: 2, b: 1 } }\n  hand: {}\n  other: { start: { a: 1 } }\n";
    let model = pile(collections, "count: 3, exclude: [other]");
    let end = finish(&model, 1, 0);
    assert_eq!(held(&model, end.state(), "hand"), ["b"]);
    assert_eq!(held(&model, end.state(), "deck"), ["a", "a"]);

    // Emptied before the weights are worked out, and limited by room.
    let collections = "  deck: { start: { a: 3 } }\n  hand: { capacity: 2, start: { b: 1 } }\n";
    let model = pile(
        collections,
        "count: 1, weight: \"if(count(hand) == 0, 1, 0)\"",
    );
    let end = finish(&model, 1, 0);
    assert_eq!(held(&model, end.state(), "hand"), ["a"]);
    let model = pile(collections, "count: 2, keep: true");
    let end = finish(&model, 1, 0);
    assert_eq!(held(&model, end.state(), "hand"), ["b", "a"]);
    assert_eq!(held(&model, end.state(), "deck"), ["a", "a"]);
}

#[test]
fn the_first_copy_leaves_a_pile() {
    let collections =
        "  deck: { start: { a: 1, b: 1 } }\n  extra: { start: { a: 1 } }\n  hand: {}\n";
    let state = state(collections);
    let nodes = "  a: { type: effect, do: [{ move: all, from: extra, to: deck }], next: b }
  b: { type: chance, draw: { from: deck, into: hand, count: 1, weight: \"if(item.w == 1, 1, 0)\" }, next: c }
  c: { type: end }
";
    let model = small(&state, ITEMS, nodes).build();
    for run in 0..20 {
        let end = finish(&model, 1, run);
        assert_eq!(held(&model, end.state(), "deck"), ["b", "a"]);
    }
    assert_eq!(solve(&model).ends.len(), 1);
}

#[track_caller]
fn fails(items: &str, collections: &str, nodes: &str, expected: &[(&str, &str)]) {
    let state = state(collections);
    let loaded = small(&state, items, nodes).load(&Registry::default());
    let errors: Vec<String> = loaded.errors().iter().map(ToString::to_string).collect();
    for (place, what) in expected {
        let found = errors
            .iter()
            .any(|e| e.starts_with(place) && e.contains(what));
        assert!(found, "no error '{place}… {what}' among {errors:#?}");
    }
    assert_eq!(errors.len(), expected.len(), "{errors:#?}");
}

const END: &str = "  a: { type: end }\n";

#[test]
fn a_bad_start_is_reported() {
    let start = |entry: &str, expected: &[(&str, &str)]| {
        fails(ITEMS, &format!("  hand: {entry}\n"), END, expected);
    };
    let at = "state.yaml: collections.hand.start";
    start(
        "{ start: { d: 1 } }",
        &[(&format!("{at}.d"), "no item called 'd'")],
    );
    for bad in ["0", "1.5", "-1", "many"] {
        start(
            &format!("{{ start: {{ a: {bad} }} }}"),
            &[(&format!("{at}.a"), "whole number of 1 or more")],
        );
    }
    start(
        "{ capacity: 2, start: { a: 2, b: 1 } }",
        &[(at, "holds 3 items at first, but at most 2")],
    );
    start("{ start: { a: 9999, b: 1 } }", &[]);
    start(
        "{ start: { a: 9999, b: 2 } }",
        &[(at, "holds 10001 items at first; the limit is 10000")],
    );
    start("{ start: [a] }", &[(at, "expected a mapping")]);
    fails(
        ITEMS,
        "  items: {}\n",
        END,
        &[("state.yaml: collections.items", "cannot be called 'items'")],
    );
}

#[test]
fn a_misplaced_effect_is_reported() {
    let collections = "  hand: {}\n  other: {}\n";
    let all = "{ move: all, from: hand, to: other }";
    let items = format!(
        "a:
  modifiers:
    - event: tick
      do: [{all}, {{ move: item, to: hand }}, {{ use: play }}]
  abilities:
    play: {{ do: [{{ use: play }}, {{ move: item, to: hand }}, {{ move: item, to: other }}, {all}, {all}] }}
"
    );
    let modifier = "items.yaml: a.modifiers[0].do";
    let ability = "items.yaml: a.abilities.play.do";
    fails(
        &items,
        collections,
        END,
        &[
            (
                &format!("{modifier}[0].from"),
                "cannot be used in a modifier",
            ),
            (&format!("{modifier}[1].to"), "only allowed in a pick node"),
            (&format!("{modifier}[2].use"), "only allowed in a pick node"),
            (&format!("{ability}[0].use"), "only allowed in a pick node"),
            (
                &format!("{ability}[2].to"),
                "an item can only be moved once",
            ),
        ],
    );

    let items = "a: { abilities: { play: { do: [] } } }\n";
    let nodes = "  a: { type: effect, do: [{ use: play }, { move: item, to: hand }], next: b }
  b: { type: choice, pick: { from: hand }, do: [{ use: play }, { use: play }], next: c, pass: c }
  c: { type: choice, pick: { from: hand }, do: [{ use: plays }], next: d, pass: d }
  d: { type: effect, do: [{ move: all, from: hand, to: hand }, { move: all, from: hand, to: nowhere }], next: e }
  e: { type: end }
";
    fails(
        items,
        collections,
        nodes,
        &[
            (
                "main.yaml: nodes.a.do[0].use",
                "only allowed in a pick node",
            ),
            ("main.yaml: nodes.a.do[1].to", "only allowed in a pick node"),
            ("main.yaml: nodes.b.do[1].use", "only be used once"),
            (
                "main.yaml: nodes.c.do[0].use",
                "no item has an ability 'plays' (did you mean 'play'?)",
            ),
            ("main.yaml: nodes.d.do[0].to", "the same collection"),
            (
                "main.yaml: nodes.d.do[1].to",
                "no collection called 'nowhere'",
            ),
        ],
    );
}

#[test]
fn a_badly_written_effect_or_ability_is_reported() {
    let collections = "  hand: {}\n  other: {}\n";
    let nodes = "  a: { type: effect, do: [{ move: all, to: hand }], next: b }
  b: { type: choice, pick: { from: hand }, do: [{ move: item, from: hand, to: other }], next: c, pass: c }
  c: { type: end }
";
    fails(
        ITEMS,
        collections,
        nodes,
        &[
            ("main.yaml: nodes.a.do[0]", "missing field 'from'"),
            ("main.yaml: nodes.b.do[0].from", "'move' takes no 'from'"),
        ],
    );
    let items = "a: { abilities: { play: { if: \"item.w > 0\" } } }
b: { attrs: { w: 1 }, abilities: { play: { if: \"1\", do: [{ add: x, by: \"item.v\" }] } } }
";
    fails(
        items,
        "  hand: {}\n",
        END,
        &[
            ("items.yaml: a.abilities.play", "missing field 'do'"),
            ("items.yaml: a.abilities.play.if", "no attribute 'w'"),
            ("items.yaml: b.abilities.play.if", "needs true or false"),
            (
                "items.yaml: b.abilities.play.do[0].by",
                "'b' has no attribute 'v'",
            ),
        ],
    );
}

#[test]
fn a_bad_pile_is_reported() {
    let nodes = |from: &str| {
        format!(
            "  a: {{ type: chance, draw: {{ from: {from}, into: hand, count: 1 }}, next: b }}
  b: {{ type: end }}
"
        )
    };
    let at = "main.yaml: nodes.a.draw.from";
    let hand = "  hand: {}\n";
    fails(
        ITEMS,
        hand,
        &nodes("deck"),
        &[(at, "no collection called 'deck'")],
    );
    fails(ITEMS, hand, &nodes("hand"), &[(at, "drawn into")]);
}

fn deck() -> Model {
    build(&example("deck").into_project().unwrap())
}

#[test]
fn the_deck_is_the_same_on_any_number_of_threads() {
    let model = deck();
    for policy in ["random", "attacker", "careful"] {
        let results = |threads| {
            let plan = plan(model.policy(policy), 5, 5000, threads);
            model
                .simulate(
                    &plan,
                    Vec::new,
                    |all, run| all.push((run.snapshot().clone(), run.records().to_vec())),
                    |all, part| all.extend(part),
                    |_| {},
                )
                .unwrap()
        };
        assert_eq!(results(1), results(8));
    }
}

#[test]
fn the_deck_gains_cards_only_from_rewards() {
    let model = deck();
    for policy in ["random", "attacker", "careful"] {
        for number in 0..300 {
            let mut run = model.start(model.policy(policy), 3, number);
            let cards = |state: &State| {
                ["deck", "hand", "discard", "spent", "powers"]
                    .into_iter()
                    .map(|name| held(&model, state, name).len())
                    .sum::<usize>()
            };
            let mut before = cards(run.snapshot().state());
            assert_eq!(before, 8);
            while let Some(node) = run.snapshot().position() {
                run.step().unwrap();
                let after = cards(run.snapshot().state());
                if model.name(node) == ("climb", "reward") {
                    assert!(after == before || after == before + 1);
                } else {
                    assert_eq!(after, before, "{:?}", model.name(node));
                }
                before = after;
            }
        }
    }
}

/// Sorts the collection `hand` with these `do` lists, from the items given to
/// it, and returns what `hand` and `other` hold.
fn moved(start: &str, lists: &[&str]) -> (Vec<String>, Vec<String>) {
    let state = format!(
        "variables:\n  x: {{ type: number, start: 0 }}\ncollections:\n  \
         hand: {{ start: {start} }}\n  other: {{ start: {{ d: 1 }} }}\n  small: {{ capacity: 1 }}\n"
    );
    let model = Small {
        state: &state,
        items: SORTED,
        nodes: &common::chain(lists),
        ..Small::default()
    }
    .build();
    let end = common::finish(&model, 1, 0);
    let names = |collection| {
        let held = held(&model, end.state(), collection);
        held.into_iter().map(String::from).collect()
    };
    (names("hand"), names("other"))
}

const SORTED: &str = "a: { tags: [up] }
b: { tags: [up] }
c: {}
d: {}
";

#[test]
fn move_all_with_an_if_moves_some_and_keeps_their_order() {
    let up = |from: &str, to: &str| {
        format!("{{ move: all, from: {from}, to: {to}, if: \"tagged(item, 'up')\" }}")
    };
    let start = "{ a: 1, c: 1, b: 1, d: 1 }";
    let (hand, other) = moved(start, &[&up("hand", "other")]);
    assert_eq!(
        (hand, other),
        (
            vec!["c".into(), "d".into()],
            vec!["d".into(), "a".into(), "b".into()]
        )
    );
    // Within one collection, those moved go to its end.
    let (hand, other) = moved(start, &[&up("hand", "hand")]);
    assert_eq!(hand, ["c", "d", "a", "b"]);
    assert_eq!(other, ["d"]);
    // True for none, or for all.
    let none = "{ move: all, from: hand, to: hand, if: false }";
    let all = "{ move: all, from: hand, to: hand, if: true }";
    assert_eq!(moved(start, &[none, all]).0, ["a", "c", "b", "d"]);
    // All are tried before any moves.
    let few = "{ move: all, from: hand, to: other, if: \"count(other) < 2\" }";
    assert_eq!(moved(start, &[few]).1, ["d", "a", "c", "b", "d"]);
}

#[test]
fn only_what_moves_needs_to_fit() {
    let one = "{ move: all, from: hand, to: small, if: \"tagged(item, 'up')\" }";
    assert_eq!(moved("{ c: 1, a: 1, d: 1 }", &[one]).0, ["c", "d"]);
    let state = "variables:\n  x: { type: number, start: 0 }\ncollections:\n  \
                 hand: { start: { a: 1, b: 1 } }\n  small: { capacity: 1 }\n";
    let model = Small {
        state,
        items: SORTED,
        nodes: &common::chain(&[one]),
        ..Small::default()
    }
    .build();
    let mut run = model.start(None, 1, 0);
    let error = run.finish().unwrap_err().to_string();
    assert!(error.contains("'small' is full"), "{error}");
}

#[test]
fn a_bad_if_on_move_all_is_reported() {
    let collections = "  hand: {}\n  other: {}\n";
    let nodes = "  a: { type: effect, do: [{ move: all, from: hand, to: other, if: \"count(hand)\" }], next: b }
  b: { type: effect, do: [{ move: all, from: hand, to: hand, if: 1 }], next: c }
  c: { type: effect, do: [{ set: x, to: 1, if: true }], next: d }
  d: { type: effect, do: [{ move: all, from: hand, to: hand }], next: e }
  e: { type: end }
";
    fails(
        ITEMS,
        collections,
        nodes,
        &[
            ("main.yaml: nodes.a.do[0].if", "needs true or false"),
            ("main.yaml: nodes.b.do[0].if", "true, false or a formula"),
            (
                "main.yaml: nodes.b.do[0].to",
                "the same collection, which needs an 'if'",
            ),
            ("main.yaml: nodes.c.do[0].if", "'set' takes no 'if'"),
            (
                "main.yaml: nodes.d.do[0].to",
                "the same collection, which needs an 'if'",
            ),
        ],
    );
}
