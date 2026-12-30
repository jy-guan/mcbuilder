//! `draw` with `keep`: it adds to a collection and does not empty it.

mod common;

use std::num::NonZeroU64;

use mcbuilder_engine::Registry;
use mcbuilder_engine::runtime::{Model, Solution, What};

use crate::common::{Small, Tower, agrees, close, finish, held};

const ITEMS: &str = "a: { attrs: { w: 1 } }
b: { attrs: { w: 2 } }
c: { attrs: { w: 3 } }
";

const STATE: &str = "variables:
  x: { type: number, start: 0 }
collections:
  hand: { capacity: 3 }
";

/// Nodes `a`, `b` and so on, each with a draw of these entries into `hand`.
fn draws(entries: &[&str]) -> String {
    let names = ["a", "b", "c", "d"];
    let mut nodes: String = entries
        .iter()
        .enumerate()
        .map(|(i, entry)| {
            let (this, next) = (names[i], names[i + 1]);
            format!(
                "  {this}: {{ type: chance, draw: {{ from: items, into: hand, {entry} }}, next: {next} }}\n"
            )
        })
        .collect();
    nodes.push_str(&format!("  {}: {{ type: end }}\n", names[entries.len()]));
    nodes
}

fn model(entries: &[&str]) -> Model {
    let nodes = draws(entries);
    Small {
        state: STATE,
        items: ITEMS,
        nodes: &nodes,
        ..Small::default()
    }
    .build()
}

fn solve(model: &Model) -> Solution {
    let start = model.start(None, 0, 0).into_snapshot();
    model.solve(start, 10_000).unwrap()
}

/// What `hand` holds at the end of one run.
fn hand(model: &Model, run: u64) -> Vec<String> {
    let snapshot = finish(model, 1, run);
    let names = held(model, snapshot.state(), "hand");
    names.into_iter().map(str::to_string).collect()
}

/// The chance of an end with exactly these in `hand`, in order.
fn chance(model: &Model, solution: &Solution, items: &[&str]) -> f64 {
    solution.chance(|end| held(model, &end.state, "hand") == items)
}

#[test]
fn keeping_adds_and_not_keeping_empties() {
    let kept = model(&["count: 1", "count: 1, keep: true"]);
    let emptied = model(&["count: 1", "count: 1, keep: false"]);
    let absent = model(&["count: 1", "count: 1"]);
    for run in 0..50 {
        let two = hand(&kept, run);
        assert_eq!(two.len(), 2);
        // The same rolls are made whether or not the first item is kept.
        assert_eq!(hand(&emptied, run), two[1..]);
        assert_eq!(hand(&absent, run), two[1..]);
    }
}

#[test]
fn keep_is_worked_out_before_emptying() {
    // It is true for the second draw and false for the third, which therefore
    // empties the two held and draws one.
    let keep = "count: 1, keep: \"count(hand) < 2\"";
    let model = model(&[keep, keep, keep]);
    for run in 0..20 {
        assert_eq!(hand(&model, run).len(), 1);
    }
}

#[test]
fn a_draw_that_keeps_stops_when_full() {
    let model = model(&["count: 2", "count: 3, keep: true", "count: 1, keep: true"]);
    for run in 0..20 {
        assert_eq!(hand(&model, run).len(), 3);
    }
    let solution = solve(&model);
    close(
        solution.chance(|end| end.state.collections[0].len() == 3),
        1.0,
    );
    agrees(&model, None, &solution);
}

#[test]
fn excluding_what_is_drawn_into_prevents_repeats() {
    let one = "count: 1, weight: \"item.w\"";
    let repeats = model(&[one, &format!("{one}, keep: true")]);
    let solution = solve(&repeats);
    // Each of a, b and c is drawn twice with chance (w / 6) squared.
    for (name, expected) in [("a", 1.0), ("b", 4.0), ("c", 9.0)] {
        close(chance(&repeats, &solution, &[name, name]), expected / 36.0);
    }
    close(chance(&repeats, &solution, &["a", "c"]), 3.0 / 36.0);
    agrees(&repeats, None, &solution);

    let without = model(&[one, &format!("{one}, keep: true, exclude: [hand]")]);
    let solution = solve(&without);
    close(chance(&without, &solution, &["a", "a"]), 0.0);
    close(chance(&without, &solution, &["c", "c"]), 0.0);
    agrees(&without, None, &solution);
}

#[test]
fn a_kept_item_stays_while_every_order_of_more_is_followed() {
    let weight = "weight: \"item.w\", exclude: [hand]";
    let model = model(&[
        &format!("count: 1, {weight}"),
        &format!("count: 2, keep: true, {weight}"),
    ]);
    let solution = solve(&model);
    // a first (1/6), then b (2/5) and c, or c (3/5) and b.
    close(
        chance(&model, &solution, &["a", "b", "c"]),
        1.0 / 6.0 * 2.0 / 5.0,
    );
    close(
        chance(&model, &solution, &["a", "c", "b"]),
        1.0 / 6.0 * 3.0 / 5.0,
    );
    // c first (3/6), then a (1/3) and b.
    close(chance(&model, &solution, &["c", "a", "b"]), 3.0 / 6.0 / 3.0);
    assert_eq!(solution.ends.len(), 6);
    agrees(&model, None, &solution);
}

#[test]
fn a_trace_shows_only_what_was_newly_drawn() {
    let model = model(&["count: 1", "count: 2, keep: true", "count: 1, keep: true"]);
    let trace = model.trace(None, 1, 0, NonZeroU64::MIN);
    let drawn: Vec<(usize, Vec<String>)> = trace
        .steps
        .iter()
        .flat_map(|step| &step.events)
        .filter_map(|entry| match &entry.what {
            What::Draw { kept, items, .. } => Some((*kept, items.clone())),
            _ => None,
        })
        .collect();
    let all = hand(&model, 0);
    assert_eq!(
        drawn,
        [
            (0, all[..1].to_vec()),
            (1, all[1..].to_vec()),
            (all.len(), Vec::new())
        ]
    );
}

#[test]
fn a_bad_keep_is_reported_with_its_file_and_field() {
    let file = "graphs/shop.yaml";
    let at = "graphs/shop.yaml: nodes.stock.draw.keep";
    for (value, message) in [
        ("1", "expected true, false or a formula"),
        ("\"gold\"", "needs true or false"),
        ("\"item.cost > 0\"", "no item here"),
        ("\"nope\"", "nope"),
    ] {
        let tower = Tower::new().edit(file, "count: 2", &format!("count: 2\n      keep: {value}"));
        tower.fails(&[(at, message)]);
    }
}

#[test]
fn a_formula_keep_loads() {
    let nodes = draws(&["count: 1, keep: \"x > 0\""]);
    let small = Small {
        state: STATE,
        items: ITEMS,
        nodes: &nodes,
        ..Small::default()
    };
    assert_eq!(small.load(&Registry::default()).errors(), []);
}
