//! A large made-up model, to try the engine at size. It is the same every time
//! it is made. The example `large` times it, and a test runs it.

use std::fmt::Write;

use mcbuilder_engine::runtime::Model;
use mcbuilder_engine::{Registry, load};

const ITEMS: usize = 150;
const STATUSES: usize = 6;
const PROJECT: &str = "version: 1
name: Large
start: climb
events: [fight_start, strike, crit, spark, fight_end]
include:
  state: state.yaml
  items: items.yaml
  statuses: statuses.yaml
  graphs: [climb.yaml, fight.yaml, shop.yaml]
  policies: policies.yaml
  metrics: metrics.yaml
";

const STATE: &str = "variables:
  floor: { type: number, start: 1 }
  gold: { type: number, start: 20 }
  score: { type: number, start: 0 }
  total: { type: number, start: 0 }
  swings: { type: number, start: 0 }
  damage: { type: number, start: 0 }
  mult: { type: number, start: 1 }
  roll: { type: number, start: 0 }
  sparks: { type: number, start: 0 }
  best: { type: number, start: 0, lasts: campaign }
collections:
  owned: { active: true, capacity: 20 }
  offers: {}
";

const POLICIES: &str = "random: { type: random }
greedy:
  type: weighted
  scores:
    shop.buy: { pick: \"item.power * 3 - item.cost\", pass: \"0\" }
";

const METRICS: &str = "margin: { value: \"score - floor * 12\", at: fight_end, by: \"floor\" }
crit_damage: { value: \"damage * mult\", at: crit, by: \"roll\" }
strong: { value: \"damage > 4\", at: strike }
total: { value: \"total\", at: run_end }
owned: { value: \"count(owned)\", at: run_end, by: \"count(owned, 'edge')\" }
";

const CLIMB: &str = "id: climb
entry: start
nodes:
  start:
    type: chance
    draw: { from: items, count: 12, into: owned }
    next: fight
  fight: { type: call, graph: fight, next: shop }
  shop: { type: call, graph: shop, next: ascend }
  ascend: { type: effect, do: [{ add: floor, by: 1 }], next: top }
  top: { type: check, cases: [{ if: \"floor > FLOORS\", next: judge }], else: fight }
  judge:
    type: check
    cases: [{ if: \"total > best and total > floor * 450\", next: record }]
    else: loss
  record: { type: effect, do: [{ set: best, to: \"total\" }], next: win }
  win: { type: end, outcome: win }
  loss: { type: end, outcome: loss }
";

const FIGHT: &str = "id: fight
entry: ready
nodes:
  ready:
    type: effect
    do:
      - { set: score, to: 0 }
      - { set: swings, to: \"20 + if(floor > 20, 4, 0)\" }
      - { emit: fight_start }
    next: swing
  swing:
    type: chance
    outcomes:
      miss: { weight: 25, do: [{ set: damage, to: 0 }, { set: roll, to: 0 }] }
      graze: { weight: 30, do: [{ set: damage, to: 1 }, { set: roll, to: 1 }] }
      hit: { weight: 35, do: [{ set: damage, to: 3 }, { set: roll, to: 2 }] }
      crit: { weight: 10, do: [{ set: damage, to: 6 }, { set: roll, to: 3 }] }
    next: land
  land:
    type: effect
    do:
      - { set: mult, to: 1 }
      - { emit: strike }
      - { add: score, by: \"damage * mult\" }
      - { add: swings, by: -1 }
    next: sharp
  sharp:
    type: check
    cases: [{ if: \"roll == 3\", next: critical }]
    else: result
  critical: { type: effect, do: [{ emit: crit }], next: result }
  result:
    type: check
    cases: [{ if: \"swings <= 0\", next: done }]
    else: swing
  done:
    type: end
    do: [{ add: total, by: \"score\" }, { add: gold, by: 6 }, { emit: fight_end }]
";

const SHOP: &str = "id: shop
entry: stock
nodes:
  stock:
    type: chance
    draw: { from: items, count: 3, exclude: [owned], into: offers, weight: \"item.share\" }
    next: buy
  buy:
    type: choice
    pick: { from: offers, if: \"item.cost <= gold and count(owned) < 20\" }
    do: [{ add: gold, by: \"-item.cost\" }, { move: item, to: owned }]
    next: buy
    pass: leave
  leave: { type: end }
";

fn items() -> String {
    let mut out = String::new();
    for i in 0..ITEMS {
        let tag = ["edge", "weight", "luck"][i % 3];
        let (cost, power, share) = (3 + i % 11, 1 + i % 5, 1 + i % 7);
        let on_strike = match i % 5 {
            0 => format!("if: \"roll == {}\", do: [{{ add: damage, by: 1 }}]", i % 4),
            1 => "if: \"damage > 2\", do: [{ add: damage, by: \"item.power / 5\" }]".to_string(),
            2 => "if: \"roll == 3\", do: [{ set: mult, to: \"mult * 2\" }]".to_string(),
            3 => "if: \"swings == 5\", do: [{ emit: spark }]".to_string(),
            _ => "if: \"damage == 0\", do: [{ add: damage, by: 1 }]".to_string(),
        };
        let on_start = match i % 4 {
            0 => format!("do: [{{ gain: status_{} }}]", i % STATUSES),
            1 => "do: [{ add: swings, by: 1 }]".to_string(),
            _ => "if: \"floor > 10\", do: [{ add: score, by: 1 }]".to_string(),
        };
        let on_end = match i % 3 {
            0 => "do: [{ add: gold, by: 1 }]".to_string(),
            1 => format!(
                "if: \"score > 40\", do: [{{ gain: status_{} }}]",
                i % STATUSES
            ),
            _ => "if: \"count(owned, 'luck') > 3\", do: [{ add: gold, by: 1 }]".to_string(),
        };
        let _ = write!(
            out,
            "item_{i}:
  tags: [{tag}]
  attrs: {{ cost: {cost}, power: {power}, share: {share} }}
  modifiers:
    - {{ event: strike, {on_strike} }}
    - {{ event: fight_start, {on_start} }}
    - {{ event: fight_end, {on_end} }}
"
        );
    }
    out
}

fn statuses() -> String {
    let mut out = String::new();
    for i in 0..STATUSES {
        let (after, counted) = match i % 3 {
            0 => (2, "fight_end"),
            1 => (6, "strike"),
            _ => (1, "crit"),
        };
        let stacking = if i == 3 {
            "\n  stacking: { module: together }"
        } else {
            ""
        };
        let _ = write!(
            out,
            "status_{i}:
  expires: {{ after: {after}, event: {counted} }}{stacking}
  modifiers:
    - {{ event: strike, if: \"roll == {}\", do: [{{ add: damage, by: 1 }}] }}
    - {{ event: spark, do: [{{ add: sparks, by: 1 }}] }}
",
            i % 4
        );
    }
    out
}

/// The model with this many floors. 40 is its full size.
pub fn model(floors: usize) -> Model {
    let registry = Registry::default();
    let climb = CLIMB.replace("FLOORS", &floors.to_string());
    let loaded = load(&registry, |file| {
        Ok(match file {
            "project.yaml" => PROJECT.to_string(),
            "state.yaml" => STATE.to_string(),
            "items.yaml" => items(),
            "statuses.yaml" => statuses(),
            "policies.yaml" => POLICIES.to_string(),
            "metrics.yaml" => METRICS.to_string(),
            "climb.yaml" => climb.clone(),
            "fight.yaml" => FIGHT.to_string(),
            "shop.yaml" => SHOP.to_string(),
            _ => return Err("no such file".to_string()),
        })
    });
    let project = loaded.into_project().unwrap();
    Model::new(&project, &registry).unwrap()
}
