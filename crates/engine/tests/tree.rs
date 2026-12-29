//! [`Game::tree`]: the paths that runs take.

mod common;

use std::num::{NonZeroU64, NonZeroUsize};

use mcbuilder_engine::Registry;
use mcbuilder_engine::model::Scalar;
use mcbuilder_engine::module::{EffectCall, Input, Module, Use};
use mcbuilder_engine::report::{Chance, Opened, Spread, Tree, TreeError, TreeSettings, TreeStep};
use mcbuilder_engine::runtime::{Game, PolicyId};

use crate::common::{Small, X, all_policies, build, ends_add_up, example, leaves, nested, tree};

fn built(name: &str) -> Game {
    build(&example(name).into_project().unwrap())
}

fn path(text: &str) -> Vec<TreeStep> {
    TreeStep::parse_path(text).unwrap()
}

fn text(path: &[TreeStep]) -> String {
    TreeStep::path_text(path)
}

fn open(tree: &Tree, at: &str) -> Opened {
    tree.open(&path(at), |_| {}).unwrap()
}

/// The chain of each child.
fn chains(node: &Opened) -> Vec<String> {
    node.children.iter().map(|c| text(&c.chain)).collect()
}

#[test]
fn the_ends_of_every_example_add_up_to_those_of_a_report() {
    for name in ["coinflip", "tower", "shop", "target"] {
        ends_add_up(&built(name), 3000, &[]);
    }
    ends_add_up(&built("deck"), 400, &[]);
}

#[test]
fn the_ends_add_up_with_graphs_unfolded() {
    ends_add_up(&built("tower"), 200, &["shop"]);
    ends_add_up(&built("tower"), 100, &["shop", "fight"]);
    ends_add_up(&built("deck"), 40, &["fight"]);
}

/// The steps of a fight of Tower that do not end it at floor 1: its first swing
/// misses or hits, and there is another.
const ON: [(&str, f64); 2] = [("miss", 0.3), ("hit", 0.5)];

/// For each chance that the weights give at depths 1 to 3, how often the 95%
/// interval of its estimate holds it, over `seeds` trees of 2,000 runs.
fn coverage(seeds: u64) -> f64 {
    let game = built("tower");
    let swing = |way: &str| format!("fight.swing: {way} > fight.result: swing");
    // The paths opened, and the chance of getting to each.
    let mut nodes = vec![(String::new(), 1.0)];
    nodes.extend(ON.map(|(way, chance)| (swing(way), chance)));
    let (first, second) = (ON[0], ON[1]);
    nodes.push((
        format!("{} > {}", swing(first.0), swing(second.0)),
        first.1 * second.1,
    ));
    let (mut held, mut all) = (0u64, 0u64);
    for seed in 0..seeds {
        let settings = TreeSettings {
            seed,
            runs: NonZeroU64::new(2000).unwrap(),
            unfold: vec!["fight".to_string()],
            threads: NonZeroUsize::new(4).unwrap(),
            ..TreeSettings::new(vec![game.policy("random")])
        };
        let tree = game.tree(settings, |_| {}).unwrap();
        for (at, here) in &nodes {
            let node = open(&tree, at);
            for (way, chance) in [("miss", 0.3), ("hit", 0.5), ("crit", 0.2)] {
                let step = format!("fight.swing: {way}");
                let child = node
                    .children
                    .iter()
                    .find(|c| c.chain[0].to_string() == step);
                let numbers = &child.expect("a likely step").policies[0];
                let holds = |found: &Chance, exact: f64| found.low <= exact && exact <= found.high;
                held += u64::from(holds(&numbers.step.expect("runs"), chance));
                held += u64::from(holds(&numbers.here, here * chance));
                all += 2;
            }
        }
    }
    held as f64 / all as f64
}

#[test]
fn intervals_hold_the_exact_chances_about_as_often_as_they_should() {
    let found = coverage(60);
    assert!((0.93..=0.97).contains(&found), "{found}");
}

/// Run with `cargo test --release -p mcbuilder-engine --test tree -- --ignored`.
#[test]
#[ignore = "1,000 seeds take long without optimization"]
fn intervals_hold_the_exact_chances_over_a_thousand_seeds() {
    let found = coverage(1000);
    println!("held {:.3}%", found * 100.0);
    assert!((0.935..=0.965).contains(&found), "{found}");
}

#[test]
fn each_policy_has_the_numbers_of_its_own_tree() {
    for (name, unfold) in [("tower", &[][..]), ("shop", &[]), ("tower", &["shop"])] {
        let game = built(name);
        let merged = tree(&game, 500, unfold);
        for (index, policy) in all_policies(&game).into_iter().enumerate() {
            let settings = TreeSettings {
                runs: NonZeroU64::new(500).unwrap(),
                unfold: unfold.iter().map(ToString::to_string).collect(),
                ..TreeSettings::new(vec![policy])
            };
            let alone = game.tree(settings, |_| {}).unwrap();
            same_numbers(&merged, &alone, index);
        }
    }
}

/// Compares policy `index` of `merged` with the only one of `alone`, at every
/// node to depth 3 of each tree.
fn same_numbers(merged: &Tree, alone: &Tree, index: usize) {
    let compare = |at: &[TreeStep]| {
        let (all, one) = (
            merged.open(at, |_| {}).unwrap(),
            alone.open(at, |_| {}).unwrap(),
        );
        // At the start, each tree has gone as far as its own runs go together.
        if at.is_empty() {
            assert_eq!(all.policies[index].follows, one.policies[0].follows);
        } else {
            assert_eq!(all.policies[index], one.policies[0], "{}", text(at));
        }
    };
    for (from, other) in [(alone, 0), (merged, index)] {
        let mut open = vec![(Vec::new(), 0)];
        while let Some((at, depth)) = open.pop() {
            compare(&at);
            let node = from.open(&at, |_| {}).unwrap();
            let start = [&node.path[..], &node.chain].concat();
            for child in node.children {
                let path = [&start[..], &child.chain].concat();
                if child.policies[other].here.runs == 0 {
                    continue;
                }
                if depth < 3 {
                    open.push((path, depth + 1));
                }
            }
        }
    }
}

#[test]
fn threads_and_the_memory_for_snapshots_change_nothing() {
    let game = built("tower");
    let build = |threads: usize, memory: usize| {
        let settings = TreeSettings {
            runs: NonZeroU64::new(600).unwrap(),
            threads: NonZeroUsize::new(threads).unwrap(),
            memory,
            unfold: vec!["shop".to_string()],
            ..TreeSettings::new(all_policies(&game))
        };
        game.tree(settings, |_| {}).unwrap()
    };
    let plain = build(1, 256 << 20);
    // Room for a node or two, so that nodes are dropped.
    for other in [build(4, 256 << 20), build(4, 0), build(2, 500_000)] {
        let mut open = vec![(Vec::new(), 0)];
        while let Some((at, depth)) = open.pop() {
            let node = plain.open(&at, |_| {}).unwrap();
            assert_eq!(other.open(&at, |_| {}).unwrap(), node, "{}", text(&at));
            // Again, from what is kept now.
            assert_eq!(plain.open(&at, |_| {}).unwrap(), node);
            let start = [&node.path[..], &node.chain].concat();
            for child in node.children.iter().filter(|c| c.shown && !c.leaf) {
                if depth < 3 {
                    open.push(([&start[..], &child.chain].concat(), depth + 1));
                }
            }
        }
    }
}

/// A module effect that sets `x` to a random number.
struct Roll;

impl Module for Roll {
    fn inputs(&self) -> Vec<Input> {
        Vec::new()
    }

    fn uses(&self) -> Vec<Use> {
        vec![Use::Effects]
    }

    fn effects(&self, call: &mut EffectCall) -> Result<(), String> {
        let number = call.random();
        call.set("x", Scalar::Number(number));
        Ok(())
    }
}

/// Every full path of a game without policies.
fn paths(game: &Game) -> Vec<String> {
    let tree = tree(game, 200, &[]);
    let mut paths: Vec<String> = leaves(&tree).iter().map(|leaf| text(&leaf.0)).collect();
    paths.sort();
    paths
}

#[test]
fn a_draw_is_the_set_of_its_items_in_the_order_of_their_names() {
    let small = Small {
        state: "collections:\n  hand: {}\n  none: {}\n",
        items: "zed: {}\nant: {}\nmid: {}\n",
        nodes: "  a: { type: chance, draw: { from: items, count: 3, into: hand }, next: b }
  b: { type: chance, draw: { from: none, count: 1, into: hand }, next: c }
  c: { type: end }
",
        ..Small::default()
    };
    let game = small.build();
    assert_eq!(
        paths(&game),
        ["main.a: ant, mid, zed > main.b: nothing > main.c: end"]
    );
    let tree = tree(&game, 10, &[]);
    // Names may be written in any order.
    let node = open(&tree, "main.a: zed, ant, mid");
    assert_eq!(text(&node.path), "main.a: ant, mid, zed");
    assert_eq!(chains(&node), ["main.b: nothing > main.c: end"]);
}

#[test]
fn checks_picks_and_ends_are_named_and_effects_are_not_steps() {
    let mut registry = Registry::default();
    registry.register_module("roll", Roll);
    let small = Small {
        state: "variables:\n  x: { type: number, start: 0 }\ncollections:\n  hand: {}\n",
        items: "apple: {}\n",
        policies: "w: { type: random }\n",
        nodes: "  a: { type: effect, do: [{ module: roll }], next: b }
  b:
    type: check
    cases:
      - { if: \"x < 0.25\", next: low }
      - { if: \"x < 0.5\", next: low }
    else: high
  low: { type: chance, draw: { from: items, count: 1, into: hand }, next: take }
  take: { type: choice, pick: { from: hand }, do: [{ add: x, by: 1 }], next: one, pass: one }
  one: { type: chance, outcomes: { only: { weight: 1, next: same } } }
  same: { type: check, cases: [{ if: \"x > 0\", next: won }], else: won }
  won: { type: end, outcome: win }
  high: { type: end }
",
        ..Small::default()
    };
    let game = small.build_with(&registry);
    assert_eq!(
        paths(&game),
        [
            "main.b: high > main.high: end",
            "main.b: low > main.low: apple > main.take: apple > main.won: win",
            "main.b: low > main.low: apple > main.take: pass > main.won: win",
        ]
    );
    let tree = tree(&game, 200, &[]);
    let state = open(&tree, "main.b: low").policies[0]
        .state
        .clone()
        .unwrap();
    // As each run reaches `low`, before it draws.
    assert!(
        matches!(state.variables[0].spread, Spread::Numbers { min, max, .. }
        if min >= 0.0 && max < 0.5)
    );
    assert!(state.collections[0].items.is_empty());
    let state = open(&tree, "main.b: low > main.low: apple");
    let state = state.policies[0].state.clone().unwrap();
    assert_eq!(state.collections[0].items[0].item, "apple");
    assert_eq!(state.collections[0].items[0].share, 1.0);
}

#[test]
fn a_folded_call_is_one_step_and_an_unfolded_one_shows_its_own() {
    let game = build(&nested());
    assert_eq!(
        paths(&game),
        ["main.a: even > main.c: even", "main.a: odd > main.b: odd"]
    );
    let unfolded = tree(&game, 200, &["count"]);
    let inside = |way: &str| {
        let checks = "count.enough: again > ".repeat(4);
        format!("{checks}count.enough: last > count.pick: {way} > main.")
    };
    let mut found: Vec<String> = leaves(&unfolded).iter().map(|l| text(&l.0)).collect();
    found.sort();
    assert_eq!(
        found,
        [
            format!("{}c: even", inside("even")),
            format!("{}b: odd", inside("odd")),
        ]
    );
    // Every run begins alike, which the root's chain says.
    let root = open(&unfolded, "");
    assert_eq!(root.chain.len(), 5);
    assert_eq!(root.children.len(), 2);
}

/// Ten outcomes, each as likely, then an end.
fn ten() -> Game {
    let outcomes: Vec<String> = (0..10)
        .map(|i| format!("o{i}: {{ weight: 1, next: z }}"))
        .collect();
    let nodes = format!(
        "  a: {{ type: chance, outcomes: {{ {} }} }}\n  z: {{ type: end }}\n",
        outcomes.join(", ")
    );
    common::game(X, &nodes)
}

fn shown(game: &Game, cover: f64, most: usize) -> (usize, Opened) {
    let settings = TreeSettings {
        cover,
        most,
        runs: NonZeroU64::new(1000).unwrap(),
        ..TreeSettings::new(vec![None])
    };
    let tree = game.tree(settings, |_| {}).unwrap();
    let node = tree.open(&[], |_| {}).unwrap();
    let shown = node.children.iter().take_while(|c| c.shown).count();
    assert_eq!(node.children.iter().filter(|c| c.shown).count(), shown);
    assert_eq!(node.others.children, node.children.len() - shown);
    (shown, node)
}

#[test]
fn the_likeliest_children_are_shown_and_the_rest_counted() {
    let game = ten();
    let (at_most, node) = shown(&game, 0.9, 8);
    assert_eq!((at_most, node.children.len()), (8, 10));
    let hidden: u64 = node.children[8..]
        .iter()
        .map(|c| c.policies[0].here.runs)
        .sum();
    assert_eq!(node.others.policies[0].runs, hidden);
    assert_eq!(node.others.policies[0].share, Some(hidden as f64 / 1000.0));
    let shares: Vec<u64> = node
        .children
        .iter()
        .map(|c| c.policies[0].here.runs)
        .collect();
    assert!(shares.is_sorted_by(|a, b| a >= b));

    // Until they hold half, for which fewer are enough.
    let (half, node) = shown(&game, 0.5, 10);
    let held: u64 = node.children[..half]
        .iter()
        .map(|c| c.policies[0].here.runs)
        .sum();
    assert!(held >= 500 && held - node.children[half - 1].policies[0].here.runs < 500);
    // At least one, whatever the threshold.
    assert_eq!(shown(&game, 0.0, 8).0, 1);
    assert_eq!(shown(&game, 0.9, 0).0, 1);
    assert_eq!(shown(&game, 1.0, 10).0, 10);
    // Never "1 other": a lone child left over is shown instead.
    let (all, node) = shown(&game, 0.9, 9);
    assert_eq!((all, node.others.children), (10, 0));
}

#[test]
fn ties_go_by_name_and_a_policy_may_take_none() {
    let small = Small {
        policies: "p: { type: weighted, scores: { main.a: { zeta: \"1\", alpha: \"0\" } } }
q: { type: weighted, scores: { main.a: { zeta: \"0\", alpha: \"1\" } } }
",
        nodes: "  a: { type: choice, options: { zeta: { next: z }, alpha: { next: y } } }
  z: { type: chance, outcomes: { l: { weight: 1, next: e }, r: { weight: 1, next: e } } }
  y: { type: end }
  e: { type: end }
",
        ..Small::default()
    };
    let game = small.build();
    let tree = tree(&game, 100, &[]);
    let root = open(&tree, "");
    assert_eq!(
        chains(&root),
        ["main.a: alpha > main.y: end", "main.a: zeta"]
    );
    assert!(root.children[0].leaf && !root.children[1].leaf);
    // Each policy's share of its own child is all of it.
    assert_eq!(root.children[0].policies[0].step.unwrap().runs, 0);
    assert_eq!(root.children[0].policies[1].step.unwrap().runs, 100);
    let node = open(&tree, "main.a: zeta");
    assert_eq!(node.policies[1].here.runs, 0);
    assert!(node.policies[1].follows.is_none() && node.policies[1].state.is_none());
    assert!(node.children.iter().all(|c| c.policies[1].step.is_none()));
    assert_eq!(node.others.policies[1].share, None);
    // A leaf has no children.
    let leaf = open(&tree, "main.a: alpha > main.y: end");
    assert!(leaf.children.is_empty());
    assert_eq!(leaf.policies[1].here.runs, 100);
}

#[test]
fn a_path_that_cannot_be_opened_says_why() {
    let game = built("tower");
    let tree = tree(&game, 100, &[]);
    let fail = |at: &str| tree.open(&path(at), |_| {}).unwrap_err();
    assert_eq!(
        fail("climb.nowhere: x").to_string(),
        "no node called 'climb.nowhere'"
    );
    let taken = "climb.fight: cleared > climb.at_top: between";
    for wrong in [
        "climb.between: swim",
        "climb.fight: failed > climb.lose: loss",
    ] {
        let error = fail(&format!("{taken} > {wrong}"));
        assert_eq!(error, TreeError::Untaken { taken: path(taken) });
        assert!(error.to_string().ends_with(taken), "{error}");
    }
    // And again, now that a node on the way is kept.
    open(&tree, taken);
    assert_eq!(
        fail(&format!("{taken} > climb.between: swim")),
        TreeError::Untaken { taken: path(taken) }
    );
    assert_eq!(
        fail("climb.at_top: win"),
        TreeError::Untaken { taken: Vec::new() }
    );
    assert!(TreeStep::parse_path("climb.fight").is_err());

    let settings = TreeSettings {
        unfold: vec!["cellar".to_string()],
        ..TreeSettings::new(all_policies(&game))
    };
    let error = game.tree(settings, |_| {}).err().unwrap();
    assert_eq!(
        error.to_string(),
        "no graph called 'cellar'; the project has: climb, fight, shop"
    );
}

#[test]
fn a_failed_run_gives_no_tree() {
    let nodes =
        "  a: { type: chance, outcomes: { l: { weight: 1, next: b }, r: { weight: 1, next: c } } }
  b: { type: effect, do: [{ set: x, to: \"1 / x\" }], next: c }
  c: { type: end }
";
    let game = common::game(X, nodes);
    let settings = TreeSettings::new(vec![None::<PolicyId>]);
    let error = game.tree(settings, |_| {}).err().unwrap();
    let report = game.report(&common::plan(None, 1, 10_000, 1), |_| {});
    let TreeError::Run(error) = error else {
        panic!("{error}");
    };
    assert_eq!(error.error, report.unwrap_err());
}
