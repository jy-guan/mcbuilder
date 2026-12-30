//! [`Model::tree`]: the paths that runs take.

mod common;

use std::num::{NonZeroU64, NonZeroUsize};
use std::sync::Arc;

use mcbuilder_engine::module::{EffectCall, Input, Module, Use};
use mcbuilder_engine::project::Scalar;
use mcbuilder_engine::report::{
    Chance, Difference, ExactBasis, Opened, Spread, Tree, TreeError, TreeSettings, TreeStep,
};
use mcbuilder_engine::runtime::{Model, PolicyId};
use mcbuilder_engine::{Registry, load};

use crate::common::{
    Small, X, all_policies, build, close, ends_add_up, example, leaves, nested, tree,
};

fn built(name: &str) -> Arc<Model> {
    Arc::new(build(&example(name).into_project().unwrap()))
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

/// For each chance that the weights give at depths 1 to 3, over `seeds` trees of 2,000 runs. The
/// result is how often the 95% interval of its estimate holds it.
fn coverage(seeds: u64) -> f64 {
    let model = built("tower");
    let swing = |way: &str| format!("fight.swing: {way} > fight.result: swing");
    // The opened paths, and the chance of arrival at each.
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
            // The exact numbers are not looked at.
            states: 1000,
            ..TreeSettings::new(vec![model.policy("random")])
        };
        let tree = model.tree(settings, |_| {}).unwrap();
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
        let model = built(name);
        let merged = tree(&model, 500, unfold);
        for (index, policy) in all_policies(&model).into_iter().enumerate() {
            let settings = TreeSettings {
                runs: NonZeroU64::new(500).unwrap(),
                unfold: unfold.iter().map(ToString::to_string).collect(),
                // As the merged one has.
                states: 1000,
                ..TreeSettings::new(vec![policy])
            };
            let alone = model.tree(settings, |_| {}).unwrap();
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
    let model = built("tower");
    let build = |threads: usize, memory: usize| {
        let settings = TreeSettings {
            runs: NonZeroU64::new(600).unwrap(),
            threads: NonZeroUsize::new(threads).unwrap(),
            memory,
            unfold: vec!["shop".to_string()],
            ..TreeSettings::new(all_policies(&model))
        };
        model.tree(settings, |_| {}).unwrap()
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

/// Every full path of a model without policies.
fn paths(model: &Arc<Model>) -> Vec<String> {
    let tree = tree(model, 200, &[]);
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
    let model = Arc::new(small.build());
    assert_eq!(
        paths(&model),
        ["main.a: ant, mid, zed > main.b: nothing > main.c: end"]
    );
    let tree = tree(&model, 10, &[]);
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
    let model = Arc::new(small.build_with(&registry));
    assert_eq!(
        paths(&model),
        [
            "main.b: high > main.high: end",
            "main.b: low > main.low: apple > main.take: apple > main.won: win",
            "main.b: low > main.low: apple > main.take: pass > main.won: win",
        ]
    );
    let tree = tree(&model, 200, &[]);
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
    let model = Arc::new(build(&nested()));
    assert_eq!(
        paths(&model),
        ["main.a: even > main.c: even", "main.a: odd > main.b: odd"]
    );
    let unfolded = tree(&model, 200, &["count"]);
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
fn ten() -> Arc<Model> {
    let outcomes: Vec<String> = (0..10)
        .map(|i| format!("o{i}: {{ weight: 1, next: z }}"))
        .collect();
    let nodes = format!(
        "  a: {{ type: chance, outcomes: {{ {} }} }}\n  z: {{ type: end }}\n",
        outcomes.join(", ")
    );
    Arc::new(common::model(X, &nodes))
}

fn shown(model: &Arc<Model>, cover: f64, most: usize) -> (usize, Opened) {
    let settings = TreeSettings {
        cover,
        most,
        runs: NonZeroU64::new(1000).unwrap(),
        ..TreeSettings::new(vec![None])
    };
    let tree = model.tree(settings, |_| {}).unwrap();
    let node = tree.open(&[], |_| {}).unwrap();
    let shown = node.children.iter().take_while(|c| c.shown).count();
    assert_eq!(node.children.iter().filter(|c| c.shown).count(), shown);
    assert_eq!(node.others.children, node.children.len() - shown);
    (shown, node)
}

#[test]
fn the_likeliest_children_are_shown_and_the_rest_counted() {
    let model = ten();
    let (at_most, node) = shown(&model, 0.9, 8);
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
    let (half, node) = shown(&model, 0.5, 10);
    let held: u64 = node.children[..half]
        .iter()
        .map(|c| c.policies[0].here.runs)
        .sum();
    assert!(held >= 500 && held - node.children[half - 1].policies[0].here.runs < 500);
    // At least one, whatever the threshold.
    assert_eq!(shown(&model, 0.0, 8).0, 1);
    assert_eq!(shown(&model, 0.9, 0).0, 1);
    assert_eq!(shown(&model, 1.0, 10).0, 10);
    // Never "1 other": a lone child left over is shown instead.
    let (all, node) = shown(&model, 0.9, 9);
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
    let model = Arc::new(small.build());
    let tree = tree(&model, 100, &[]);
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
    let model = built("tower");
    let tree = tree(&model, 100, &[]);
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
        ..TreeSettings::new(all_policies(&model))
    };
    let error = model.tree(settings, |_| {}).err().unwrap();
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
    let model = Arc::new(common::model(X, nodes));
    let settings = TreeSettings::new(vec![None::<PolicyId>]);
    let error = model.tree(settings, |_| {}).err().unwrap();
    let report = model.report(&common::plan(None, 1, 10_000, 1), |_| {});
    let TreeError::Run(error) = error else {
        panic!("{error}");
    };
    assert_eq!(error.error, report.unwrap_err());
}

#[test]
fn a_folded_call_says_which_graph_it_would_unfold() {
    let model = built("tower");
    // All but the start graph, which is never folded.
    assert_eq!(model.unfoldable(), ["fight", "shop"]);
    let tree = tree(&model, 100, &[]);
    let root = open(&tree, "");
    for child in &root.children {
        for step in &child.chain {
            let graph = (step.node == "climb.fight").then_some("fight");
            assert_eq!(step.graph.as_deref(), graph, "{step}");
        }
    }
    assert!(root.children.iter().any(|c| c.chain[0].graph.is_some()));
    // Paths are matched by node and way alone.
    let written = path("climb.fight: cleared");
    assert_eq!(written[0].graph, None);
    let asked = open(&tree, "climb.fight: cleared");
    assert_eq!(asked.path, written);
    assert_eq!(asked.path[0].graph.as_deref(), Some("fight"));
}

/// After `l`, `sure` goes up and `either` goes either way. Up wins with `x` 2, down loses with 1.
/// After `r`, neither has a say, and `x` stays 0.
fn gapped(signals: &str) -> Arc<Model> {
    let main = format!(
        "version: 1\nstart: main\n{signals}include: {{ state: state.yaml, graphs: main.yaml, \
         policies: policies.yaml, metrics: metrics.yaml }}\n"
    );
    let nodes =
        "  a: { type: chance, outcomes: { l: { weight: 1, next: b }, r: { weight: 1, next: c } } }
  b:
    type: choice
    options:
      up: { next: won, do: [{ set: x, to: 2 }] }
      down: { next: lost, do: [{ set: x, to: 1 }] }
  c: { type: chance, outcomes: { hit: { weight: 1, next: won }, miss: { weight: 3, next: lost } } }
  won: { type: end, outcome: win }
  lost: { type: end, outcome: loss }
";
    let loaded = load(&Registry::default(), |file| {
        Ok(match file {
            "project.yaml" => main.clone(),
            "state.yaml" => format!("variables:\n{X}"),
            "policies.yaml" => {
                "sure: { type: weighted, scores: { main.b: { up: \"1\", down: \"0\" } } }
either: { type: random }
"
                .to_string()
            }
            "metrics.yaml" => "done: { value: \"x\", at: run_end }\n".to_string(),
            _ => common::main_graph(nodes),
        })
    });
    Arc::new(build(&loaded.into_project().unwrap()))
}

/// The 95% interval of a share, as Wilson gives it.
fn wilson(share: f64, of: f64) -> (f64, f64) {
    let z = 1.959963984540054_f64;
    let scale = 1.0 + z * z / of;
    let centre = (share + z * z / (2.0 * of)) / scale;
    let half = z * (share * (1.0 - share) / of + z * z / (4.0 * of * of)).sqrt() / scale;
    let low = if share == 0.0 { 0.0 } else { centre - half };
    let high = if share == 1.0 { 1.0 } else { centre + half };
    (low, high)
}

/// Compares a gap in shares with the interval of Newcombe, calculated here. It is the runs `a` of
/// `of_a` less the runs `b` of `of_b`, alike by `phi`.
#[track_caller]
fn newcombe_of(found: Option<Difference>, (a, of_a): (u64, u64), (b, of_b): (u64, u64), phi: f64) {
    let (p1, p2) = (a as f64 / of_a as f64, b as f64 / of_b as f64);
    let ((l1, u1), (l2, u2)) = (wilson(p1, of_a as f64), wilson(p2, of_b as f64));
    let root = |x: f64, y: f64| (x * x - 2.0 * phi * x * y + y * y).max(0.0).sqrt();
    let found = found.expect("a gap");
    close(found.difference, p1 - p2);
    close(
        found.low.unwrap(),
        (p1 - p2 - root(p1 - l1, u2 - p2)).max(-1.0),
    );
    close(
        found.high.unwrap(),
        (p1 - p2 + root(u1 - p1, p2 - l2)).min(1.0),
    );
}

/// The mean of values given as how many runs have each, and the variance of
/// that estimate.
fn estimate(values: &[(f64, u64)]) -> (f64, f64) {
    let n: u64 = values.iter().map(|v| v.1).sum();
    let mean = values.iter().map(|&(v, k)| v * k as f64).sum::<f64>() / n as f64;
    let squares: f64 = values
        .iter()
        .map(|&(v, k)| (v - mean) * (v - mean) * k as f64)
        .sum();
    (mean, squares / (n - 1) as f64 / n as f64)
}

/// The same for the gap in `progress`, from each side's mean and variance.
#[track_caller]
fn means_of(found: Option<Difference>, (m1, v1): (f64, f64), (m2, v2): (f64, f64)) {
    let half = 1.959963984540054 * (v1 + v2).sqrt();
    let found = found.expect("a gap");
    close(found.difference, m1 - m2);
    close(found.low.unwrap(), m1 - m2 - half);
    close(found.high.unwrap(), m1 - m2 + half);
}

#[test]
fn gaps_are_those_worked_out_by_hand() {
    let model = gapped("signals: { win: win, progress: done }\n");
    let (sure, either) = (model.policy("sure"), model.policy("either"));
    let settings = TreeSettings {
        runs: NonZeroU64::new(1000).unwrap(),
        ..TreeSettings::new(vec![either, sure])
    };
    let tree = model.tree(settings, |_| {}).unwrap();
    assert_eq!(tree.info().progress.as_deref(), Some("done"));
    let n = 1000;
    let runs = |at: &str, policy: usize| open(&tree, at).policies[policy].here.runs;
    // Both take the same way out of `a`.
    let l = runs("main.a: l", 0);
    assert_eq!(l, runs("main.a: l", 1));
    let hit = runs("main.a: r > main.c: hit > main.won: win", 0);
    let up = runs("main.a: l > main.b: up > main.won: win", 0);
    assert!(0 < up && up < l && l < n && hit > 0);
    let r = n - l;
    let x = [
        [(2.0, up), (1.0, l - up), (0.0, r)],
        [(2.0, l), (1.0, 0), (0.0, r)],
    ];

    let root = open(&tree, "");
    let [gap] = &root.gaps[..] else {
        panic!("{:?}", root.gaps);
    };
    // The second less the first.
    assert_eq!(gap.policy.as_deref(), Some("sure"));
    assert_eq!(gap.other.as_deref(), Some("either"));
    let nothing = Difference {
        difference: 0.0,
        low: Some(0.0),
        high: Some(0.0),
    };
    assert_eq!(gap.here, Some(nothing.clone()));
    newcombe_of(gap.win.clone(), (l + hit, n), (up + hit, n), 0.0);
    means_of(gap.progress.clone(), estimate(&x[1]), estimate(&x[0]));

    // Where `either` gets to is part of where `sure` does.
    let gap = open(&tree, "main.a: l > main.b: up > main.won: win").gaps;
    let (a, b) = (l as f64, up as f64);
    let whole = n as f64;
    let phi = (b * whole - a * b) / (a * (whole - a) * b * (whole - b)).sqrt();
    assert!(phi > 0.0 && phi < 1.0);
    newcombe_of(gap[0].here.clone(), (l, n), (up, n), phi);
    newcombe_of(gap[0].win.clone(), (l, l), (up, up), 0.0);
    assert_eq!(gap[0].progress, Some(nothing));

    // Only `either` goes down, so there is nothing to say of what follows.
    let down = open(&tree, "main.a: l > main.b: down > main.lost: loss").gaps;
    newcombe_of(down[0].here.clone(), (0, n), (l - up, n), 0.0);
    assert_eq!((&down[0].win, &down[0].progress), (&None, &None));
}

#[test]
fn gaps_are_empty_where_there_is_nothing_to_compare() {
    let model = gapped("signals: { win: win, progress: done }\n");
    let either = model.policy("either");
    let build = |model: &Arc<Model>, policies, runs| {
        let settings = TreeSettings {
            runs: NonZeroU64::new(runs).unwrap(),
            ..TreeSettings::new(policies)
        };
        model.tree(settings, |_| {}).unwrap()
    };
    // The same player twice.
    let tree = build(&model, vec![either, either], 500);
    for at in [
        "",
        "main.a: l",
        "main.a: l > main.b: up > main.won: win",
        "main.a: r",
    ] {
        let gap = &open(&tree, at).gaps[0];
        let here = gap.here.as_ref().unwrap();
        assert_eq!(
            (here.difference, here.low, here.high),
            (0.0, Some(0.0), Some(0.0))
        );
        assert_eq!(gap.win.as_ref().unwrap().difference, 0.0);
        assert_eq!(gap.progress.as_ref().unwrap().difference, 0.0);
    }
    // One player has nobody to differ from.
    assert!(open(&build(&model, vec![either], 100), "").gaps.is_empty());
    // One run says nothing of the spread of a mean.
    let gap = open(&build(&model, vec![either, either], 1), "")
        .gaps
        .remove(0);
    let progress = gap.progress.unwrap();
    assert_eq!((progress.low, progress.high), (None, None));

    let model = gapped("");
    let both = vec![model.policy("either"), model.policy("sure")];
    let gap = open(&build(&model, both, 100), "").gaps.remove(0);
    assert!(gap.here.is_some());
    assert_eq!((gap.win, gap.progress), (None, None));
}

#[test]
fn a_node_where_the_runs_share_a_state_after_dice_is_exact_from_there() {
    let mut registry = Registry::default();
    registry.register_module("roll", Roll);
    // The dice decide `x`, which is then lost, so that every run stands in one state.
    let small = Small {
        nodes: "  a: { type: effect, do: [{ module: roll }, { set: x, to: 0 }], next: b }
  b:
    type: chance
    outcomes: { once: { weight: 1, next: c }, twice: { weight: 3, next: c } }
  c:
    type: chance
    outcomes:
      won: { weight: 1, next: d, do: [{ add: x, by: 1 }] }
      lost: { weight: 4, next: e }
  d: { type: end, outcome: win }
  e: { type: end, outcome: loss }
",
        ..Small::default()
    };
    let model = Arc::new(small.build_with(&registry));
    let tree = tree(&model, 1000, &[]);
    let root = open(&tree, "");
    let exact = &root.policies[0].exact;
    let ExactBasis::Shared {
        at,
        why,
        runs,
        states,
    } = &exact.basis
    else {
        panic!("{:?}", exact.basis);
    };
    assert_eq!((at.len(), *runs, *states), (0, 1000, 1));
    assert!(why.contains("roll"), "{why}");
    assert_eq!(exact.here, None);
    let shares: Vec<f64> = root
        .children
        .iter()
        .map(|c| c.policies[0].exact.unwrap().step)
        .collect();
    assert_eq!(shares, [0.75, 0.25]);
    assert!(
        root.children
            .iter()
            .all(|c| c.policies[0].exact.unwrap().here.is_none())
    );

    // The solver from the state of a run at `b`.
    let mut run = model.start(None, 1, 0);
    run.step().unwrap();
    let solution = model.solve(run.into_snapshot(), 100).unwrap();
    let won = solution.chance(|end| model.outcome(end.node) == Some("win"));
    let follows = exact.follows.as_ref().unwrap();
    close(follows.outcomes[0].share, won);
}

#[test]
fn a_child_that_no_run_took_is_listed_with_its_exact_chance_and_opens() {
    let small = Small {
        nodes: "  a: { type: chance, outcomes: { on: { weight: 1, next: b } } }
  b:
    type: chance
    outcomes: { common: { weight: 9999, next: c }, rare: { weight: 1, next: d } }
  c: { type: end, outcome: win }
  d: { type: chance, outcomes: { l: { weight: 1, next: e }, r: { weight: 3, next: e } } }
  e: { type: end, outcome: loss }
",
        ..Small::default()
    };
    let model = Arc::new(small.build());
    let tree = tree(&model, 100, &[]);
    let root = open(&tree, "");
    // Every run took the same way, but the chain splits where one did not.
    assert_eq!(
        chains(&root),
        ["main.b: common > main.c: win", "main.b: rare"]
    );
    let rare = &root.children[1];
    let numbers = &rare.policies[0];
    assert_eq!((numbers.step.unwrap().runs, numbers.here.runs), (0, 0));
    close(numbers.exact.unwrap().step, 1e-4);
    close(numbers.exact.unwrap().here.unwrap(), 1e-4);
    assert!(!rare.leaf);
    let node = open(&tree, "main.b: rare");
    let held = &node.policies[0];
    assert_eq!(
        (held.here.runs, &held.follows, &held.state),
        (0, &None, &None)
    );
    close(held.exact.here.unwrap(), 1e-4);
    assert_eq!(held.exact.follows.as_ref().unwrap().outcomes[1].share, 1.0);
    assert_eq!(
        chains(&node),
        ["main.d: r > main.e: loss", "main.d: l > main.e: loss"]
    );
    let below = open(&tree, "main.b: rare > main.d: r");
    assert_eq!(below.children.len(), 1);
    close(below.policies[0].exact.here.unwrap(), 0.75e-4);
    // A way that nothing reaches is still refused.
    let error = tree.open(&path("main.b: common > main.d: l"), |_| {});
    assert!(matches!(error, Err(TreeError::Untaken { taken }) if taken.len() == 1));
}

#[test]
fn a_module_that_rolls_dice_leaves_the_chances_sampled_and_says_so() {
    let tree = tree(&built("target"), 500, &[]);
    let root = open(&tree, "");
    // The choice rolls nothing, so its chances are exact, but what follows is not.
    for held in &root.policies {
        assert!(matches!(held.exact.basis, ExactBasis::Start { states: 1 }));
        assert_eq!(held.exact.follows, None);
        assert!(held.exact.unsolved.as_ref().unwrap().contains("spatial"));
    }
    let node = open(&tree, "range.ready: flag");
    for held in node.policies.iter().filter(|p| p.here.runs > 0) {
        let ExactBasis::None { why } = &held.exact.basis else {
            panic!("{:?}", held.exact.basis);
        };
        assert!(why.contains("spatial"), "{why}");
    }
    assert!(
        node.children
            .iter()
            .all(|c| c.policies.iter().all(|p| p.exact.is_none()))
    );
}
