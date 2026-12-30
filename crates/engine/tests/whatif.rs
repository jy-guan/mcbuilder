//! Forced steps of [`Model::tree`]: the same runs with another option, and the ways not taken.

mod common;

use std::num::{NonZeroU64, NonZeroUsize};
use std::sync::Arc;

use mcbuilder_engine::module::{EffectCall, Input, Module, Use};
use mcbuilder_engine::project::Scalar;
use mcbuilder_engine::report::{
    Difference, Opened, Tree, TreeError, TreeSettings, TreeStep, Untaken,
};
use mcbuilder_engine::runtime::Model;
use mcbuilder_engine::{Registry, load};
use serde_json::Value;

use crate::common::{build, example};

const CHOICE: &str = "climb.fight: cleared > climb.at_top: between";

fn tower() -> Arc<Model> {
    Arc::new(build(&example("tower").into_project().unwrap()))
}

fn tree(model: &Arc<Model>, policies: &[&str], runs: u64, unfold: &[&str]) -> Tree {
    let policies = policies.iter().map(|name| model.policy(name)).collect();
    let settings = TreeSettings {
        runs: NonZeroU64::new(runs).unwrap(),
        threads: NonZeroUsize::new(4).unwrap(),
        unfold: unfold.iter().map(ToString::to_string).collect(),
        // Some nodes of these tests need more states than the usual limit.
        states: 5_000_000,
        ..TreeSettings::new(policies)
    };
    model.tree(settings, |_| {}).unwrap()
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

/// The JSON of a node, without what only the path of a forced one differs in.
fn unforced(node: &Opened) -> Value {
    let mut node = node.clone();
    node.path.iter_mut().for_each(|step| step.forced = false);
    for one in &mut node.untaken {
        one.path.iter_mut().for_each(|step| step.forced = false);
    }
    node.policies
        .iter_mut()
        .for_each(|held| held.what_if = None);
    serde_json::to_value(&node).unwrap()
}

/// Equal, but for the rounding of sums taken in another order.
#[track_caller]
fn same(one: &Value, other: &Value, at: &str) {
    match (one, other) {
        (Value::Object(one), Value::Object(other)) => {
            assert!(one.keys().eq(other.keys()), "{at}: {one:?} {other:?}");
            for (key, value) in one {
                same(value, &other[key], &format!("{at}.{key}"));
            }
        }
        (Value::Array(one), Value::Array(other)) => {
            assert_eq!(one.len(), other.len(), "{at}");
            for (index, (one, other)) in one.iter().zip(other).enumerate() {
                same(one, other, &format!("{at}.{index}"));
            }
        }
        (Value::Number(one), Value::Number(other)) if one != other => {
            let (one, other) = (one.as_f64().unwrap(), other.as_f64().unwrap());
            assert!((one - other).abs() < 1e-12, "{at}: {one} {other}");
        }
        _ => assert_eq!(one, other, "{at}"),
    }
}

const NOTHING: Difference = Difference {
    difference: 0.0,
    low: Some(0.0),
    high: Some(0.0),
};

/// A forced node of a way that the policy takes anyway is the natural one.
#[track_caller]
fn forced_is_natural(tree: &Tree, before: &str, step: &str) {
    let natural = open(tree, &format!("{before} > {step}"));
    let forced = open(tree, &format!("{before} > force {step}"));
    same(&unforced(&forced), &unforced(&natural), step);
    for held in &forced.policies {
        let what = held.what_if.as_ref().expect("the last step is forced");
        assert_eq!((what.runs, what.stood), (held.here.runs, held.here.runs));
        assert_eq!(what.win.as_ref(), Some(&NOTHING));
        assert_eq!(what.progress.as_ref(), Some(&NOTHING));
    }
    assert!(natural.policies.iter().all(|held| held.what_if.is_none()));
}

#[test]
fn a_force_of_the_policys_own_option_changes_nothing() {
    let tree = tree(&tower(), &["big_spender"], 10_000, &[]);
    forced_is_natural(&tree, CHOICE, "climb.between: shop");
}

#[test]
fn a_force_of_the_policys_own_pick_changes_nothing() {
    let tree = tree(&tower(), &["big_spender"], 4000, &["shop"]);
    let shop = format!("{CHOICE} > climb.between: shop");
    // The first child is the most likely offer, and begins with the draw and the pick.
    let chain = open(&tree, &shop).children.remove(0).chain;
    let [draw, pick, ..] = &chain[..] else {
        panic!("{}", text(&chain));
    };
    assert_eq!((&*draw.node, &*pick.node), ("shop.stock", "shop.buy"));
    forced_is_natural(&tree, &format!("{shop} > {draw}"), &pick.to_string());
}

#[test]
fn the_start_lists_the_option_that_was_not_taken_on_the_way_to_a_child() {
    let model = tower();
    let spender = tree(&model, &["big_spender"], 10_000, &[]);
    let root = open(&spender, "");
    let force = format!("{CHOICE} > force climb.between: train");
    let found = root
        .untaken
        .iter()
        .find(|one| text(&one.path) == force)
        .unwrap();
    assert_eq!(found.child, Some(0));
    assert_eq!(found.policies, [root.children[0].policies[0].here.runs]);
    let node = open(&spender, &force);
    assert_eq!(node.policies[0].here.runs, found.policies[0]);

    // A random policy takes every way sooner or later.
    let random = tree(&model, &["random"], 10_000, &[]);
    assert!(
        open(&random, "")
            .untaken
            .iter()
            .all(|one| text(&one.path) != force)
    );
}

fn natural_step(step: &TreeStep) -> TreeStep {
    TreeStep {
        forced: false,
        ..step.clone()
    }
}

#[test]
fn each_policy_has_its_own_numbers_behind_a_pick_that_one_did_not_take() {
    let model = tower();
    let tree = tree(&model, &["big_spender", "combo_seeker"], 4000, &["shop"]);
    let shop = format!("{CHOICE} > climb.between: shop");
    let mut open_paths = vec![path(&shop)];
    while let Some(at) = open_paths.pop() {
        let node = tree.open(&at, |_| {}).unwrap();
        // A way of a pick that both could take, which one of them does take.
        let taken_by_one = |one: &&Untaken| {
            let natural: Vec<TreeStep> = one.path.iter().map(natural_step).collect();
            one.path.last().unwrap().node == "shop.buy"
                && one.policies.iter().all(|&n| n > 0)
                && tree.open(&natural, |_| {}).is_ok()
        };
        let Some(found) = node.untaken.iter().find(taken_by_one) else {
            let start = [&node.path[..], &node.chain].concat();
            for child in node.children.iter().filter(|c| c.shown && !c.leaf) {
                open_paths.push([&start[..], &child.chain].concat());
            }
            continue;
        };
        let forced = tree.open(&found.path, |_| {}).unwrap();
        let natural: Vec<TreeStep> = found.path.iter().map(natural_step).collect();
        let natural = tree.open(&natural, |_| {}).unwrap();
        let mut equal = 0;
        for (index, held) in forced.policies.iter().enumerate() {
            assert_eq!(held.here.runs, found.policies[index]);
            let other = &natural.policies[index];
            equal += usize::from(held.here == other.here && held.follows == other.follows);
        }
        assert_eq!(equal, 1, "{}", text(&found.path));
        return;
    }
    panic!("no pick where the two differ");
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

/// The dice say which of the items can be picked, and then a chance, a check and a call follow.
fn dear() -> Arc<Model> {
    let mut registry = Registry::default();
    registry.register_module("roll", Roll);
    let project = "version: 1\nstart: main\nevents: [tick]\nlimits: { steps: 100 }\n\
        signals: { win: win }\n\
        include: { state: state.yaml, items: items.yaml, graphs: [main.yaml, sub.yaml], \
        policies: policies.yaml }\n";
    let main = "id: main
entry: a
nodes:
  a: { type: effect, do: [{ module: roll }], next: b }
  b:
    type: choice
    pick: { from: hand, if: \"item.cost <= x\" }
    do: [{ move: item, to: kept }]
    next: c
    pass: c
  c:
    type: chance
    outcomes: { one: { weight: 1, next: d }, two: { weight: 1, next: d } }
  d:
    type: check
    cases: [{ if: \"count(kept) > 0\", next: e }]
    else: z
  e: { type: call, graph: sub, next: { hi: y, lo: z } }
  y: { type: end, outcome: win }
  z: { type: end, outcome: loss }
";
    let sub = "id: sub
entry: s
nodes:
  s: { type: chance, outcomes: { l: { weight: 1, next: lo }, h: { weight: 1, next: hi } } }
  lo: { type: end, outcome: lo }
  hi: { type: end, outcome: hi }
";
    let loaded = load(&registry, |file| {
        Ok(match file {
            "project.yaml" => project.to_string(),
            "state.yaml" => "variables:\n  x: { type: number, start: 0 }\ncollections:\n  \
                             hand: { start: { ant: 1, bee: 1 } }\n  kept: {}\n"
                .to_string(),
            "items.yaml" => {
                "ant: { attrs: { cost: 0 } }\nbee: { attrs: { cost: 0.5 } }\n".to_string()
            }
            "policies.yaml" => "random: { type: random }\n".to_string(),
            "sub.yaml" => sub.to_string(),
            _ => main.to_string(),
        })
    });
    let project = loaded.into_project().unwrap();
    Arc::new(Model::new(&project, &registry).unwrap())
}

#[test]
fn the_runs_that_cannot_take_a_forced_item_are_left_out() {
    let model = dear();
    let tree = tree(&model, &["random"], 4000, &[]);
    let node = open(&tree, "force main.b: bee");
    let found = &node.policies[0];
    let what = found.what_if.as_ref().unwrap();
    assert_eq!(what.stood, 4000);
    assert!((1800..2200).contains(&what.runs), "{}", what.runs);
    assert_eq!(found.here.runs, what.runs);
    // The pass is there for every run, and the ant too.
    for way in ["pass", "ant"] {
        let node = open(&tree, &format!("force main.b: {way}"));
        let what = node.policies[0].what_if.as_ref().unwrap();
        assert_eq!((what.runs, what.stood), (4000, 4000), "{way}");
    }
}

#[test]
fn a_force_that_cannot_be_is_refused() {
    let model = dear();
    let random = tree(&model, &["random"], 200, &[]);
    let refused = |at: &str| {
        let found = random.open(&path(at), |_| {});
        found.unwrap_err()
    };
    for (at, node) in [
        ("main.b: pass > force main.c: one", "main.c"),
        ("main.b: ant > main.c: one > force main.d: e", "main.d"),
        (
            "main.b: ant > main.c: one > main.d: e > force main.e: hi",
            "main.e",
        ),
    ] {
        let error = refused(at);
        assert!(matches!(error, TreeError::NotChoice(_)), "{error}");
        assert_eq!(
            error.to_string(),
            format!("'{node}' is not a choice: only the option or item of a choice can be forced")
        );
    }
    assert_eq!(
        refused("force main.b: bea").to_string(),
        "'main.b' has no way 'bea' (did you mean 'bee'?)"
    );
    // A kept item is never in the hand again, so no run can pick it.
    let model = tower();
    let spender = tree(&model, &["big_spender"], 500, &["shop"]);
    let shop = format!("{CHOICE} > climb.between: shop");
    let chain = open(&spender, &shop).children.remove(0).chain;
    let [draw, pick, ..] = &chain[..] else {
        panic!("{}", text(&chain));
    };
    let at = format!("{shop} > {draw} > {pick} > force {pick}");
    let error = spender.open(&path(&at), |_| {}).unwrap_err();
    let TreeError::Untaken { taken } = error else {
        panic!("{error}");
    };
    assert_eq!(text(&taken), format!("{shop} > {draw} > {pick}"));
}
