//! Counters: numbers that belong to one copy of an item.

mod common;

use std::num::NonZeroU64;

use mcbuilder_engine::Registry;
use mcbuilder_engine::formula::State;
use mcbuilder_engine::runtime::{Game, Plan, Solution};

use crate::common::{Small, agrees, close, held, number, plan};

/// `tally` counts ticks, and `drum` adds 10 to `x` on every third.
const ITEMS: &str = "tally:
  counters: { n: 0 }
  modifiers: [{ event: tick, do: [{ add: item.n, by: 1 }] }]
drum:
  counters: { hits: 0 }
  modifiers:
    - event: tick
      do: [{ add: item.hits, by: 1 }]
    - event: tick
      if: \"item.hits == 3\"
      do: [{ set: item.hits, to: 0 }, { add: x, by: 10 }]
card:
  counters: { n: 0, spare: 7 }
  abilities:
    grow:
      do: [{ add: item.n, by: 1 }, { move: item, to: out }, { add: item.n, by: 10 }]
    move_first:
      do: [{ move: item, to: out }, { add: item.n, by: 5 }]
plain: {}
";

/// Every game has the collection `out`, which `card` moves itself to.
fn state(collections: &str) -> String {
    let out = if collections.contains("  out:") {
        ""
    } else {
        "  out: {}\n"
    };
    format!("variables:\n  x: {{ type: number, start: 0 }}\ncollections:\n{collections}{out}")
}

fn game(collections: &str, nodes: &str, policies: &str) -> Game {
    let state = state(collections);
    Small {
        state: &state,
        items: ITEMS,
        nodes,
        policies,
        ..Small::default()
    }
    .build()
}

const RANDOM: &str = "random: { type: random }\n";

/// The first counter of each copy in a collection; -1 for one without.
fn counts(game: &Game, state: &State, collection: &str) -> Vec<f64> {
    let held = game.counters(state, collection).unwrap();
    held.map(|counters| counters.first().map_or(-1.0, |c| c.1))
        .collect()
}

fn end(game: &Game) -> State {
    let mut run = game.start(game.policies().next().and_then(|p| game.policy(p)), 1, 0);
    run.finish().unwrap();
    run.into_snapshot().state().clone()
}

fn solve(game: &Game, policy: &str) -> Solution {
    let start = game.start(game.policy(policy), 0, 0).into_snapshot();
    game.solve(start, 100_000).unwrap()
}

/// Nodes `a`, `n1` and so on, each with these effects, then an end.
fn effects(lists: &[&str]) -> String {
    common::chain(lists)
}

const TICK: &str = "{ emit: tick }";

#[test]
fn copies_count_apart_and_keep_their_counts_as_they_move() {
    let collections = "  owned: { active: true, start: { tally: 1 } }
  bench: { start: { tally: 1, plain: 1 } }
";
    let back = "{ move: all, from: bench, to: owned }";
    let away = "{ move: all, from: owned, to: bench }";
    let game = game(collections, &effects(&[TICK, back, TICK]), "");
    let state = end(&game);
    assert_eq!(counts(&game, &state, "owned"), [2.0, 1.0, -1.0]);
    let counters: Vec<_> = game.counters(&state, "owned").unwrap().collect();
    assert_eq!(counters[0], [("n", 2.0)]);
    assert!(counters[2].is_empty());

    // Away from the active collections they stop counting, and keep the count.
    let state = end(&self::game(
        collections,
        &effects(&[TICK, away, TICK, back, TICK]),
        "",
    ));
    assert_eq!(held(&game, &state, "owned"), ["tally", "plain", "tally"]);
    assert_eq!(counts(&game, &state, "owned"), [1.0, -1.0, 2.0]);
}

#[test]
fn every_third_time_exactly() {
    let collections = "  owned: { active: true, start: { drum: 1 } }\n";
    for (ticks, x, left) in [
        (2, 0.0, 2.0),
        (3, 10.0, 0.0),
        (8, 20.0, 2.0),
        (9, 30.0, 0.0),
    ] {
        let game = game(collections, &effects(&vec![TICK; ticks]), "");
        let state = end(&game);
        assert_eq!(number(&game, &state, "x"), x, "{ticks}");
        assert_eq!(counts(&game, &state, "owned"), [left], "{ticks}");
    }
}

#[test]
fn a_copy_drawn_from_items_is_new() {
    let draw = |next: &str| {
        format!(
            "{{ type: chance, draw: {{ from: items, count: 1, into: owned, keep: true, \
             weight: \"if(tagged(item, 'counted'), 1, 0)\" }}, next: {next} }}"
        )
    };
    let state = state("  owned: { active: true }\n");
    let items = ITEMS.replace("tally:\n", "tally:\n  tags: [counted]\n");
    let nodes = format!(
        "  a: {}\n  b: {{ type: effect, do: [{TICK}], next: c }}\n  c: {}\n  d: {{ type: end }}\n",
        draw("b"),
        draw("d")
    );
    let game = Small {
        state: &state,
        items: &items,
        nodes: &nodes,
        ..Small::default()
    }
    .build();
    assert_eq!(counts(&game, &end(&game), "owned"), [1.0, 0.0]);
}

/// `a` picks from `hand` and uses `ability`, or passes.
fn using(ability: &str) -> String {
    format!(
        "  a: {{ type: choice, pick: {{ from: hand }}, do: [{{ use: {ability} }}], next: b, pass: b }}
  b: {{ type: end }}
"
    )
}

#[test]
fn a_picked_copy_is_followed_as_its_counters_change() {
    // Changed, moved and changed again, with a copy alike left behind.
    let collections = "  hand: { start: { card: 2 } }\n  out: {}\n";
    let game = game(collections, &using("grow"), RANDOM);
    let solution = solve(&game, "random");
    assert_eq!(solution.ends.len(), 2);
    let picked = |end: &mcbuilder_engine::runtime::End| {
        counts(&game, &end.state, "hand") == [0.0] && counts(&game, &end.state, "out") == [11.0]
    };
    close(solution.chance(picked), 2.0 / 3.0);
    agrees(&game, game.policy("random"), &solution);

    // Moved first, to where a copy alike is already.
    let collections = "  hand: { start: { card: 1 } }\n  out: { start: { card: 1 } }\n";
    let game = self::game(
        collections,
        &using("move_first"),
        "p: { type: weighted, scores: { main.a: { pick: 1, pass: 0 } } }\n",
    );
    assert_eq!(counts(&game, &end(&game), "out"), [0.0, 5.0]);
}

#[test]
fn the_copy_picked_is_the_one_changed() {
    let collections = "  hand: { start: { card: 1, plain: 1 } }\n  more: { start: { card: 1 } }\n";
    let nodes = "  a: { type: effect, do: [{ move: all, from: more, to: hand }], next: b }
  b: { type: choice, pick: { from: hand, if: \"tagged(item, 'c')\" }, do: [{ add: item.n, by: 1 }], next: c, pass: c }
  c: { type: end }
";
    let state = state(collections);
    let items = ITEMS.replace("card:\n", "card:\n  tags: [c]\n");
    let game = Small {
        state: &state,
        items: &items,
        nodes,
        policies: RANDOM,
        ..Small::default()
    }
    .build();
    let solution = solve(&game, "random");
    // Which of the two alike was picked shows in the order.
    assert_eq!(solution.ends.len(), 3);
    for expected in [[1.0, -1.0, 0.0], [0.0, -1.0, 1.0], [0.0, -1.0, 0.0]] {
        close(
            solution.chance(|end| counts(&game, &end.state, "hand") == expected),
            1.0 / 3.0,
        );
    }
    agrees(&game, game.policy("random"), &solution);
}

#[test]
fn a_picked_copy_is_followed_through_a_move_of_everything() {
    let collections = "  hand: { start: { card: 1 } }\n  out: { start: { card: 1 } }\n";
    let nodes = |then: &str| {
        format!(
            "  a: {{ type: choice, pick: {{ from: hand }}, do: [{{ move: all, from: hand, to: out }}, \
             {{ add: item.n, by: 1 }}{then}], next: b, pass: b }}
  b: {{ type: end }}
"
        )
    };
    let policies = "p: { type: weighted, scores: { main.a: { pick: 1, pass: 0 } } }\n";
    let game = game(collections, &nodes(""), policies);
    assert_eq!(counts(&game, &end(&game), "out"), [0.0, 1.0]);

    let game = self::game(collections, &nodes(", { move: item, to: hand }"), policies);
    let error = game.start(game.policy("p"), 1, 0).finish().unwrap_err();
    assert!(error.message.contains("no longer in 'hand'"), "{error}");
}

#[test]
fn equal_states_merge_and_different_counts_stay_apart() {
    let collections = "  hand: { start: { card: 2 } }\n  out: {}\n";
    // Two picks: the same copy twice, or one each.
    let nodes = "  a: { type: choice, pick: { from: hand }, do: [{ add: item.n, by: 1 }], next: b, pass: b }
  b: { type: choice, pick: { from: hand }, do: [{ add: item.n, by: 1 }], next: c, pass: c }
  c: { type: end }
";
    let game = game(collections, nodes, RANDOM);
    let solution = solve(&game, "random");
    // [0,0], [1,0], [0,1], [2,0], [0,2] and [1,1].
    assert_eq!(solution.ends.len(), 6);
    let found =
        |expected: [f64; 2]| solution.chance(|end| counts(&game, &end.state, "hand") == expected);
    close(found([1.0, 1.0]), 2.0 / 9.0);
    close(found([2.0, 0.0]), 1.0 / 9.0);
    close(found([1.0, 0.0]), 2.0 / 9.0);
    agrees(&game, game.policy("random"), &solution);
}

#[test]
fn a_pile_tells_copies_with_different_counters_apart() {
    // `other` is active, so its copy counts to 2 before joining the deck.
    let collections = "  deck: { start: { tally: 2 } }
  other: { active: true, start: { tally: 1 } }
  hand: {}
";
    let join = "{ move: all, from: other, to: deck }";
    let state = state(collections);
    let nodes = format!(
        "  a: {{ type: effect, do: [{TICK}, {TICK}, {join}], next: b }}
  b: {{ type: chance, draw: {{ from: deck, into: hand, count: 2, weight: \"1 + item.n\" }}, next: c }}
  c: {{ type: end }}
"
    );
    let game = Small {
        state: &state,
        items: ITEMS,
        nodes: &nodes,
        ..Small::default()
    }
    .build();
    let start = game.start(None, 0, 0).into_snapshot();
    let solution = game.solve(start, 100).unwrap();
    assert_eq!(solution.ends.len(), 3);
    let found = |hand: [f64; 2], deck: f64| {
        solution.chance(|end| {
            counts(&game, &end.state, "hand") == hand && counts(&game, &end.state, "deck") == [deck]
        })
    };
    // Weights 1, 1 and 3.
    close(found([2.0, 0.0], 0.0), 3.0 / 5.0);
    close(found([0.0, 2.0], 0.0), 2.0 / 5.0 * 3.0 / 4.0);
    close(found([0.0, 0.0], 2.0), 2.0 / 5.0 * 1.0 / 4.0);
    agrees(&game, None, &solution);
}

#[test]
fn a_counter_of_a_lasting_collection_lasts_a_campaign() {
    let collections = "  kept: { active: true, lasts: campaign, start: { tally: 1 } }
  lost: { active: true, start: { tally: 1 } }
";
    let game = game(collections, &effects(&[TICK]), "");
    let campaign = NonZeroU64::new(3).unwrap();
    let plan = Plan {
        campaign,
        ..plan(None, 1, 2, 1)
    };
    let found = game
        .simulate(
            &plan,
            Vec::new,
            |all, run| {
                let state = run.snapshot().state();
                all.push([
                    counts(&game, state, "kept")[0],
                    counts(&game, state, "lost")[0],
                ]);
            },
            |all, part| all.extend(part),
            |_| {},
        )
        .unwrap();
    let player = [[1.0, 1.0], [2.0, 1.0], [3.0, 1.0]];
    assert_eq!(found, [player, player].concat());
    let third = game.trace(None, 1, 2, campaign);
    assert_eq!(third.start_counters["kept"][0].0, [("n".to_string(), 2.0)]);
    assert_eq!(third.start_counters["lost"][0].0, [("n".to_string(), 0.0)]);
}

#[test]
fn sum_adds_up_a_counter() {
    let collections = "  owned: { active: true, start: { tally: 2, card: 1, plain: 1 } }\n";
    let game = game(
        collections,
        &effects(&[TICK, TICK, "{ set: x, to: \"sum(owned, 'n')\" }"]),
        "",
    );
    let state = end(&game);
    assert_eq!(number(&game, &state, "x"), 4.0);
}

#[test]
fn a_counter_is_never_minus_zero() {
    let collections = "  owned: { active: true, start: { card: 1 } }\n";
    let nodes = "  a: { type: choice, pick: { from: owned }, do: [{ set: item.n, to: \"-item.n\" }], next: b, pass: b }
  b: { type: end }
";
    let game = game(collections, nodes, RANDOM);
    for run in 0..10 {
        let mut traced = game.start(game.policy("random"), 1, run);
        traced.finish().unwrap();
        let n = counts(&game, traced.snapshot().state(), "owned")[0];
        assert!(n.is_sign_positive());
    }
    assert_eq!(solve(&game, "random").ends.len(), 1);
}

#[test]
fn what_a_picked_item_lacks_stops_the_run() {
    let collections = "  hand: { start: { plain: 1 } }\n";
    let nodes = "  a: { type: choice, pick: { from: hand }, do: [{ add: item.n, by: 1 }], next: b, pass: b }
  b: { type: end }
";
    let policies = "p: { type: weighted, scores: { main.a: { pick: 1, pass: 0 } } }\n";
    let changed = game(collections, nodes, policies);
    let error = changed
        .start(changed.policy("p"), 1, 0)
        .finish()
        .unwrap_err();
    assert_eq!(error.message, "item 'plain' has no counter 'n'");
    assert_eq!(error.path, "nodes.a.do[0].add");

    let read = self::game(
        collections,
        &nodes.replace("add: item.n, by: 1", "add: x, by: item.n"),
        policies,
    );
    let error = read.start(read.policy("p"), 1, 0).finish().unwrap_err();
    assert_eq!(error.message, "item 'plain' has no counter 'n'");

    // Too large, as for a variable.
    let collections = "  hand: { start: { card: 1 } }\n";
    let large = self::game(
        collections,
        &nodes.replace("by: 1 }]", "by: 1e308 }, { add: item.n, by: 1e308 }]"),
        policies,
    );
    let error = large.start(large.policy("p"), 1, 0).finish().unwrap_err();
    assert_eq!(error.message, "the result is too large to represent");
}

#[track_caller]
fn fails(items: &str, statuses: &str, nodes: &str, expected: &[(&str, &str)]) {
    let state = state("  hand: {}\n");
    let loaded = Small {
        state: &state,
        items,
        statuses,
        nodes,
        ..Small::default()
    }
    .load(&Registry::default());
    let errors: Vec<String> = loaded.errors().iter().map(ToString::to_string).collect();
    for (place, what) in expected {
        let found = errors
            .iter()
            .any(|e| e.starts_with(place) && e.contains(what));
        assert!(found, "no error '{place}… {what}' among {errors:#?}");
    }
    assert_eq!(errors.len(), expected.len(), "{errors:#?}");
}

#[test]
fn bad_counters_are_reported() {
    let end = "  a: { type: end }\n";
    fails(
        "a: { counters: { n: true, m: one, Big: 0 } }\n",
        "",
        end,
        &[
            ("items.yaml: a.counters.n", "expected a number"),
            ("items.yaml: a.counters.m", "expected a number"),
            ("items.yaml: a.counters.Big", "not a valid name"),
        ],
    );
    fails(
        "a: { counters: { cost: 0 } }\nb: { attrs: { cost: 1 } }\n",
        "",
        end,
        &[("items.yaml: a.counters.cost", "is an attribute too")],
    );
}

#[test]
fn bad_uses_of_counters_are_reported() {
    let items = "a:
  counters: { n: 0 }
b:
  attrs: { cost: 1 }
  modifiers:
    - event: tick
      if: \"item.n > 0\"
      do: [{ add: item.n, by: 1 }, { set: item.cost, to: 2 }, { add: item.zz, by: 1 }]
  abilities:
    play: { do: [{ set: item.n, to: \"item.n\" }] }
";
    let statuses = "s:
  modifiers: [{ event: tick, do: [{ add: item.n, by: 1 }] }]
  expires: { after: 1, event: tick }
";
    let nodes = "  a: { type: effect, do: [{ add: item.n, by: 1 }], next: b }
  b: { type: choice, pick: { from: hand }, do: [{ set: item.cost, to: 1 }, { add: item.zz, by: 1 }, { set: item.n, to: true }], next: c, pass: c }
  c: { type: end }
";
    let modifier = "items.yaml: b.modifiers[0]";
    let ability = "items.yaml: b.abilities.play.do[0]";
    let pick = "main.yaml: nodes.b.do";
    fails(
        items,
        statuses,
        nodes,
        &[
            (&format!("{modifier}.if"), "'b' has no counter 'n'"),
            (&format!("{modifier}.do[0].add"), "'b' has no counter 'n'"),
            (
                &format!("{modifier}.do[1].set"),
                "'cost' is an attribute, which cannot change",
            ),
            (
                &format!("{modifier}.do[2].add"),
                "no item has a counter 'zz'",
            ),
            (&format!("{ability}.set"), "'b' has no counter 'n'"),
            (&format!("{ability}.to"), "'b' has no counter 'n'"),
            (
                "statuses.yaml: s.modifiers[0].do[0].add",
                "there is no item here",
            ),
            ("main.yaml: nodes.a.do[0].add", "there is no item here"),
            (&format!("{pick}[0].set"), "'cost' is an attribute"),
            (&format!("{pick}[1].add"), "no item has a counter 'zz'"),
            (&format!("{pick}[2].to"), "needs a number"),
        ],
    );
}

#[test]
fn highest_and_lowest_read_counters() {
    let collections = "  owned: { start: { drum: 1, tally: 2, plain: 1 } }
  none: { start: { plain: 1 } }
";
    // Each `do` puts one result in `x`.
    for (source, expected) in [
        ("highest(owned, 'n')", 0.0),
        ("lowest(owned, 'hits')", 0.0),
        ("highest(none, 'n')", 0.0),
    ] {
        let set = format!("{{ set: x, to: \"{source}\" }}");
        let game = game(collections, &effects(&[&set]), "");
        assert_eq!(number(&game, &end(&game), "x"), expected, "{source}");
    }
    // Two tallies, one ticked while the other was away, and a drum.
    let collections = "  owned: { active: true, start: { tally: 1, drum: 1 } }
  bench: { start: { tally: 1, plain: 1 } }
";
    let join = "{ move: all, from: bench, to: owned }";
    for (source, expected) in [
        ("highest(owned, 'n')", 2.0),
        ("lowest(owned, 'n')", 1.0),
        ("sum(owned, 'n')", 3.0),
        ("highest(owned, 'hits')", 2.0),
    ] {
        let set = format!("{{ set: x, to: \"{source}\" }}");
        let game = game(collections, &effects(&[TICK, join, TICK, &set]), "");
        assert_eq!(number(&game, &end(&game), "x"), expected, "{source}");
    }
}

#[test]
fn move_all_with_an_if_reads_each_copys_counters() {
    let collections = "  owned: { active: true, start: { tally: 1 } }
  bench: { start: { tally: 1, plain: 1 } }
";
    let join = "{ move: all, from: bench, to: owned }";
    // The tally that has counted twice goes to the end.
    let back = "{ move: all, from: owned, to: owned, \
                if: \"tagged(item, 'counted') and item.n > 1\" }";
    let items = ITEMS.replace("tally:\n", "tally:\n  tags: [counted]\n");
    let nodes = effects(&[TICK, join, TICK, back]);
    let state = state(collections);
    let game = Small {
        state: &state,
        items: &items,
        nodes: &nodes,
        ..Small::default()
    }
    .build();
    let state = end(&game);
    assert_eq!(held(&game, &state, "owned"), ["tally", "plain", "tally"]);
    assert_eq!(counts(&game, &state, "owned"), [1.0, -1.0, 2.0]);
}
