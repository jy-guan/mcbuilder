//! Choice counts, and [`Model::options_report`].

mod common;

use std::num::NonZeroU64;
use std::sync::atomic::{AtomicU64, Ordering};

use mcbuilder_engine::module::{EffectCall, Input, Module, Use};
use mcbuilder_engine::project::Scalar;
use mcbuilder_engine::report::{
    ChoiceReport, OptionResult, OptionsError, OptionsReport, Report, ReportError, TestedChoice,
    TestedOption,
};
use mcbuilder_engine::runtime::{Model, Observer, Plan, PolicyId};
use mcbuilder_engine::{Registry, load};

use crate::common::{Tower, build, near, plan};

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

/// A project held in memory.
struct Project<'a> {
    limit: u32,
    /// The whole state file.
    state: &'a str,
    items: &'a str,
    /// Graphs after `main`.
    graphs: &'a [&'a str],
    /// The nodes of `main`, whose entry is `a`.
    nodes: &'a str,
    metrics: &'a str,
    /// Lines of `project.yaml`.
    signals: &'a str,
    policies: &'a str,
}

impl Default for Project<'_> {
    fn default() -> Self {
        Self {
            limit: 1000,
            state: "variables:\n  x: { type: number, start: 0 }\n",
            items: "",
            graphs: &[],
            nodes: "  a: { type: end }\n",
            metrics: "x: { value: \"x\", at: run_end }\n",
            signals: "",
            policies: "w: { type: random }\n",
        }
    }
}

impl Project<'_> {
    fn build(&self) -> Model {
        let more: Vec<String> = (0..self.graphs.len())
            .map(|i| format!("g{i}.yaml"))
            .collect();
        let graphs: String = more.iter().map(|file| format!(", {file}")).collect();
        let main = format!(
            "version: 1\nstart: main\nevents: [tick]\nlimits: {{ steps: {} }}\n{}\
             include: {{ state: state.yaml, items: items.yaml, graphs: [main.yaml{graphs}], \
             policies: policies.yaml, metrics: metrics.yaml }}\n",
            self.limit, self.signals
        );
        let mut registry = Registry::default();
        registry.register_module("roll", Roll);
        let loaded = load(&registry, |file| {
            Ok(match file {
                "project.yaml" => main.clone(),
                "state.yaml" => self.state.to_string(),
                "items.yaml" => self.items.to_string(),
                "policies.yaml" => self.policies.to_string(),
                "metrics.yaml" => self.metrics.to_string(),
                "main.yaml" => format!("id: main\nentry: a\nnodes:\n{}", self.nodes),
                _ => self.graphs[more.iter().position(|f| f == file).unwrap()].to_string(),
            })
        });
        Model::new(&loaded.into_project().unwrap(), &registry).unwrap()
    }
}

fn number(name: &str) -> String {
    format!("  {name}: {{ type: number, start: 0 }}\n")
}

fn variables(names: &[&str]) -> String {
    let names: String = names.iter().map(|name| number(name)).collect();
    format!("variables:\n{names}")
}

fn campaigns(seed: u64, players: u64, campaign: u64, threads: usize) -> Plan {
    Plan {
        campaign: NonZeroU64::new(campaign).unwrap(),
        ..plan(None, seed, players, threads)
    }
}

fn all(model: &Model) -> Vec<Option<PolicyId>> {
    model.policies().map(|name| model.policy(name)).collect()
}

fn options(model: &Model, plan: &Plan) -> OptionsReport {
    model.options_report(plan, &all(model), |_| {}).unwrap()
}

fn simulated(model: &Model, plan: &Plan) -> Report {
    model.report_policies(plan, &all(model), |_| {}).unwrap()
}

#[track_caller]
fn option<'a>(choice: &'a TestedChoice, name: Option<&str>) -> &'a TestedOption {
    let found = choice.options.iter().find(|o| o.option.as_deref() == name);
    found.unwrap_or_else(|| panic!("no option {name:?} at {}", choice.node))
}

#[track_caller]
fn result<'a>(
    report: &OptionsReport,
    choice: &'a TestedChoice,
    name: &str,
    measure: &str,
) -> &'a OptionResult {
    let index = report.measures.iter().position(|m| m.measure == measure);
    &option(choice, Some(name)).results[index.unwrap()]
}

#[track_caller]
fn close(found: f64, expected: f64) {
    assert!((found - expected).abs() < 1e-9, "{found} is not {expected}");
}

#[track_caller]
fn about(found: f64, expected: f64, within: f64) {
    assert!(
        (found - expected).abs() <= within,
        "{found} is not within {within} of {expected}"
    );
}

/// The counts of a node as numbers: runs, visits, open, and each option with
/// how often it was available and taken.
type Counted<'a> = (&'a str, u64, u64, u64, Vec<(Option<&'a str>, u64, u64)>);

fn counted(choice: &ChoiceReport) -> Counted<'_> {
    let options = choice
        .options
        .iter()
        .map(|o| (o.option.as_deref(), o.available, o.taken));
    (
        &choice.node,
        choice.runs,
        choice.visits,
        choice.open,
        options.collect(),
    )
}

fn counted_tests(choice: &TestedChoice) -> Counted<'_> {
    let options = choice
        .options
        .iter()
        .map(|o| (o.option.as_deref(), o.available, o.taken));
    (
        &choice.node,
        choice.runs,
        choice.visits,
        choice.open,
        options.collect(),
    )
}

/// Two copies of each of `a`, `b` and `c` in hand, and two turns. `a` can
/// always be played, `b` only in the second turn, and `c` has nothing to play.
fn turns(policies: &str) -> Model {
    let items = "a: { attrs: { v: 1 }, abilities: { play: { do: [{ add: x, by: 1 }] } } }
b: { attrs: { v: 2 }, abilities: { play: { if: \"n > 0\", do: [{ add: x, by: 1 }] } } }
c: { attrs: { v: 3 } }
";
    let state = format!(
        "{}collections:\n  hand: {{}}\n  used: {{}}\n",
        variables(&["x", "n"])
    );
    let nodes = "  a: { type: chance, draw: { from: items, count: 3, into: hand }, next: b }
  b: { type: chance, draw: { from: items, count: 3, into: hand, keep: \"true\" }, next: first }
  first: { type: call, graph: turn, next: again }
  again: { type: effect, do: [{ add: n, by: 1 }], next: second }
  second: { type: call, graph: turn, next: done }
  done: { type: end }
";
    let turn = "id: turn
entry: one
nodes:
  one:
    type: choice
    next: two
    options:
      first: {}
      gated: { if: \"n > 0\" }
      never: { if: \"n > 5\" }
  two:
    type: choice
    pick: { from: hand }
    do: [{ use: play }, { move: item, to: used }]
    next: out
    pass: out
  out: { type: end }
";
    Project {
        state: &state,
        items,
        graphs: &[turn],
        nodes,
        policies,
        ..Project::default()
    }
    .build()
}

const BOTH: &str = "w: { type: weighted, scores: {
  turn.one: { first: \"1\", gated: \"2\", never: \"9\" }, turn.two: { pick: \"item.v\", pass: \"0\" } } }
r: { type: random }
";

#[test]
fn counts_of_options_match_those_worked_out_by_hand() {
    let model = turns(BOTH);
    let runs = 2000;
    let plan = plan(None, 1, runs, 4);
    let report = simulated(&model, &plan);
    let choices = &report.policies[0].choices;
    // `first` is the only one the first time, which is not open. The second
    // time the higher score of `gated` wins.
    let one = (
        "turn.one",
        runs,
        2 * runs,
        runs,
        vec![
            (Some("first"), 2 * runs, runs),
            (Some("gated"), runs, runs),
            (Some("never"), 0, 0),
        ],
    );
    // `a` is taken in the first turn and `b`, which scores more, in the second.
    // `c` is never offered, and the two copies of an item are one option.
    let two = (
        "turn.two",
        runs,
        2 * runs,
        2 * runs,
        vec![
            (Some("a"), 2 * runs, runs),
            (Some("b"), runs, runs),
            (None, 2 * runs, 0),
        ],
    );
    assert_eq!(counted(&choices[0]), one);
    assert_eq!(counted(&choices[1]), two);

    // At random: each option of `one` half of the second time.
    let random = &report.policies[1].choices;
    let one = &random[0].options;
    assert_eq!((random[0].visits, random[0].open), (2 * runs, runs));
    assert_eq!(one[0].taken + one[1].taken, 2 * runs);
    near(one[1].taken, runs, 0.5);
    // Every copy and a pass are as likely as each other. With `a`, `a`, `b`, `b` in hand, the first
    // pick is `a` with 2/3. Then `a` has 1/4 and `b` 1/2 if one `a` is left, and 2/5 each if both
    // are.
    let two = &random[1].options;
    let a = 2.0 / 3.0 + (2.0 / 3.0 / 4.0 + 1.0 / 3.0 * 0.4);
    let b = 2.0 / 3.0 / 2.0 + 1.0 / 3.0 * 0.4;
    assert_eq!(two.iter().map(|o| o.taken).sum::<u64>(), 2 * runs);
    near(two[0].taken, 2 * runs, a / 2.0);
    near(two[1].taken, 2 * runs, b / 2.0);
    assert_eq!(random[1].open, 2 * runs);
}

#[test]
fn a_test_of_options_counts_as_a_run_does() {
    for (model, campaign) in [(turns(BOTH), 1), (turns(BOTH), 3)] {
        let plan = campaigns(7, 200, campaign, 4);
        let report = simulated(&model, &plan);
        let tested = options(&model, &plan);
        for (report, tested) in report.policies.iter().zip(&tested.policies) {
            let counts: Vec<_> = report.choices.iter().map(counted).collect();
            let found: Vec<_> = tested.choices.iter().map(counted_tests).collect();
            assert_eq!(counts, found);
            // One test of each node from each run.
            assert!(tested.choices.iter().all(|c| c.tests == 200 * campaign));
        }
    }
    let model = build(&Tower::new().load().into_project().unwrap());
    let plan = plan(None, 3, 300, 4);
    let report = simulated(&model, &plan);
    let tested = options(&model, &plan);
    for (report, tested) in report.policies.iter().zip(&tested.policies) {
        let counts: Vec<_> = report.choices.iter().map(counted).collect();
        let found: Vec<_> = tested.choices.iter().map(counted_tests).collect();
        assert_eq!(counts, found);
    }
}

#[test]
fn a_node_that_no_run_reaches_is_listed_with_zeros() {
    let nodes = "  a: { type: check, cases: [{ if: \"x > 0\", next: b }], else: c }
  b: { type: choice, options: { one: { next: c }, two: { next: c } } }
  c: { type: end }
";
    let model = Project {
        nodes,
        ..Project::default()
    }
    .build();
    let found = options(&model, &plan(None, 1, 10, 1));
    let choice = &found.policies[0].choices[0];
    let zeros = vec![(Some("one"), 0, 0), (Some("two"), 0, 0)];
    assert_eq!(counted_tests(choice), ("main.b", 0, 0, 0, zeros));
    assert_eq!((choice.tests, choice.own.len()), (0, 0));
    assert!(
        choice
            .options
            .iter()
            .all(|o| o.own.is_none() && o.results.is_empty())
    );
}

/// The policy takes `safe`, which wins 1 time in 5. `good` wins half the time.
fn best() -> Model {
    let nodes = "  a:
    type: choice
    options:
      safe: { do: [{ set: p, to: 0.2 }], next: roll }
      good: { do: [{ set: p, to: 0.5 }], next: roll }
  roll:
    type: chance
    outcomes:
      yes: { weight: \"p\", next: won }
      no: { weight: \"1 - p\", next: lost }
  won: { type: end, outcome: win }
  lost: { type: end, outcome: loss }
";
    let state = variables(&["p"]);
    Project {
        state: &state,
        nodes,
        metrics: "p: { value: \"p\", at: run_end }\n",
        signals: "signals: { win: win }\n",
        policies: "w: { type: weighted, scores: { main.a: { safe: \"1\", good: \"0\" } } }\n",
        ..Project::default()
    }
    .build()
}

#[test]
fn a_known_best_option_gives_the_calculated_difference() {
    let runs = 20_000;
    let report = options(&best(), &plan(None, 1, runs, 4));
    let measures: Vec<_> = report
        .measures
        .iter()
        .map(|m| (&*m.measure, m.of, m.kind))
        .collect();
    assert_eq!(
        measures,
        [("win", "outcome", "boolean"), ("p", "metric", "number")]
    );
    assert_eq!(report.progress, None);
    let choice = &report.policies[0].choices[0];
    assert_eq!(choice.tests, runs);
    let share = |found: f64, p: f64| near((found * runs as f64).round() as u64, runs, p);
    share(choice.own[0].mean, 0.2);
    close(choice.own[1].mean, 0.2);

    // The policy's own choice is exactly what it is.
    let safe = option(choice, Some("safe"));
    assert_eq!((safe.tests, safe.own), (runs, Some(1.0)));
    for result in &safe.results {
        let d = &result.difference;
        assert_eq!((d.difference, d.low, d.high), (0.0, Some(0.0), Some(0.0)));
    }
    close(safe.results[0].mean, choice.own[0].mean);
    assert_eq!(safe.results[0].highest, 0.0);

    // Both are rolled with one number, so `good` wins alone when it is from
    // 0.2 to 0.5, and never loses when `safe` wins.
    let good = result(&report, choice, "good", "win");
    assert_eq!(option(choice, Some("good")).own, Some(0.0));
    share(good.mean, 0.5);
    share(good.difference.difference, 0.3);
    share(good.highest, 0.3);
    close(good.difference.difference, good.mean - choice.own[0].mean);
    // The spread of 0 and 1 with 0.3, about.
    let error = (0.3f64 * 0.7 / runs as f64).sqrt();
    let (low, high) = (good.difference.low.unwrap(), good.difference.high.unwrap());
    about(good.difference.difference - low, 1.96 * error, 0.1 * error);
    about(high - good.difference.difference, 1.96 * error, 0.1 * error);
    let p = result(&report, choice, "good", "p");
    close(p.mean, 0.5);
    close(p.difference.difference, 0.3);
    close(p.difference.low.unwrap(), 0.3);
    assert_eq!(p.highest, 1.0);
}

/// A run goes on from each visit with even chances. `mark` makes the flips from
/// then on count in `z`.
#[test]
fn what_follows_does_not_depend_on_which_visit_was_picked() {
    let nodes = "  a:
    type: choice
    options:
      keep: { next: flip }
      mark: { do: [{ set: marked, to: 1 }], next: flip }
  flip:
    type: chance
    do: []
    outcomes:
      on: { weight: 1, do: [{ add: z, by: marked }, { add: flips, by: 1 }], next: a }
      off: { weight: 1, do: [{ add: z, by: marked }, { add: flips, by: 1 }], next: done }
  done: { type: end }
"
    .replace("    do: []\n", "");
    let state = variables(&["z", "marked", "flips"]);
    let model = Project {
        state: &state,
        nodes: &nodes,
        metrics: "z: { value: \"z\", at: run_end }\n\
                  reused: { value: \"(flips + 1) / 2\", at: run_end }\n",
        policies: "w: { type: weighted, scores: { main.a: { keep: \"1\", mark: \"0\" } } }\n",
        ..Project::default()
    }
    .build();
    let plan = plan(None, 1, 20_000, 4);
    let report = options(&model, &plan);
    let choice = &report.policies[0].choices[0];
    // From any visit there are 2 flips to come on average, with variance 2.
    let mark = result(&report, choice, "mark", "z");
    about(mark.mean, 2.0, 5.0 * (2.0f64 / 20_000.0).sqrt());
    close(mark.difference.difference, mark.mean);
    // With the run's own numbers, the continuation would be the rest of the
    // run. From a visit picked among L, that is (L + 1) / 2 flips on average,
    // and so 1.5 here, not 2.
    let run = simulated(&model, &plan);
    let reused = run.policies[0].metrics[1].all.mean.unwrap();
    about(reused, 1.5, 0.05);
}

#[test]
fn every_open_visit_is_as_likely_to_be_tested() {
    // Five visits, the last with only one option. `mark` records which visit
    // it was taken at.
    let nodes = "  a: { type: effect, do: [{ add: x, by: 1 }], next: b }
  b:
    type: choice
    next: c
    options:
      keep: {}
      mark: { if: \"x <= 4 and m == 0\", do: [{ set: m, to: x }] }
  c: { type: check, cases: [{ if: \"x < 5\", next: a }], else: done }
  done: { type: end }
";
    let state = variables(&["x", "m"]);
    let metrics: String = (1..=4)
        .map(|k| format!("at{k}: {{ value: \"m == {k}\", at: run_end }}\n"))
        .collect();
    let model = Project {
        state: &state,
        nodes,
        metrics: &metrics,
        policies: "w: { type: weighted, scores: { main.b: { keep: \"1\", mark: \"0\" } } }\n",
        ..Project::default()
    }
    .build();
    let runs = 20_000;
    let report = options(&model, &plan(None, 1, runs, 4));
    let choice = &report.policies[0].choices[0];
    assert_eq!((choice.visits, choice.open), (5 * runs, 4 * runs));
    assert_eq!(choice.tests, runs);
    for k in 1..=4 {
        let found = result(&report, choice, "mark", &format!("at{k}")).mean;
        near((found * runs as f64).round() as u64, runs, 0.25);
    }
}

#[test]
fn the_copy_tried_is_the_one_the_policy_would_take() {
    // Two copies of `a` in hand: the first has 10, the second 5.
    let items = "a:
  counters: { v: 0 }
  modifiers:
    - { event: tick, do: [{ add: item.v, by: 5 }] }
";
    let state = format!(
        "{}collections:\n  ready: {{ active: true }}\n",
        variables(&["got"])
    );
    let nodes = "  a: { type: chance, draw: { from: items, count: 1, into: ready }, next: b }
  b: { type: effect, do: [{ emit: tick }], next: c }
  c: { type: chance, draw: { from: items, count: 1, into: ready, keep: \"true\" }, next: d }
  d: { type: effect, do: [{ emit: tick }], next: e }
  e: { type: choice, pick: { from: ready }, do: [{ add: got, by: item.v }], next: f, pass: f }
  f: { type: end }
";
    let model = Project {
        state: &state,
        items,
        nodes,
        metrics: "got: { value: \"got\", at: run_end }\n",
        policies:
            "low: { type: weighted, scores: { main.e: { pick: \"-item.v\", pass: \"-100\" } } }
high: { type: weighted, scores: { main.e: { pick: \"item.v\", pass: \"0\" } } }
r: { type: random }
",
        ..Project::default()
    }
    .build();
    let runs = 6000;
    let report = options(&model, &plan(None, 1, runs, 4));
    let tried = |policy: usize| {
        let choice = &report.policies[policy].choices[0];
        let a = option(choice, Some("a"));
        (a.results[0].mean, a.own.unwrap())
    };
    assert_eq!(tried(0), (5.0, 1.0));
    assert_eq!(tried(1), (10.0, 1.0));
    // At random either copy, and it or a pass with 2 to 1.
    let (mean, own) = tried(2);
    about(mean, 7.5, 5.0 * 2.5 / (runs as f64).sqrt());
    near((own * runs as f64).round() as u64, runs, 2.0 / 3.0);
    let choice = &report.policies[2].choices[0];
    // The policy's own choice takes 10, 5 or nothing.
    about(choice.own[0].mean, 5.0, 5.0 * 4.1 / (runs as f64).sqrt());
    assert_eq!(option(choice, None).results[0].mean, 0.0);
}

#[test]
fn a_module_that_rolls_gives_every_option_the_same_numbers() {
    let nodes = "  a:
    type: choice
    options:
      one: { do: [{ module: roll }], next: b }
      two: { do: [{ module: roll }], next: b }
  b:
    type: chance
    outcomes:
      up: { weight: 1, do: [{ add: x, by: 1 }], next: done }
      down: { weight: 1, next: done }
  done: { type: end }
";
    for policies in [
        "w: { type: random }\n",
        "w: { type: weighted, scores: { main.a: { one: \"1\", two: \"0\" } } }\n",
    ] {
        let model = Project {
            nodes,
            policies,
            ..Project::default()
        }
        .build();
        let report = options(&model, &plan(None, 1, 1000, 4));
        let choice = &report.policies[0].choices[0];
        let [one, two] = ["one", "two"].map(|name| result(&report, choice, name, "x"));
        assert_eq!((one.mean, one.low), (two.mean, two.low));
        about(one.mean, 1.0, 0.1);
        for result in [one, two] {
            let d = &result.difference;
            assert_eq!((d.difference, d.low, d.high), (0.0, Some(0.0), Some(0.0)));
            assert_eq!(result.highest, 0.0);
        }
    }
}

#[test]
fn trials_leave_the_campaign_as_it_was() {
    let nodes = "  a: { type: effect, do: [{ add: total, by: 1 }], next: b }
  b:
    type: choice
    next: c
    options:
      keep: {}
      blow: { do: [{ set: total, to: 100 }] }
  c: { type: end }
";
    let state = "variables:\n  total: { type: number, start: 0, lasts: campaign }\n";
    let model = Project {
        state,
        nodes,
        metrics: "total: { value: \"total\", at: run_end }\n",
        policies: "w: { type: weighted, scores: { main.b: { keep: \"1\", blow: \"0\" } } }\n",
        ..Project::default()
    }
    .build();
    let report = options(&model, &campaigns(1, 100, 5, 4));
    let choice = &report.policies[0].choices[0];
    assert_eq!(choice.tests, 500);
    // Every player has the totals 1 to 5, so players do not differ at all,
    // while their runs do.
    let own = &choice.own[0];
    assert_eq!((own.mean, own.low, own.high), (3.0, Some(3.0), Some(3.0)));
    assert_eq!(result(&report, choice, "blow", "total").mean, 100.0);
    let apart = &result(&report, choice, "blow", "total").difference;
    assert_eq!((apart.difference, apart.low), (97.0, Some(97.0)));
}

/// `b` wins twice as often as `a` and gives twice as much. A player's skill is
/// 1 or 2, drawn once. So the truth for `b` is: it wins 0.6 of the time, 0.3
/// more than `a`, and gives 6, 3 more.
fn skilled() -> Model {
    let nodes = "  a: { type: check, cases: [{ if: \"skill == 0\", next: born }], else: pick }
  born:
    type: chance
    outcomes:
      low: { weight: 1, do: [{ set: skill, to: 1 }], next: pick }
      high: { weight: 1, do: [{ set: skill, to: 2 }], next: pick }
  pick:
    type: choice
    options:
      a: { do: [{ set: f, to: 1 }], next: die }
      b: { do: [{ set: f, to: 2 }], next: die }
  die:
    type: chance
    outcomes:
      one: { weight: 1, do: [{ set: m, to: \"f * skill\" }], next: roll }
      two: { weight: 1, do: [{ set: m, to: \"2 * f * skill\" }], next: roll }
      three: { weight: 1, do: [{ set: m, to: \"3 * f * skill\" }], next: roll }
  roll:
    type: chance
    outcomes:
      yes: { weight: \"0.2 * f * skill\", next: won }
      no: { weight: \"1 - 0.2 * f * skill\", next: lost }
  won: { type: end, outcome: win }
  lost: { type: end, outcome: loss }
";
    let state = format!(
        "variables:\n  skill: {{ type: number, start: 0, lasts: campaign }}\n{}{}",
        number("f"),
        number("m")
    );
    Project {
        state: &state,
        nodes,
        metrics: "m: { value: \"m\", at: run_end }\n",
        signals: "signals: { win: win }\n",
        policies: "w: { type: weighted, scores: { main.pick: { a: \"1\", b: \"0\" } } }\n",
        ..Project::default()
    }
    .build()
}

#[test]
fn intervals_of_options_hold_the_truth_about_19_times_in_20() {
    let model = skilled();
    let seeds = 400;
    for (players, campaign) in [(400, 1), (100, 5)] {
        let mut held = [0u64; 4];
        for seed in 0..seeds {
            let report = options(&model, &campaigns(seed, players, campaign, 4));
            let choice = &report.policies[0].choices[0];
            let win = result(&report, choice, "b", "win");
            let m = result(&report, choice, "b", "m");
            let holds = |low: Option<f64>, high: Option<f64>, truth: f64| {
                u64::from(low.unwrap() <= truth && truth <= high.unwrap())
            };
            held[0] += holds(m.low, m.high, 6.0);
            held[1] += holds(win.low, win.high, 0.6);
            held[2] += holds(m.difference.low, m.difference.high, 3.0);
            held[3] += holds(win.difference.low, win.difference.high, 0.3);
        }
        let shares = held.map(|held| held as f64 / seeds as f64);
        assert!(
            shares.iter().all(|share| (0.92..=0.98).contains(share)),
            "campaigns of {campaign}: {shares:?}"
        );
    }
}

#[test]
fn any_number_of_threads_gives_the_same_options() {
    let model = build(&Tower::new().load().into_project().unwrap());
    for campaign in [1, 4] {
        let one = options(&model, &campaigns(5, 1500 / campaign, campaign, 1));
        let eight = options(&model, &campaigns(5, 1500 / campaign, campaign, 8));
        assert_eq!(one, eight);
    }
}

#[test]
fn one_player_gives_no_interval_of_a_mean() {
    let report = options(&best(), &plan(None, 1, 1, 1));
    let choice = &report.policies[0].choices[0];
    assert_eq!((choice.own[1].low, choice.own[1].high), (None, None));
    let p = result(&report, choice, "good", "p");
    assert_eq!((p.low, p.difference.low), (None, None));
    let win = result(&report, choice, "good", "win");
    assert!(win.low.is_some() && win.difference.low.is_some());
    let safe = &result(&report, choice, "safe", "p").difference;
    assert_eq!((safe.difference, safe.low), (0.0, Some(0.0)));
}

/// Stops once asked more than a number of times.
struct Impatient {
    after: u64,
    asked: AtomicU64,
}

impl Observer for &Impatient {
    fn progress(&self, _: u64) {}

    fn stopped(&self) -> bool {
        self.asked.fetch_add(1, Ordering::Relaxed) >= self.after
    }
}

#[test]
fn a_test_of_options_can_be_stopped_between_trials() {
    let model = best();
    let policy = all(&model);
    let ask = |after| {
        let impatient = Impatient {
            after,
            asked: AtomicU64::new(0),
        };
        let found = model.options_report(&plan(None, 1, 10, 1), &policy, &impatient);
        (found, impatient.asked.into_inner())
    };
    // Before each run and before each of the two trials of each.
    let (found, asked) = ask(u64::MAX);
    assert!(found.is_ok());
    assert_eq!(asked, 30);
    for after in [0, 1, 2, 29] {
        let Err(OptionsError::Run(error)) = ask(after).0 else {
            panic!("not stopped after {after}");
        };
        assert_eq!(error.error, ReportError::Stopped);
    }
}

/// `bad` fails when `z` is 0, which half the runs have. The policy never takes
/// it.
#[test]
fn a_failing_trial_names_the_run_node_visit_and_option() {
    let nodes = "  a:
    type: chance
    outcomes:
      zero: { weight: 1, next: b }
      one: { weight: 7, do: [{ set: z, to: 1 }], next: b }
  b:
    type: choice
    options:
      keep: { next: c }
      bad: { do: [{ set: x, to: \"1 / z\" }], next: c }
  c: { type: end }
";
    let state = variables(&["x", "z"]);
    let model = Project {
        state: &state,
        nodes,
        policies: "w: { type: weighted, scores: { main.b: { keep: \"1\", bad: \"0\" } } }\n",
        ..Project::default()
    }
    .build();
    let zero = |run: u64| {
        let mut played = model.start(model.policy("w"), 4, run);
        played.finish().unwrap();
        model.variable(played.snapshot().state(), "z") == Some(Scalar::Number(0.0))
    };
    let first = (0..).find(|&run| zero(run)).unwrap();
    let plan = plan(None, 4, 5000, 1);
    // `mcb run` sees nothing wrong.
    simulated(&model, &plan);
    let one = model
        .options_report(&plan, &all(&model), |_| {})
        .unwrap_err();
    let OptionsError::Trial(error) = &one else {
        panic!("{one}");
    };
    assert_eq!(
        (
            error.run,
            &*error.node,
            error.visit,
            error.option.as_deref()
        ),
        (first, "main.b", 1, Some("bad"))
    );
    let message = one.to_string();
    let start = format!(
        "run {first} under policy 'w' failed after trying 'bad' at visit 1 of main.b: main.yaml:"
    );
    assert!(message.starts_with(&start), "{message}");
    for threads in [2, 8] {
        let plan = Plan {
            threads: std::num::NonZeroUsize::new(threads).unwrap(),
            ..plan
        };
        let found = model.options_report(&plan, &all(&model), |_| {});
        assert_eq!(found.unwrap_err(), one);
    }
}

#[test]
fn a_failing_run_is_reported_as_for_a_run() {
    let nodes = "  a: { type: choice, options: { one: { next: b }, two: { next: b } } }
  b: { type: end, do: [{ set: x, to: \"1 / x\" }] }
";
    let model = Project {
        nodes,
        ..Project::default()
    }
    .build();
    let plan = plan(None, 1, 100, 4);
    let run = model
        .report_policies(&plan, &all(&model), |_| {})
        .unwrap_err();
    let found = model
        .options_report(&plan, &all(&model), |_| {})
        .unwrap_err();
    assert_eq!(found, OptionsError::Run(run));
}

#[test]
fn the_step_limit_can_be_passed_after_an_option_only() {
    let nodes = "  a: { type: choice, options: { short: { next: c }, long: { next: b } } }
  b: { type: effect, do: [], next: c }
  c: { type: end }
";
    let model = Project {
        limit: 2,
        nodes,
        policies: "w: { type: weighted, scores: { main.a: { short: \"1\", long: \"0\" } } }\n",
        ..Project::default()
    }
    .build();
    let plan = plan(None, 1, 10, 4);
    simulated(&model, &plan);
    let error = model
        .options_report(&plan, &all(&model), |_| {})
        .unwrap_err();
    let OptionsError::Trial(error) = error else {
        panic!("{error}");
    };
    assert_eq!((error.run, error.option.as_deref()), (0, Some("long")));
    assert!(
        error.error.message.contains("limit of 2 steps"),
        "{}",
        error.error
    );
}

#[test]
fn something_must_be_measured() {
    let nodes = "  a: { type: choice, options: { one: { next: b }, two: { next: b } } }
  b: { type: end, outcome: win }
";
    let model = Project {
        nodes,
        metrics: "x: { value: \"x\", at: tick }\n",
        ..Project::default()
    }
    .build();
    assert!(!model.measures_options());
    let plan = plan(None, 1, 10, 1);
    let found = model.options_report(&plan, &all(&model), |_| {});
    assert_eq!(found, Err(OptionsError::NothingToMeasure));
    let message = OptionsError::NothingToMeasure.to_string();
    assert!(
        message.contains("run_end") && message.contains("`win`"),
        "{message}"
    );
}

#[test]
fn a_boolean_metric_is_typed_and_keeps_the_normal_interval() {
    let nodes = "  a:
    type: choice
    options:
      low: { next: b }
      high: { do: [{ set: x, to: 1 }], next: b }
  b: { type: end }
";
    let model = Project {
        nodes,
        metrics: "high: { value: \"x > 0\", at: run_end }\n",
        policies: "w: { type: weighted, scores: { main.a: { low: \"1\", high: \"0\" } } }\n",
        ..Project::default()
    }
    .build();
    let report = options(&model, &plan(None, 1, 10, 1));
    let measure = &report.measures[0];
    assert_eq!((measure.of, measure.kind), ("metric", "boolean"));
    let choice = &report.policies[0].choices[0];
    // As shares of 1, and without the width that a share's own interval has.
    let high = result(&report, choice, "high", "high");
    assert_eq!(
        (high.mean, high.low, high.high),
        (1.0, Some(1.0), Some(1.0))
    );
    let d = &high.difference;
    assert_eq!((d.difference, d.low, d.high), (1.0, Some(1.0), Some(1.0)));
}

#[test]
fn without_choice_nodes_there_is_nothing_to_list() {
    let model = Project::default().build();
    let report = options(&model, &plan(None, 1, 10, 1));
    assert!(report.policies[0].choices.is_empty());
    assert_eq!(report.measures.len(), 1);
}

#[test]
fn the_report_of_options_has_the_documented_shape() {
    let model = build(&Tower::new().load().into_project().unwrap());
    let report = options(&model, &plan(None, 1, 50, 2));
    let json = serde_json::to_value(report).unwrap();
    let keys = |value: &serde_json::Value| {
        let mut keys: Vec<String> = value.as_object().unwrap().keys().cloned().collect();
        keys.sort();
        keys.join(" ")
    };
    assert_eq!(
        keys(&json),
        "campaign measures policies progress project runs seed"
    );
    assert_eq!(keys(&json["measures"][0]), "measure of type");
    let policy = &json["policies"][1];
    assert_eq!(keys(policy), "choices policy");
    let choice = &policy["choices"][0];
    assert_eq!(keys(choice), "node open options own runs tests visits");
    assert_eq!(keys(&choice["own"][0]), "high low mean");
    let option = &choice["options"][0];
    assert_eq!(keys(option), "available option own results taken tests");
    let result = &option["results"][0];
    assert_eq!(keys(result), "difference high highest low mean");
    assert_eq!(keys(&result["difference"]), "difference high low");
}
