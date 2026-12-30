//! [`Model::combos_report`], and runs that are given items.

mod common;

use std::num::NonZeroU64;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use mcbuilder_engine::report::{
    Combo, ComboRunError, ComboSettings, CombosError, CombosPolicy, CombosReport, CouldMiss,
    Difference,
};
use mcbuilder_engine::runtime::{Model, Observer, PolicyId, Step, What};
use mcbuilder_engine::{Loaded, Registry, load};

use crate::common::{Tower, close, plan};

/// A project held in memory, with items to try in pairs.
struct Project {
    /// Lines under `collections`, the first of which is `owned`.
    owned: &'static str,
    items: String,
    /// The nodes of `main`, whose entry is `a`.
    nodes: String,
    graphs: Vec<&'static str>,
    /// Lines of the `combos` block.
    combos: String,
    /// The `signals` of `project.yaml`, if any.
    signals: &'static str,
    metrics: String,
}

impl Default for Project {
    fn default() -> Self {
        Self {
            owned: "owned: { active: true }",
            items: plain(&["one", "two", "three"]),
            nodes: "  a: { type: end }\n".to_string(),
            graphs: Vec::new(),
            combos: "  into: owned\n  measure: x\n".to_string(),
            signals: "",
            metrics: "x: { value: \"x\", at: run_end }\n".to_string(),
        }
    }
}

/// Items that do nothing.
fn plain(names: &[&str]) -> String {
    names.iter().map(|name| format!("{name}: {{}}\n")).collect()
}

impl Project {
    fn load(&self) -> Loaded {
        let more: String = (0..self.graphs.len())
            .map(|i| format!(", g{i}.yaml"))
            .collect();
        let main = format!(
            "version: 1\nstart: main\nevents: [tick, bought]\n{}\
             include: {{ state: state.yaml, items: items.yaml, graphs: [main.yaml{more}], \
             policies: policies.yaml, metrics: metrics.yaml }}\ncombos:\n{}",
            self.signals, self.combos
        );
        let state = format!(
            "variables:\n  x: {{ type: number, start: 0 }}\n  y: {{ type: number, start: 0 }}\n\
             collections:\n  {}\n  bin: {{}}\n",
            self.owned
        );
        load(&Registry::default(), |file| {
            Ok(match file {
                "project.yaml" => main.clone(),
                "state.yaml" => state.clone(),
                "items.yaml" => self.items.clone(),
                "policies.yaml" => "w: { type: random }\n".to_string(),
                "metrics.yaml" => self.metrics.clone(),
                "main.yaml" => format!("id: main\nentry: a\nnodes:\n{}", self.nodes),
                _ => {
                    let number: usize = file[1..file.len() - 5].parse().unwrap();
                    self.graphs[number].to_string()
                }
            })
        })
    }

    #[track_caller]
    fn build(&self) -> Model {
        let project = self.load().into_project().unwrap();
        Model::new(&project, &Registry::default()).unwrap()
    }
}

fn settings(screen: u64, top: u64) -> ComboSettings {
    ComboSettings {
        screen: NonZeroU64::new(screen).unwrap(),
        top: NonZeroU64::new(top).unwrap(),
        measure: None,
    }
}

fn all(model: &Model) -> Vec<Option<PolicyId>> {
    model.policies().map(|name| model.policy(name)).collect()
}

#[track_caller]
fn combos(model: &Model, seed: u64, runs: u64, screen: u64, top: u64) -> CombosReport {
    let plan = plan(None, seed, runs, 4);
    let report = model.combos_report(&plan, &all(model), &settings(screen, top), |_| {});
    report.unwrap()
}

#[track_caller]
fn pair<'a>(policy: &'a CombosPolicy, a: &str, b: &str) -> &'a Combo {
    let found = policy.pairs.iter().find(|p| p.items == [a, b]);
    found.unwrap_or_else(|| panic!("no pair {a} {b}"))
}

#[track_caller]
fn value(found: &Option<Difference>) -> f64 {
    found.as_ref().unwrap().difference
}

#[track_caller]
fn alone(pair: &Combo) -> [f64; 2] {
    pair.alone
        .as_ref()
        .unwrap()
        .each_ref()
        .map(|d| d.difference)
}

fn holds(found: &Option<Difference>, value: f64) -> bool {
    let found = found.as_ref().unwrap();
    found.low.unwrap() <= value && value <= found.high.unwrap()
}

/// Items `p` and `q`, which win more together by `together`, `solos` items that
/// win more alone and `fillers` that do nothing. One roll decides a run, so the
/// combos of items with effects alone are 0 on average, but not in every run.
/// `alone` is what `p` and `q` add each.
fn planted(together: f64, solos: usize, fillers: usize, alone: f64, base: f64) -> Project {
    let mut items = "p: { tags: [p] }\nq: { tags: [q] }\n".to_string();
    for solo in 0..solos {
        items += &format!("s{solo}: {{ tags: [solo] }}\n");
    }
    for filler in 0..fillers {
        items += &format!("f{filler}: {{}}\n");
    }
    let chance = format!(
        "{base} + 0.1 * count(owned, 'solo') + {alone} * (count(owned, 'p') + count(owned, 'q')) \
         + ({together}) * min(count(owned, 'p'), count(owned, 'q'))"
    );
    let nodes = format!(
        "  a:
    type: chance
    outcomes:
      won: {{ weight: \"{chance}\", do: [{{ set: x, to: 10 }}], next: won }}
      lost: {{ weight: \"1 - ({chance})\", next: lost }}
  won: {{ type: end, outcome: win }}
  lost: {{ type: end, outcome: loss }}
"
    );
    Project {
        items,
        nodes,
        signals: "signals: { win: win }\n",
        combos: "  into: owned\n".to_string(),
        ..Project::default()
    }
}

#[test]
fn a_planted_pair_is_first_and_the_rest_are_nothing() {
    let seeds = 200;
    for (measure, scale) in [("win", 1.0), ("x", 10.0)] {
        let project = Project {
            combos: format!("  into: owned\n  measure: {measure}\n"),
            ..planted(0.25, 8, 2, 0.0, 0.2)
        };
        let model = project.build();
        // Seeds at which the intervals of all other pairs hold 0, and at which
        // that of the planted pair holds its value.
        let (mut nothing, mut value_held) = (0, 0);
        for seed in 0..seeds {
            let report = combos(&model, seed, 1000, 300, 5);
            assert_eq!((report.screen, report.tried), (300, 66));
            let pairs = &report.policies[0].pairs;
            assert_eq!(pairs.len(), 5);
            assert_eq!(pairs[0].items, ["p", "q"], "seed {seed}");
            assert!((value(&pairs[0].combo) - 0.25 * scale).abs() < 0.07 * scale);
            value_held += u64::from(holds(&pairs[0].combo, 0.25 * scale));
            nothing += u64::from(pairs[1..].iter().all(|p| holds(&p.combo, 0.0)));
        }
        println!("{measure}: others hold 0 in {nothing}, planted its value in {value_held}");
        assert!((188..=199).contains(&nothing), "{nothing} of {seeds}");
        assert!(value_held >= 192, "{value_held} of {seeds}");
    }
}

/// Eight items, where each pair has noise of its own: a run with both adds or
/// takes 1 at a node for that pair. The first two add `effect` together.
fn noisy(effect: f64) -> Project {
    let items = (0..8)
        .map(|i| format!("i{i}: {{ tags: [t{i}] }}\n"))
        .collect();
    let both = |a, b| format!("min(count(owned, 't{a}'), count(owned, 't{b}'))");
    let mut nodes = String::new();
    let mut node = "a".to_string();
    for (a, b) in (0..8).flat_map(|a| (a + 1..8).map(move |b| (a, b))) {
        let (next, held) = (format!("n{a}{b}"), both(a, b));
        nodes += &format!(
            "  {node}:
    type: chance
    outcomes:
      up: {{ weight: 1, do: [{{ add: x, by: \"{held}\" }}], next: {next} }}
      down: {{ weight: 1, do: [{{ add: x, by: \"-{held}\" }}], next: {next} }}
"
        );
        node = next;
    }
    let held = both(0, 1);
    nodes += &format!(
        "  {node}: {{ type: effect, do: [{{ add: x, by: \"({effect}) * {held}\" }}], next: e }}
  e: {{ type: end }}
"
    );
    Project {
        items,
        nodes,
        ..Project::default()
    }
}

#[test]
fn a_combo_as_large_as_could_miss_is_kept_about_nine_times_in_ten() {
    let seeds = 300;
    // Five pairs are kept from each end, as by default.
    let found = |effect: f64, seed| {
        let model = noisy(effect).build();
        combos(&model, seed, 1, 100, 10).policies.remove(0)
    };
    // What could be missed where no pair does anything together.
    let missed: Vec<CouldMiss> = (0..seeds)
        .map(|seed| found(0.0, seed).could_miss.unwrap())
        .collect();
    let median = |of: &dyn Fn(&CouldMiss) -> f64| {
        let mut values: Vec<f64> = missed.iter().map(of).collect();
        values.sort_by(f64::total_cmp);
        values[values.len() / 2]
    };
    let above = median(&|missed| missed.above);
    let below = median(&|missed| missed.below.unwrap());
    assert!(above > 0.0 && below < 0.0, "{above} {below}");
    for effect in [above, below] {
        let kept = (0..seeds)
            .filter(|&seed| {
                let pairs = found(effect, seed + seeds).pairs;
                pairs.iter().any(|pair| pair.items == ["i0", "i1"])
            })
            .count();
        println!("a combo of {effect} was kept at {kept} of {seeds} seeds");
        assert!((240..=291).contains(&kept), "{effect}: {kept}");
    }
}

/// Each one of six items alone adds 0.3 to the chance of a win, and two add no more. So each pair
/// of the six has a combo of -0.3. `p` and `q` together add 0.1 more.
fn overlapping() -> Project {
    let mut items = "p: { tags: [p] }\nq: { tags: [q] }\n".to_string();
    for strong in 0..6 {
        items += &format!("s{strong}: {{ tags: [strong] }}\n");
    }
    let chance = "0.2 + 0.3 * min(count(owned, 'strong'), 1) \
                  + 0.1 * min(count(owned, 'p'), count(owned, 'q'))";
    let nodes = format!(
        "  a:
    type: chance
    outcomes:
      won: {{ weight: \"{chance}\", next: won }}
      lost: {{ weight: \"1 - ({chance})\", next: lost }}
  won: {{ type: end, outcome: win }}
  lost: {{ type: end, outcome: loss }}
"
    );
    Project {
        items,
        nodes,
        signals: "signals: { win: win }\n",
        combos: "  into: owned\n".to_string(),
        ..Project::default()
    }
}

#[test]
fn a_modest_pair_is_reported_among_many_that_hurt_more() {
    let model = overlapping().build();
    for seed in 0..20 {
        let report = combos(&model, seed, 2000, 2000, 4);
        let policy = &report.policies[0];
        let first = &policy.pairs[0];
        assert_eq!(first.items, ["p", "q"], "seed {seed}");
        assert!((value(&first.combo) - 0.1).abs() < 0.05);
        assert!((value(&policy.pairs[3].combo) + 0.3).abs() < 0.05);
    }
}

#[test]
fn an_odd_top_keeps_one_more_of_the_highest() {
    let model = overlapping().build();
    let report = combos(&model, 1, 2000, 2000, 3);
    let policy = &report.policies[0];
    let values: Vec<f64> = policy.pairs.iter().map(|p| value(&p.combo)).collect();
    assert_eq!(policy.pairs[0].items, ["p", "q"]);
    assert!(values[1].abs() < 0.05 && values[2] < -0.25, "{values:?}");
    let missed = policy.could_miss.unwrap();
    assert!(missed.above > 0.0 && missed.below.unwrap() < -0.25);

    // With 1 there are none of the lowest.
    let report = combos(&model, 1, 2000, 2000, 1);
    let policy = &report.policies[0];
    assert_eq!(policy.pairs.len(), 1);
    assert_eq!(policy.pairs[0].items, ["p", "q"]);
    let missed = policy.could_miss.unwrap();
    assert!(missed.above > 0.0);
    assert_eq!(missed.below, None);
}

#[test]
fn ties_are_broken_in_file_order_at_both_ends() {
    let project = Project {
        items: plain(&["a", "b", "c", "d"]),
        ..Project::default()
    };
    // Every combo is exactly 0.
    let report = combos(&project.build(), 1, 10, 10, 3);
    let kept: Vec<[String; 2]> = report.policies[0]
        .pairs
        .iter()
        .map(|pair| pair.items.clone())
        .collect();
    assert_eq!(kept, [["a", "b"], ["a", "c"], ["a", "d"]]);
}

#[test]
fn a_pair_that_hurts_itself_is_kept_and_comes_last() {
    let model = planted(-0.3, 4, 2, 0.0, 0.5).build();
    let report = combos(&model, 1, 5000, 500, 4);
    let pairs = &report.policies[0].pairs;
    assert_eq!(pairs.len(), 4);
    let last = &pairs[3];
    assert_eq!(last.items, ["p", "q"]);
    assert!((value(&last.combo) + 0.3).abs() < 0.03);
    let values: Vec<f64> = pairs.iter().map(|p| value(&p.combo)).collect();
    assert!(values.windows(2).all(|two| two[0] >= two[1]), "{values:?}");
}

#[test]
fn intervals_of_a_win_that_never_happens_are_not_empty() {
    let model = Project {
        nodes: "  a:
    type: chance
    outcomes: { won: { weight: 0, next: won }, lost: { weight: 1, next: lost } }
  won: { type: end, outcome: win }
  lost: { type: end, outcome: loss }
"
        .to_string(),
        signals: "signals: { win: win }\n",
        combos: "  into: owned\n".to_string(),
        ..Project::default()
    }
    .build();
    let report = combos(&model, 1, 200, 10, 10);
    let found = &report.policies[0];
    let normal = found.normal.as_ref().unwrap();
    assert_eq!(normal.mean, 0.0);
    assert!(normal.high.unwrap() > 0.0);
    // Three pairs, so no screen.
    assert_eq!((report.screen, found.could_miss), (0, None));
    for pair in &found.pairs {
        for found in [&pair.combo, &pair.both] {
            let found = found.as_ref().unwrap();
            assert_eq!(found.difference, 0.0);
            assert!(found.low.unwrap() < 0.0 && found.high.unwrap() > 0.0);
        }
    }
    // A screen cannot say what it could have missed either.
    let report = combos(&model, 1, 200, 10, 1);
    assert_eq!(report.policies[0].could_miss, None);
}

#[test]
fn one_run_says_nothing_of_the_spread_of_a_number() {
    let model = Project::default().build();
    let report = combos(&model, 1, 1, 10, 10);
    let found = &report.policies[0];
    assert_eq!(found.normal.as_ref().unwrap().low, None);
    let combo = found.pairs[0].combo.as_ref().unwrap();
    assert_eq!((combo.difference, combo.low, combo.high), (0.0, None, None));
}

#[test]
fn the_runs_without_items_are_those_of_run() {
    for at in ["", "  at: shop.stock\n"] {
        let lines = format!("  into: owned\n{at}  measure: floor_reached\n");
        let tower = Tower::new().edit("project.yaml", "  into: owned\n", &lines);
        let project = tower.load().into_project().unwrap();
        let model = Model::new(&project, &common::registry()).unwrap();
        let runs = 3000;
        let report = combos(&model, 7, runs, 100, 10);
        for (policy, found) in all(&model).into_iter().zip(&report.policies) {
            // Those that reach the shop with room for two.
            let (mut granted, mut floors) = (0, 0.0);
            for number in 0..runs {
                let mut run = model.start(policy, 7, number);
                let mut reached = at.is_empty();
                while let Some(node) = run.snapshot().position() {
                    let owned = model.items(run.snapshot().state(), "owned").unwrap();
                    let owned = owned.count();
                    reached |= model.name(node) == ("shop", "stock") && owned <= 1;
                    run.step().unwrap();
                }
                if reached {
                    granted += 1;
                    floors += common::number(&model, run.snapshot().state(), "floor");
                }
            }
            assert_eq!(found.granted, granted, "{at:?}");
            assert_eq!(at.is_empty(), granted == runs, "{granted}");
            assert!(granted > 0);
            close(found.normal.as_ref().unwrap().mean, floors / granted as f64);
        }
        if at.is_empty() {
            let plan = plan(None, 7, runs, 4);
            let run = model.report_policies(&plan, &all(&model), |_| {}).unwrap();
            for (run, found) in run.policies.iter().zip(&report.policies) {
                let floor = run.metrics.iter().find(|m| m.metric == "floor_reached");
                let floor = floor.unwrap().all.mean.unwrap();
                close(found.normal.as_ref().unwrap().mean, floor);
            }
        }
    }
}

/// A shop visited three times, at each of which every item held adds 1 to `x`.
/// Before the second, what is held goes to the bin.
fn rounds() -> Project {
    Project {
        owned: "owned: { active: true, capacity: 3, start: { filler: 2 } }",
        items: "a: { modifiers: [{ event: tick, do: [{ add: x, by: 1 }] }] }
b: { modifiers: [{ event: tick, do: [{ add: x, by: 1 }] }] }
filler: {}
"
        .to_string(),
        nodes: "  a: { type: call, graph: shop, next: b }
  b: { type: effect, do: [{ move: all, from: owned, to: bin }], next: c }
  c: { type: call, graph: shop, next: d }
  d: { type: call, graph: shop, next: e }
  e: { type: end }
"
        .to_string(),
        graphs: vec![
            "id: shop
entry: s
nodes:
  s: { type: effect, do: [{ emit: tick }], next: t }
  t: { type: end }
",
        ],
        combos: "  into: owned\n  at: shop.s\n  measure: x\n".to_string(),
        ..Project::default()
    }
}

#[test]
fn items_are_given_at_the_first_visit_with_room_for_two() {
    let model = rounds().build();
    let report = combos(&model, 1, 10, 10, 10);
    let found = &report.policies[0];
    assert_eq!(found.granted, 10);
    // Not at the first visit, where one more would fit but not two: the items
    // are held at two of the three.
    assert_eq!(alone(pair(found, "a", "b")), [2.0, 2.0]);
    assert_eq!(value(&pair(found, "a", "b").both), 4.0);
    assert_eq!(value(&pair(found, "a", "b").combo), 0.0);
    // One that does nothing is nothing, exactly.
    let other = pair(found, "a", "filler");
    assert_eq!(alone(other), [2.0, 0.0]);
    let nothing = other.alone.as_ref().unwrap()[1].clone();
    assert_eq!((nothing.low, nothing.high), (Some(0.0), Some(0.0)));
    assert_eq!(report.at.as_deref(), Some("shop.s"));
}

#[test]
fn a_run_that_never_gets_there_counts_only_for_what_is_held() {
    // The shop is full each time it is visited, or is never visited.
    let full = Project {
        nodes: "  a: { type: call, graph: shop, next: e }\n  e: { type: end }\n".to_string(),
        ..rounds()
    };
    let never = Project {
        nodes: "  a:
    type: chance
    outcomes: { go: { weight: 0, next: s }, stay: { weight: 1, next: e } }
  s: { type: call, graph: shop, next: e }
  e: { type: end }
"
        .to_string(),
        ..rounds()
    };
    for project in [full, never] {
        let model = project.build();
        // Without a screen, the report lists every pair. With it, none.
        let report = combos(&model, 1, 10, 10, 10);
        let found = &report.policies[0];
        assert_eq!((found.granted, &found.normal), (0, &None));
        assert_eq!(found.pairs.len(), 3);
        for pair in &found.pairs {
            assert_eq!(
                (&pair.combo, &pair.both, &pair.alone),
                (&None, &None, &None)
            );
        }
        assert_eq!(pair(found, "a", "b").held.runs, 0);
        let report = combos(&model, 1, 10, 10, 1);
        let found = &report.policies[0];
        assert_eq!(
            (report.screen, found.granted, found.pairs.len()),
            (10, 0, 0)
        );
        assert_eq!((&found.normal, found.could_miss), (&None, None));
    }
}

#[test]
fn only_runs_that_got_the_items_are_compared() {
    let project = Project {
        items: "a: { modifiers: [{ event: tick, do: [{ add: x, by: 1 }] }] }\nb: {}\nc: {}\n"
            .to_string(),
        nodes: "  a:
    type: chance
    outcomes:
      go: { weight: 30, next: s }
      stay: { weight: 70, next: e }
  s: { type: effect, do: [{ emit: tick }], next: e }
  e: { type: end }
"
        .to_string(),
        combos: "  into: owned\n  at: main.s\n  measure: x\n".to_string(),
        ..Project::default()
    };
    let model = project.build();
    let runs = 2000;
    let report = combos(&model, 1, runs, 10, 10);
    let found = &report.policies[0];
    common::near(found.granted, runs, 0.3);
    // 1 in every run that got it, not 0.3 of one.
    assert_eq!(alone(pair(found, "a", "b")), [1.0, 0.0]);
}

#[test]
fn held_counts_runs_that_held_both_at_once() {
    let project = Project {
        owned: "owned: { capacity: 4, start: { a: 1, c: 1 } }",
        items: "a: {}\nb: { tags: [b] }\nc: {}\n".to_string(),
        nodes: "  a: { type: chance, draw: { from: items, count: 1, weight: \"if(tagged(item, 'b'), 1, 0)\", into: owned }, next: b }
  b:
    type: chance
    outcomes:
      back: { weight: 1, next: again }
      no: { weight: 3, next: e }
  again: { type: effect, do: [{ set: x, to: 1 }], next: take }
  take: { type: chance, draw: { from: items, count: 1, weight: \"if(tagged(item, 'b'), 0, 1)\", into: owned, keep: true }, next: e }
  e: { type: end }
"
        .to_string(),
        ..Project::default()
    };
    let model = project.build();
    let runs = 4000;
    let report = combos(&model, 1, runs, 10, 10);
    let found = &report.policies[0];
    // All runs begin with a and c, which then make way for b.
    assert_eq!(pair(found, "a", "c").held.runs, runs);
    assert_eq!(pair(found, "a", "c").held.share, 1.0);
    // Some get a or c back beside b, but not both, which were never with b.
    let ab = pair(found, "a", "b").held.runs;
    let bc = pair(found, "b", "c").held.runs;
    let went_back = (0..runs)
        .filter(|&run| {
            let mut run = model.start(all(&model)[0], 1, run);
            run.finish().unwrap();
            common::number(&model, run.snapshot().state(), "x") == 1.0
        })
        .count() as u64;
    assert_eq!(ab + bc, went_back);
    assert!(ab > 0 && bc > 0, "{ab} {bc}");
    common::near(went_back, runs, 0.25);
    let held = &pair(found, "a", "b").held;
    assert!(held.low < held.share && held.share < held.high);
}

#[test]
fn items_are_new_copies_and_raise_no_event() {
    let project = Project {
        owned: "owned: { active: true, start: { old: 1 } }",
        items: "a:
  counters: { n: 5 }
  modifiers:
    - event: tick
      do: [{ add: item.n, by: 1 }, { add: x, by: \"item.n\" }]
    - event: bought
      do: [{ add: x, by: 100 }]
b: { counters: { m: 1 }, modifiers: [{ event: bought, do: [{ add: x, by: 100 }] }] }
old: {}
"
        .to_string(),
        nodes: "  a: { type: effect, do: [{ emit: tick }], next: b }
  b: { type: effect, do: [{ emit: tick }], next: e }
  e: { type: end }
"
        .to_string(),
        ..Project::default()
    };
    let model = project.build();
    let report = combos(&model, 1, 50, 10, 10);
    // 6 and then 7 in every arm and every run, and nothing for being bought.
    let found = pair(&report.policies[0], "a", "b");
    assert_eq!(alone(found), [13.0, 0.0]);
    assert_eq!(value(&found.both), 13.0);
}

#[test]
fn items_are_given_in_the_order_of_their_file() {
    let project = Project {
        items: "a: { modifiers: [{ event: tick, do: [{ set: x, to: \"x * 2\" }] }] }
b: { modifiers: [{ event: tick, do: [{ add: x, by: 1 }] }] }
"
        .to_string(),
        nodes: "  a: { type: effect, do: [{ set: x, to: 1 }, { emit: tick }], next: e }
  e: { type: end }
"
        .to_string(),
        ..Project::default()
    };
    let model = project.build();
    let report = combos(&model, 1, 1, 10, 10);
    // 2 * 1 + 1, against 1 without any.
    assert_eq!(value(&report.policies[0].pairs[0].both), 2.0);
    let names = ["b".to_string(), "a".to_string()];
    let trace = model.trace_granting(all(&model)[0], 1, 0, &names).unwrap();
    let first = &trace.steps[0].events[0].what;
    let What::Grant { items, to } = first else {
        panic!("{first:?}");
    };
    assert_eq!((items.join(" "), &to[..]), ("a b".to_string(), "owned"));
    // The grant is not logged again as a change of the collection.
    let changes = trace.steps.iter().flat_map(|step| &step.events);
    let changes = changes.filter(|e| matches!(e.what, What::Collection { .. }));
    assert_eq!(changes.count(), 0);
    assert_eq!(trace.ungiven, None);
}

#[test]
fn a_traced_run_is_given_what_fits() {
    let model = rounds().build();
    let policy = all(&model)[0];
    let given = |items: &[&str]| {
        let items: Vec<String> = items.iter().map(|&item| item.to_string()).collect();
        let trace = model.trace_granting(policy, 1, 0, &items).unwrap();
        let grant = |step: &Step| {
            step.events
                .iter()
                .any(|e| matches!(e.what, What::Grant { .. }))
        };
        (trace.steps.iter().position(grant), trace.ungiven)
    };
    // Two items first fit at the second visit of the shop. One item waits too.
    let second = given(&["a", "b"]).0.unwrap();
    assert_eq!(given(&["a"]).0, Some(second));
    assert!(second > 2, "{second}");
    // Three fit once the collection is empty, and four never.
    assert_eq!(given(&["a", "b", "a"]).0, Some(second));
    let (step, ungiven) = given(&["a", "b", "a", "b"]);
    assert_eq!(step, None);
    let ungiven = ungiven.unwrap();
    assert_eq!(
        (ungiven.at.as_deref(), &ungiven.into[..]),
        (Some("shop.s"), "owned")
    );
    let error = model.trace_granting(policy, 1, 0, &["c".to_string()]);
    assert_eq!(error.unwrap_err(), "no item called 'c'");
    let coin = common::build(&common::coinflip());
    let error = coin.trace_granting(None, 1, 0, &["a".to_string()]);
    let error = error.unwrap_err();
    assert!(error.contains("combos:\n  into: owned"), "{error}");
}

#[test]
fn mistakes_in_combos_are_named() {
    let tower = |lines: &str| Tower::new().edit("project.yaml", "  into: owned\n", lines);
    let field = |name: &str| format!("project.yaml: combos.{name}");
    let block = "project.yaml: combos";
    tower("  into: ownd\n").fails(&[(&field("into"), "no collection called 'ownd'")]);
    tower("  tag: blade\n").fails(&[(block, "'into'")]);
    tower("  into: owned\n  tag: blad\n").fails(&[(&field("tag"), "no tag called 'blad'")]);
    tower("  into: owned\n  tag: speed\n").fails(&[(
        &field("tag"),
        "needs at least two items to try, and there are 1",
    )]);
    tower("  into: owned\n  at: shop.stok\n")
        .fails(&[(&field("at"), "no node called 'shop.stok'")]);
    tower("  into: owned\n  measure: gold\n")
        .fails(&[(&field("measure"), "no metric called 'gold'")]);
    tower("  into: owned\n  measure: fight_margin\n").fails(&[(
        &field("measure"),
        "'measure' needs a metric at run_end, and 'fight_margin' is not",
    )]);
    tower("  into: owned\n  extra: 1\n").fails(&[(&field("extra"), "")]);

    let room = |owned: &str| Tower::new().edit("state.yaml", "capacity: 3,", &format!("{owned},"));
    room("capacity: 1").fails(&[(&field("into"), "two more do not fit")]);
    let held = "capacity: 3, lasts: campaign, start: { whetstone: 2 }";
    room(held).fails(&[(&field("into"), "with 2 at the start")]);
    assert!(
        room("capacity: 3, start: { whetstone: 1 }")
            .errors()
            .is_empty()
    );
    // With `at`, what fits is found out as the runs go.
    let lines = "  into: owned\n  at: shop.stock\n";
    let at = room("capacity: 1").edit("project.yaml", "  into: owned\n", lines);
    assert!(at.errors().is_empty());

    let without_win = |lines: &str| tower(lines).edit("project.yaml", "  win: win\n", "");
    without_win("  into: owned\n  measure: win\n")
        .fails(&[(&field("measure"), "'win' needs 'signals' with 'win'")]);
    // Without `win` it is `progress`.
    let project = without_win("  into: owned\n")
        .load()
        .into_project()
        .unwrap();
    let model = Model::new(&project, &common::registry()).unwrap();
    assert_eq!(model.combo_measures().unwrap().0, "floor_reached");
    let neither = Project {
        combos: "  into: owned\n".to_string(),
        ..Project::default()
    };
    let errors = neither.load().into_project().unwrap_err();
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(errors[0].to_string().contains("needs 'measure'"));
}

fn tower() -> Model {
    let project = Tower::new().load().into_project().unwrap();
    Model::new(&project, &common::registry()).unwrap()
}

#[test]
fn what_can_be_compared() {
    let model = tower();
    let (default, all) = model.combo_measures().unwrap();
    assert_eq!(default, "win");
    assert_eq!(all, ["win", "floor_reached", "gold_left", "final_margin"]);
    let plan = plan(None, 1, 10, 1);
    let asked = |measure: &str| {
        let settings = ComboSettings {
            measure: Some(measure.to_string()),
            ..settings(10, 10)
        };
        model.combos_report(&plan, &[model.policy("random")], &settings, |_| {})
    };
    assert_eq!(asked("gold_left").unwrap().measure.measure, "gold_left");
    let error = asked("fight_margin").unwrap_err().to_string();
    let expected = "no measure called 'fight_margin'; the project has: win, floor_reached, \
                    gold_left, final_margin";
    assert_eq!(error, expected);
    // A metric called `win` is not what `win` means.
    let project = Project {
        metrics: "x: { value: \"x\", at: run_end }\nwin: { value: \"1\", at: run_end }\n"
            .to_string(),
        ..Project::default()
    };
    assert_eq!(project.build().combo_measures().unwrap().1, ["x"]);
}

#[test]
fn the_same_on_any_number_of_threads() {
    let model = tower();
    let run = |threads| {
        let plan = plan(None, 5, 3000, threads);
        let report = model.combos_report(&plan, &all(&model), &settings(3000, 3), |_| {});
        report.unwrap()
    };
    assert_eq!(run(1), run(8));
}

/// Counts progress, and may ask to stop once there has been some.
struct Count {
    done: AtomicU64,
    stop: bool,
    stopped: AtomicBool,
}

impl Count {
    fn new(stop: bool) -> Self {
        Self {
            done: AtomicU64::new(0),
            stop,
            stopped: AtomicBool::new(false),
        }
    }
}

impl Observer for &Count {
    fn progress(&self, runs: u64) {
        self.done.fetch_add(runs, Ordering::Relaxed);
    }

    fn stopped(&self) -> bool {
        let stopped = self.stop && self.done.load(Ordering::Relaxed) > 0;
        self.stopped.fetch_or(stopped, Ordering::Relaxed);
        stopped
    }
}

#[test]
fn progress_ends_at_the_work_and_it_can_be_stopped() {
    let model = tower();
    let report = |model: &Model, runs, screen, top, counted: &Count| {
        let plan = plan(None, 1, runs, 2);
        model.combos_report(&plan, &all(model), &settings(screen, top), counted)
    };
    // Where no run gets the items.
    let none = Project {
        owned: "owned: { capacity: 1 }",
        combos: "  into: owned\n  at: main.a\n  measure: x\n".to_string(),
        ..Project::default()
    }
    .build();
    for (model, top, work) in [
        // 5 items: 16 runs in the screen, then at most 1 + min(5, 4) + 2.
        (&model, 2, 100 * 16 + 500 * 7),
        (&model, 10, 500 * 16),
        // 3 items: 7, then 1 + 2 + 1.
        (&none, 1, 100 * 7 + 500 * 4),
    ] {
        assert_eq!(model.combos_work(500, 100, top), Some(work));
        let counted = Count::new(false);
        report(model, 500, 100, top, &counted).unwrap();
        let policies = all(model).len() as u64;
        assert_eq!(counted.done.load(Ordering::Relaxed), work * policies);
    }
    let counted = Count::new(true);
    let stopped = report(&model, 1 << 40, 1 << 30, 2, &counted);
    assert_eq!(stopped.unwrap_err(), CombosError::Stopped);
    assert!(counted.stopped.into_inner());
    let too_many = report(&model, u64::MAX, 1, 2, &Count::new(false));
    assert_eq!(too_many.unwrap_err(), CombosError::TooManyRuns);
}

/// A project that fails where `formula` is 0, after a roll that leads there one
/// time in a hundred.
fn failing(formula: &str) -> Project {
    Project {
        nodes: format!(
            "  a:
    type: chance
    outcomes:
      fine: {{ weight: 99, next: e }}
      rare: {{ weight: 1, next: b }}
  b: {{ type: effect, do: [{{ set: y, to: \"1 / ({formula})\" }}], next: e }}
  e: {{ type: end }}
"
        ),
        items: "a: { tags: [a] }\nb: { tags: [b] }\nc: { tags: [c] }\n".to_string(),
        ..Project::default()
    }
}

#[test]
fn a_failed_run_says_what_it_was_given_and_how_to_see_it() {
    for (formula, given) in [
        // Without items, with one, and with the two of a pair.
        ("x", &[][..]),
        ("1 - count(owned, 'b')", &["b"]),
        ("2 - count(owned, 'b') - count(owned, 'c')", &["b", "c"]),
    ] {
        let model = failing(formula).build();
        // With a screen, which has another seed, and without one.
        for top in [1, 10] {
            let fail = |threads| {
                let plan = plan(None, 2, 5000, threads);
                let settings = settings(3000, top);
                let report = model.combos_report(&plan, &all(&model), &settings, |_| {});
                let Err(CombosError::Run(error)) = report else {
                    panic!("{report:?}");
                };
                *error
            };
            let error: ComboRunError = fail(1);
            assert_eq!(error, fail(8));
            assert_eq!(error.given, given, "{formula}");
            assert_eq!(error.screening, top == 1);
            assert_eq!(error.seed != 2, top == 1);
            assert!(error.run > 0, "{error}");
            let message = error.to_string();
            assert_eq!(message.contains("with seed"), top == 1, "{message}");
            // It is the first run that rolls there.
            let lowest = (0..)
                .find(|&run| {
                    let trace = model.trace(error.policy, error.seed, run, NonZeroU64::MIN);
                    trace.steps.iter().any(|step| step.node == "main.b")
                })
                .unwrap();
            assert_eq!(error.run, lowest);
            let trace = match &error.given[..] {
                [] => model.trace(error.policy, error.seed, error.run, NonZeroU64::MIN),
                given => model
                    .trace_granting(error.policy, error.seed, error.run, given)
                    .unwrap(),
            };
            assert_eq!(trace.error, Some(error.error.clone()));
        }
    }
}

#[test]
fn a_project_without_the_block_says_what_to_add() {
    let coin = common::build(&common::coinflip());
    let plan = plan(None, 1, 10, 1);
    let report = coin.combos_report(&plan, &[None], &settings(10, 10), |_| {});
    let error = report.unwrap_err();
    assert_eq!(error, CombosError::NoBlock);
    assert!(error.to_string().contains("combos:\n  into: owned"));
    assert_eq!(coin.combo_measures(), None);
    assert_eq!(coin.combos_work(1, 1, 1), None);
}
