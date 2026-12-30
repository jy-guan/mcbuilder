//! Metrics, campaigns, reports and traces.

mod common;

use std::collections::BTreeMap;
use std::num::{NonZeroU64, NonZeroUsize};
use std::sync::atomic::{AtomicU64, Ordering};

use mcbuilder_engine::formula::State;
use mcbuilder_engine::project::Scalar;
use mcbuilder_engine::report::{ExactError, Report, ReportError};
use mcbuilder_engine::runtime::{
    Counters, Model, Observer, Plan, SimulateError, Trace, Unsolved, Value, What,
};
use mcbuilder_engine::{Registry, load};

use crate::common::{Tower, build, close, coinflip, example, near, plan};

/// A project held in memory. `files` adds to and replaces the defaults. These are a `project.yaml`
/// with the events `tick`, one graph `main` with entry `a`, and empty files of each other kind.
fn small(files: &[(&str, &str)]) -> Model {
    let mut all: BTreeMap<String, String> = BTreeMap::new();
    let main = "version: 1
start: main
events: [tick]
include:
  state: state.yaml
  items: items.yaml
  statuses: statuses.yaml
  graphs: main.yaml
  policies: policies.yaml
  metrics: metrics.yaml
";
    all.insert("project.yaml".to_string(), main.to_string());
    for file in ["items", "statuses", "policies", "metrics"] {
        all.insert(format!("{file}.yaml"), String::new());
    }
    all.insert(
        "state.yaml".to_string(),
        "variables:\n  x: { type: number, start: 0 }\n".to_string(),
    );
    for &(name, text) in files {
        let text = match name {
            "main.yaml" => format!("id: main\nentry: a\nnodes:\n{text}"),
            _ => text.to_string(),
        };
        all.insert(name.to_string(), text);
    }
    let registry = Registry::default();
    let loaded = load(&registry, |file| {
        all.get(file).cloned().ok_or("no such file".to_string())
    });
    let project = loaded.into_project().unwrap();
    Model::new(&project, &registry).unwrap()
}

fn campaigns(seed: u64, players: u64, campaign: u64, threads: usize) -> Plan {
    Plan {
        campaign: NonZeroU64::new(campaign).unwrap(),
        ..plan(None, seed, players, threads)
    }
}

fn report(model: &Model, plan: &Plan) -> Report {
    model.report(plan, |_| {}).unwrap()
}

/// Each record of one run, as metric, value and `by`.
fn records(model: &Model, run: u64) -> Vec<(String, f64, Option<f64>)> {
    let names: Vec<&str> = model.metrics().collect();
    let mut run = model.start(None, 1, run);
    run.finish().unwrap();
    let records = run.records().iter();
    records
        .map(|r| (names[r.metric].to_string(), r.value, r.by))
        .collect()
}

#[test]
fn metrics_are_recorded_at_their_events_and_at_the_end() {
    let model = small(&[
        (
            "main.yaml",
            "  a: { type: effect, do: [{ emit: tick }, { add: x, by: 1 }, { emit: tick }], next: b }
  b: { type: end, do: [{ add: x, by: 10 }] }
",
        ),
        (
            "metrics.yaml",
            "last: { value: \"x\", at: run_end }
ticked: { value: \"x\", at: tick, by: \"x > 0\" }
negated: { value: \"-x\", at: tick }
",
        ),
    ]);
    let found = records(&model, 0);
    let expected = [
        ("ticked", 0.0, Some(0.0)),
        ("negated", 0.0, None),
        ("ticked", 1.0, Some(1.0)),
        ("negated", -1.0, None),
        ("last", 11.0, None),
    ];
    let expected = expected.map(|(name, value, by)| (name.to_string(), value, by));
    assert_eq!(found, expected);
    // No -0 is recorded.
    assert!(found[1].1.is_sign_positive());
}

#[test]
fn a_metric_is_recorded_after_reactions_and_before_expiry() {
    let model = small(&[
        (
            "statuses.yaml",
            "buff:
  expires: { after: 1, event: tick }
  modifiers:
    - { event: tick, do: [{ add: x, by: 1 }] }
",
        ),
        (
            "main.yaml",
            "  a: { type: effect, do: [{ gain: buff }, { emit: tick }], next: b }
  b: { type: end }
",
        ),
        ("metrics.yaml", "seen: { value: \"x\", at: tick }\n"),
    ]);
    let trace = model.trace(None, 1, 0, NonZeroU64::MIN);
    let found: Vec<(u32, What)> = trace.steps[0]
        .events
        .iter()
        .map(|entry| (entry.depth, entry.what.clone()))
        .collect();
    let buff = || "buff".to_string();
    let number = Value::Number;
    let expected = vec![
        (
            0,
            What::Gained {
                status: buff(),
                left: 1,
            },
        ),
        (
            0,
            What::Event {
                event: "tick".to_string(),
            },
        ),
        (1, What::Status { status: buff() }),
        (
            2,
            What::Change {
                variable: "x".to_string(),
                from: number(0.0),
                to: number(1.0),
            },
        ),
        (
            1,
            What::Record {
                metric: "seen".to_string(),
                value: number(1.0),
                by: None,
            },
        ),
        (
            1,
            What::Counted {
                status: buff(),
                from: 1,
                to: 0,
            },
        ),
        (1, What::Ended { status: buff() }),
    ];
    assert_eq!(found, expected);
}

#[test]
fn recording_does_not_change_the_rolls() {
    let with = Tower::new();
    // The signals name metrics, so they go too.
    let text = &with.0["project.yaml"];
    let text = text[..text.find("signals:").unwrap()].to_string();
    let without = with.clone().set("project.yaml", &text).edit(
        "project.yaml",
        "  metrics: metrics.yaml\n",
        "",
    );
    let [with, without] = [with, without].map(|t| build(&t.load().into_project().unwrap()));
    for number in 0..200 {
        let policy = with.policy("big_spender");
        let mut one = with.start(policy, 5, number);
        let mut two = without.start(policy, 5, number);
        one.finish().unwrap();
        two.finish().unwrap();
        assert_eq!(one.snapshot(), two.snapshot());
        assert!(!one.records().is_empty());
        assert!(two.records().is_empty());
    }
}

/// Each run adds to `total`, which lasts a campaign, and to `x`, which does not. It also keeps one
/// more item in `kept`, and gains one stack.
fn keeping() -> Model {
    small(&[
        (
            "state.yaml",
            "variables:
  x: { type: number, start: 0 }
  total: { type: number, start: 0, lasts: campaign }
collections:
  offers: {}
  held: {}
  kept: { lasts: campaign }
",
        ),
        ("items.yaml", "coin: {}\n"),
        (
            "statuses.yaml",
            "buff: { expires: { after: 9, event: tick }, modifiers: [] }\n",
        ),
        (
            "policies.yaml",
            "take:
  type: weighted
  scores:
    main.b: { pick: \"1\", pass: \"0\" }
    main.d: { pick: \"1\", pass: \"0\" }
",
        ),
        (
            "main.yaml",
            "  a: { type: chance, draw: { from: items, count: 1, into: offers }, next: b }
  b: { type: choice, pick: { from: offers }, do: [{ move: item, to: kept }], next: c, pass: c }
  c: { type: chance, draw: { from: items, count: 1, into: offers }, next: d }
  d: { type: choice, pick: { from: offers }, do: [{ move: item, to: held }], next: e, pass: e }
  e: { type: effect, do: [{ add: x, by: 1 }, { add: total, by: 1 }, { gain: buff }], next: f }
  f: { type: end }
",
        ),
    ])
}

#[test]
fn a_campaign_keeps_only_what_lasts_one() {
    let model = keeping();
    let plan = Plan {
        policy: model.policy("take"),
        ..campaigns(1, 700, 3, 4)
    };
    let seen = model
        .simulate(
            &plan,
            Vec::new,
            |seen, run| {
                let state = run.snapshot().state();
                let value = |name| match model.variable(state, name) {
                    Some(Scalar::Number(n)) => n,
                    other => panic!("{other:?}"),
                };
                let held = |name| model.items(state, name).unwrap().count();
                let stacks = model.stacks(state, "buff").unwrap().count();
                let found = [value("x"), value("total")];
                let lengths = [held("held"), held("kept"), stacks];
                seen.push((run.snapshot().run(), found, lengths));
            },
            |seen, part| seen.extend(part),
            |_| {},
        )
        .unwrap();
    assert_eq!(seen.len(), 2100);
    for (place, (number, found, lengths)) in seen.into_iter().enumerate() {
        // Merged in order.
        assert_eq!(number, place as u64);
        let index = place % 3 + 1;
        assert_eq!(found, [1.0, index as f64]);
        assert_eq!(lengths, [1, index, 1]);
    }
}

#[test]
fn progress_counts_every_run() {
    let model = build(&coinflip());
    let done = std::sync::atomic::AtomicU64::new(0);
    for (players, campaign) in [(1, 1), (5000, 1), (7, 3000), (1500, 3)] {
        done.store(0, std::sync::atomic::Ordering::Relaxed);
        let plan = campaigns(1, players, campaign, 3);
        model
            .report(&plan, |runs| {
                done.fetch_add(runs, std::sync::atomic::Ordering::Relaxed);
            })
            .unwrap();
        assert_eq!(
            done.load(std::sync::atomic::Ordering::Relaxed),
            players * campaign
        );
    }
}

/// Lets `allowed` runs be played, then stops.
struct StopAfter {
    allowed: u64,
    asked: AtomicU64,
}

impl StopAfter {
    fn new(allowed: u64) -> Self {
        Self {
            allowed,
            asked: AtomicU64::new(0),
        }
    }
}

impl Observer for &StopAfter {
    fn progress(&self, _: u64) {}

    fn stopped(&self) -> bool {
        self.asked.fetch_add(1, Ordering::Relaxed) >= self.allowed
    }
}

#[test]
fn an_observer_stops_a_simulation_before_the_next_run() {
    let model = build(&coinflip());
    // Many chunks, and one campaign that is longer than the whole of the rest.
    for (players, campaign) in [(1 << 40, 1), (1, 1 << 40), (1 << 20, 3000)] {
        for threads in [1, 8] {
            for allowed in [0, 1, 1500] {
                let observer = StopAfter::new(allowed);
                let played = AtomicU64::new(0);
                let stopped = model.simulate(
                    &campaigns(1, players, campaign, threads),
                    || (),
                    |(), _| {
                        played.fetch_add(1, Ordering::Relaxed);
                    },
                    |(), ()| {},
                    &observer,
                );
                assert_eq!(stopped, Err(SimulateError::Stopped));
                assert_eq!(played.into_inner(), allowed);
            }
        }
    }
}

#[test]
fn a_stopped_report_is_no_report() {
    let model = build(&coinflip());
    let plan = campaigns(1, 5000, 1, 8);
    // Every run is played, and the stop is asked for only in the second report.
    let observer = StopAfter::new(7000);
    let error = model.report_policies(&plan, &[None, None], &observer);
    assert_eq!(error.unwrap_err().error, ReportError::Stopped);
    let observer = StopAfter::new(10);
    assert_eq!(model.report(&plan, &observer), Err(ReportError::Stopped));
    let observer = StopAfter::new(5000);
    assert_eq!(model.report(&plan, &observer), model.report(&plan, |_| {}));
}

#[test]
fn a_report_of_several_policies_joins_those_of_each() {
    let model = build(&coinflip());
    let plan = campaigns(1, 100, 1, 2);
    let done = AtomicU64::new(0);
    let both = model
        .report_policies(&plan, &[None, None], |runs| {
            done.fetch_add(runs, Ordering::Relaxed);
        })
        .unwrap();
    let one = model.report(&plan, |_| {}).unwrap();
    assert_eq!(both.policies, [one.policies.clone(), one.policies].concat());
    assert_eq!(done.into_inner(), 200);
}

/// Each run takes one of two sides, then records 3,000 values: whole numbers on
/// one side and halves on the other.
fn spread() -> Model {
    small(&[
        (
            "main.yaml",
            "  a:
    type: chance
    outcomes:
      whole: { weight: 1, next: b }
      half: { weight: 1, do: [{ set: x, to: 0.5 }], next: b }
  b: { type: effect, do: [{ add: x, by: 1 }, { emit: tick }], next: c }
  c: { type: check, cases: [{ if: \"x < 3000\", next: b }], else: d }
  d: { type: end }
",
        ),
        (
            "metrics.yaml",
            "seen: { value: \"x\", at: tick, by: \"x > 100\" }\n",
        ),
    ])
}

#[test]
fn bins_are_the_same_on_any_threads() {
    let model = spread();
    let one = report(&model, &plan(None, 1, 3000, 1));
    let metric = &one.policies[0].metrics[0];
    let bins = metric.all.bins.as_ref().unwrap();
    assert_eq!(bins.edges[1] - bins.edges[0], 100.0);
    let sum: f64 = bins.shares.iter().sum::<f64>() + bins.below + bins.above;
    close(sum, 1.0);
    // Only one of the two groups has more than 50 values.
    assert!(metric.by.iter().all(|by| by.summary.bins.is_some()));
    assert_eq!(report(&model, &plan(None, 1, 3000, 8)), one);
    let json = serde_json::to_value(&one).unwrap();
    let json = &json["policies"][0]["metrics"][0]["all"]["bins"];
    assert_eq!(
        json["edges"].as_array().unwrap().len(),
        bins.shares.len() + 1
    );
    assert_eq!(json["below"], 0.0);
    assert_eq!(json["above"], 0.0);
}

#[test]
fn policies_of_one_report_share_their_bins() {
    let tower = Tower::new().append(
        "metrics.yaml",
        "wide: { value: \"gold * 100 + score * 7 + floor\", at: run_end }\n",
    );
    let model = build(&tower.load().into_project().unwrap());
    let policies: Vec<_> = model.policies().map(|name| model.policy(name)).collect();
    let plan = plan(None, 1, 2000, 4);
    let all = model.report_policies(&plan, &policies, |_| {}).unwrap();
    let mut binned = 0;
    for index in 0..all.policies[0].metrics.len() {
        let edges: Vec<_> = all
            .policies
            .iter()
            .map(|p| p.metrics[index].all.bins.as_ref().map(|b| &b.edges))
            .collect();
        assert!(edges.windows(2).all(|pair| pair[0] == pair[1]), "{edges:?}");
        binned += u32::from(edges[0].is_some());
    }
    assert!(binned > 0);
}

#[test]
fn too_many_runs_to_number_are_refused() {
    let model = build(&coinflip());
    let plan = campaigns(1, u64::MAX / 2, 3, 1);
    assert_eq!(model.report(&plan, |_| {}), Err(ReportError::TooManyRuns));
}

/// Wins one run in five.
fn fifth() -> Model {
    small(&[(
        "main.yaml",
        "  a:
    type: chance
    outcomes:
      won: { weight: 1, next: b }
      lost: { weight: 4, next: c }
  b: { type: end, outcome: win }
  c: { type: end, outcome: loss }
",
    )])
}

#[test]
fn runs_until_the_first_follow_the_geometric_distribution() {
    // The chance of a win within k runs is 1 - 0.8^k. Some values: 0.2, 0.36, 0.488 and 0.59 at k =
    // 1 to 4, and 0.738 at 6. It is 0.79 at 7, 0.893 at 10, 0.945 at 13 and 0.956 at 14.
    let model = fifth();
    let long = report(&model, &campaigns(1, 20_000, 16, 4));
    let first = &long.policies[0].first[0];
    assert_eq!(first.outcome.as_deref(), Some("win"));
    let q = first.quantiles;
    assert_eq!(
        [q.p5, q.p25, q.p50, q.p75, q.p95],
        [Some(1), Some(2), Some(4), Some(7), Some(14)]
    );
    near(
        (first.reached * 20_000.0).round() as u64,
        20_000,
        1.0 - 0.8f64.powi(16),
    );
    let short = report(&model, &campaigns(1, 20_000, 10, 4));
    let first = &short.policies[0].first[0];
    assert_eq!(first.quantiles.p75, Some(7));
    assert_eq!(first.quantiles.p95, None);
    assert!(first.low < first.reached && first.reached < first.high);
    // Without campaigns there is nothing to wait for.
    assert!(
        report(&model, &campaigns(1, 100, 1, 1)).policies[0]
            .first
            .is_empty()
    );
}

/// The first run of a player decides how good they are. After it, they win 1 run in 5, or 4 in 5.
/// So half of all runs are wins, and the runs of one player are alike.
fn skilled() -> Model {
    small(&[
        (
            "state.yaml",
            "variables:\n  skill: { type: number, start: 0, lasts: campaign }\n",
        ),
        (
            "main.yaml",
            "  a: { type: check, cases: [{ if: \"skill == 0\", next: b }], else: c }
  b:
    type: chance
    outcomes:
      poor: { weight: 1, do: [{ set: skill, to: 1 }] }
      good: { weight: 1, do: [{ set: skill, to: 4 }] }
    next: c
  c:
    type: chance
    outcomes:
      won: { weight: \"skill\", next: win }
      lost: { weight: \"5 - skill\", next: loss }
  win: { type: end, outcome: win }
  loss: { type: end, outcome: loss }
",
        ),
        (
            "metrics.yaml",
            "won: { value: \"skill > 0\", at: run_end }
margin: { value: \"skill\", at: run_end }
",
        ),
    ])
}

#[test]
fn intervals_allow_for_runs_of_one_player_being_alike() {
    let model = skilled();
    let seeds = 200;
    let (mut shares, mut means) = (0, 0);
    for seed in 0..seeds {
        let report = report(&model, &campaigns(seed, 100, 10, 2));
        let policy = &report.policies[0];
        let win = &policy.outcomes[0];
        shares += u32::from(win.low <= 0.5 && 0.5 <= win.high);
        // Independent runs would give a half width of 0.031. These players give about 0.066.
        assert!(win.high - win.low > 0.09, "{win:?}");
        // `skill` is 1 or 4, equally often.
        let skill = &policy.metrics[1].all;
        means += u32::from(skill.low.unwrap() <= 2.5 && 2.5 <= skill.high.unwrap());
    }
    for covered in [shares, means] {
        // 95% of 200, give or take 3 standard errors of 3.
        assert!((181..=199).contains(&covered), "{covered} of {seeds}");
    }
}

#[test]
fn one_player_gives_no_interval_for_a_mean() {
    let report = report(&skilled(), &campaigns(1, 1, 5, 1));
    let all = &report.policies[0].metrics[0].all;
    assert_eq!((all.count, all.low, all.high), (5, None, None));
    assert_eq!(all.mean, Some(1.0));
    let outcome = &report.policies[0].outcomes[0];
    assert!(outcome.low < outcome.share || outcome.share == 0.0);
}

#[test]
fn reports_are_the_same_on_any_threads() {
    let model = build(&Tower::new().load().into_project().unwrap());
    let skilled = skilled();
    // 1, 2 and 3 chunks of runs.
    for (players, campaign) in [(900, 1), (1500, 1), (2100, 1)] {
        let plan = Plan {
            policy: model.policy("random"),
            ..campaigns(2, players, campaign, 1)
        };
        let one = report(&model, &plan);
        for threads in [2, 8] {
            let plan = Plan {
                threads: NonZeroUsize::new(threads).unwrap(),
                ..plan
            };
            assert_eq!(report(&model, &plan), one, "{players} on {threads}");
        }
    }
    // 7 and 9 chunks, of 341 players, and 5 of one player each.
    for (players, campaign) in [(2_100, 3), (2_800, 3), (5, 1500)] {
        let one = report(&skilled, &campaigns(2, players, campaign, 1));
        for threads in [2, 8] {
            let many = report(&skilled, &campaigns(2, players, campaign, threads));
            assert_eq!(many, one, "{players} on {threads}");
        }
    }
}

#[test]
fn a_report_of_one_certain_run_has_each_statistic() {
    let model = small(&[
        (
            "main.yaml",
            "  a: { type: effect, do: [{ set: x, to: -3 }, { emit: tick }, { set: x, to: 0 }, { emit: tick }, { set: x, to: 1e300 }, { emit: tick }], next: b }
  b: { type: end }
",
        ),
        ("metrics.yaml", "seen: { value: \"x\", at: tick }\n"),
    ]);
    let report = report(&model, &plan(None, 1, 2, 1));
    let all = &report.policies[0].metrics[0].all;
    assert_eq!(all.count, 6);
    assert_eq!((all.min, all.max), (Some(-3.0), Some(1e300)));
    assert_eq!(all.quantiles.p50, Some(0.0));
    assert_eq!(all.quantiles.p95, Some(1e300));
    let values = all.values.as_ref().unwrap();
    let found: Vec<f64> = values.iter().map(|v| v.value).collect();
    assert_eq!(found, [-3.0, 0.0, 1e300]);
    close(values[0].share, 1.0 / 3.0);
    let mean = all.mean.unwrap();
    assert!((mean / (1e300 / 3.0) - 1.0).abs() < 1e-12);
    // The squares are too large, and so is written as null.
    assert_eq!(all.sd, Some(f64::INFINITY));
    let json = serde_json::to_value(&report).unwrap();
    assert!(json["policies"][0]["metrics"][0]["all"]["sd"].is_null());
    assert_eq!(
        json["policies"][0]["outcomes"][0]["outcome"],
        serde_json::Value::Null
    );
}

#[test]
fn groups_sort_by_their_type() {
    let model = small(&[
        (
            "state.yaml",
            "variables:
  x: { type: number, start: 0 }
  name: { type: text, values: [zed, ann], start: zed }
",
        ),
        (
            "main.yaml",
            "  a: { type: effect, do: [{ set: x, to: 2 }, { emit: tick }, { set: x, to: -1 }, { set: name, to: \"'ann'\" }, { emit: tick }], next: b }
  b: { type: end }
",
        ),
        (
            "metrics.yaml",
            "number: { value: \"x\", at: tick, by: \"x\" }
truth: { value: \"x\", at: tick, by: \"x > 0\" }
text: { value: \"x\", at: tick, by: \"name\" }
",
        ),
    ]);
    let report = report(&model, &plan(None, 1, 1, 1));
    let groups: Vec<Vec<Value>> = report.policies[0]
        .metrics
        .iter()
        .map(|metric| metric.by.iter().map(|by| by.group.clone()).collect())
        .collect();
    let text = |t: &str| Value::Text(t.to_string());
    assert_eq!(groups[0], [Value::Number(-1.0), Value::Number(2.0)]);
    assert_eq!(groups[1], [Value::Boolean(false), Value::Boolean(true)]);
    assert_eq!(groups[2], [text("ann"), text("zed")]);
}

/// `tick` is raised with `x` from 1 to `most`, grouped by it.
fn grouped(most: u32) -> Model {
    let nodes = format!(
        "  a: {{ type: effect, do: [{{ add: x, by: 1 }}, {{ emit: tick }}], next: b }}
  b: {{ type: check, cases: [{{ if: \"x < {most}\", next: a }}], else: c }}
  c: {{ type: end }}
"
    );
    small(&[
        ("main.yaml", &nodes),
        (
            "metrics.yaml",
            "seen: { value: \"x\", at: tick, by: \"x\" }\n",
        ),
    ])
}

#[test]
fn more_than_1000_groups_are_an_error() {
    let fits = report(&grouped(1000), &plan(None, 1, 3, 2));
    let metric = &fits.policies[0].metrics[0];
    assert_eq!(metric.by.len(), 1000);
    assert_eq!(metric.all.values, None);
    let model = grouped(1001);
    let failed = |threads| model.report(&plan(None, 1, 1100, threads), |_| {});
    let Err(ReportError::Groups(error)) = failed(1) else {
        panic!("no error");
    };
    assert_eq!((&*error.file, &*error.path), ("metrics.yaml", "seen.by"));
    assert_eq!(failed(8), Err(ReportError::Groups(error)));
}

#[test]
fn a_failing_metric_stops_the_run_but_not_quietly() {
    let model = small(&[
        ("main.yaml", "  a: { type: end }\n"),
        ("metrics.yaml", "seen: { value: \"1 / x\", at: run_end }\n"),
    ]);
    let Err(ReportError::Failed(failure)) = model.report(&plan(None, 1, 10, 2), |_| {}) else {
        panic!("no failure");
    };
    assert_eq!(failure.run, 0);
    assert_eq!(failure.error.message, "division by zero");
    assert_eq!(failure.error.path, "seen.value");
    let exact = model.report_exact(None, 10, |_| {});
    let Err(ExactError::Unsolved(Unsolved::Failed(error))) = exact else {
        panic!("{exact:?}");
    };
    assert_eq!(error, failure.error);
    let trace = model.trace(None, 1, 0, NonZeroU64::MIN);
    assert_eq!(trace.error, Some(failure.error));
    assert_eq!(trace.end, None);
}

/// The shop example with metrics on what a run ends with.
fn shop() -> Model {
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/shop");
    let registry = Registry::default();
    let loaded = load(&registry, |file| {
        if file == "metrics.yaml" {
            return Ok("gold: { value: \"coins\", at: run_end }
owned: { value: \"count(shelf)\", at: run_end, by: \"count(shelf) > 1\" }
"
            .to_string());
        }
        let text = std::fs::read_to_string(format!("{root}/{file}")).map_err(|e| e.to_string())?;
        Ok(match file {
            "project.yaml" => text.replace("include:\n", "include:\n  metrics: metrics.yaml\n"),
            _ => text,
        })
    });
    let project = loaded.into_project().unwrap();
    Model::new(&project, &registry).unwrap()
}

#[test]
fn simulated_metrics_agree_with_exact_ones() {
    let model = shop();
    let runs = 40_000;
    for name in ["random", "priciest", "cheapest"] {
        let policy = model.policy(name);
        let exact = model.report_exact(policy, 1000, |_| {}).unwrap();
        let found = report(&model, &plan(policy, 1, runs, 4));
        let (exact, found) = (&exact.policies[0], &found.policies[0]);
        for (exact, found) in exact.outcomes.iter().zip(&found.outcomes) {
            near(found.runs, runs, exact.share.min(1.0));
        }
        assert_eq!(exact.metrics.len(), 2);
        for (exact, found) in exact.metrics.iter().zip(&found.metrics) {
            let (e, f) = (&exact.all, &found.all);
            let error = e.sd.unwrap() / (runs as f64).sqrt();
            assert!((e.mean.unwrap() - f.mean.unwrap()).abs() <= 5.0 * error + 1e-12);
            assert_eq!((e.min, e.max, e.quantiles), (f.min, f.max, f.quantiles));
            let (e, f) = (e.values.as_ref().unwrap(), f.values.as_ref().unwrap());
            assert_eq!(e.len(), f.len());
            for (e, f) in e.iter().zip(f) {
                assert_eq!(e.value, f.value);
                near(
                    (f.share * runs as f64).round() as u64,
                    runs,
                    e.share.min(1.0),
                );
            }
            let groups = |share: &[Option<f64>]| share.iter().flatten().sum::<f64>();
            let covered: Vec<_> = exact.by.iter().map(|by| by.share).collect();
            if !covered.is_empty() {
                close(groups(&covered), 1.0);
            }
        }
    }
}

#[test]
fn tower_reports_win_as_often_as_the_exact_chances() {
    let model = build(&Tower::new().load().into_project().unwrap());
    // From `mcb exact examples/tower --most 100000000`.
    for (name, chance) in [
        ("random", 0.020_928_0),
        ("big_spender", 0.112_829_7),
        ("combo_seeker", 0.033_237_0),
    ] {
        let runs = 30_000;
        let report = report(&model, &plan(model.policy(name), 1, runs, 8));
        near(report.policies[0].outcomes[0].runs, runs, chance);
    }
}

#[test]
fn reports_have_the_documented_shape() {
    let model = build(&Tower::new().load().into_project().unwrap());
    let plan = Plan {
        policy: model.policy("big_spender"),
        ..campaigns(1, 20, 5, 1)
    };
    let json = serde_json::to_value(report(&model, &plan)).unwrap();
    let keys = |value: &serde_json::Value| {
        let mut keys: Vec<String> = value.as_object().unwrap().keys().cloned().collect();
        keys.sort();
        keys.join(" ")
    };
    assert_eq!(
        keys(&json),
        "campaign gaps policies project runs seed signals"
    );
    assert_eq!(json["runs"], 100);
    let policy = &json["policies"][0];
    assert_eq!(
        keys(policy),
        "choices ends first metrics outcomes policy signals"
    );
    let choice = &policy["choices"][0];
    assert_eq!(keys(choice), "node open options runs visits");
    assert_eq!(keys(&choice["options"][0]), "available option taken");
    let names = "margin near power progress win";
    assert_eq!(keys(&json["signals"]), names);
    let signals = &policy["signals"];
    assert_eq!(keys(signals), "losses waits wall");
    assert_eq!(keys(&signals["losses"]), "margin near");
    assert_eq!(keys(&signals["losses"]["near"]), "high low runs share");
    let row = "high low reached reached_share share stopped value";
    assert_eq!(keys(&signals["wall"][0]), row);
    let waits = "count cut_off longest quantiles";
    assert_eq!(keys(&signals["waits"]), waits);
    assert_eq!(keys(&policy["outcomes"][0]), "high low outcome runs share");
    assert_eq!(keys(&policy["ends"][0]), "high low node outcome runs share");
    let first = &policy["first"][0];
    assert_eq!(keys(first), "high low outcome players quantiles reached");
    assert_eq!(keys(&first["quantiles"]), "0.05 0.25 0.5 0.75 0.95");
    let metric = &policy["metrics"][2];
    assert_eq!(keys(metric), "all at by metric outcomes type");
    assert_eq!(
        (&metric["at"], &metric["type"]),
        (&"fight_end".into(), &"number".into())
    );
    let summary = "bins count high low max mean min quantiles sd values";
    assert_eq!(keys(&metric["all"]), summary);
    let by = &metric["by"][0];
    assert_eq!(
        keys(by),
        "bins count group high low max mean min quantiles sd values"
    );
    assert_eq!(by["group"], 1.0);
    assert_eq!(
        keys(&policy["metrics"][0]["outcomes"][0]),
        "bins count high low max mean min outcome quantiles sd values"
    );

    let shop = shop();
    let exact = shop
        .report_exact(shop.policy("random"), 1000, |_| {})
        .unwrap();
    let json = serde_json::to_value(exact).unwrap();
    assert_eq!(keys(&json), "policies project");
    let policy = &json["policies"][0];
    assert_eq!(
        keys(policy),
        "ends metrics outcomes policy states unfinished"
    );
    assert_eq!(keys(&policy["outcomes"][0]), "outcome share");
    assert_eq!(keys(&policy["ends"][0]), "node outcome share");
    let metric = &policy["metrics"][1];
    assert_eq!(keys(&metric["all"]), "max mean min quantiles sd values");
    assert_eq!(
        keys(&metric["by"][0]),
        "group max mean min quantiles sd share values"
    );
    assert_eq!(
        keys(&metric["outcomes"][0]),
        "max mean min outcome quantiles sd share values"
    );
}

#[test]
fn the_solver_reports_how_far_it_got() {
    let model = shop();
    let mut calls = Vec::new();
    let start = model.start(model.policy("random"), 0, 0).into_snapshot();
    let solution = model
        .solve_with(start, 1000, |states| calls.push(states))
        .unwrap();
    assert_eq!(calls, [solution.states]);
}

/// What each collection holds: each copy's item and counters.
type Held = BTreeMap<String, Vec<(String, Counters)>>;

/// The copies of a list in a trace, whose counters are left out if none has any.
fn copies(items: &[String], counters: &[Counters]) -> Vec<(String, Counters)> {
    assert!(counters.is_empty() || counters.len() == items.len());
    let counters = counters.iter().cloned();
    let counters = counters.chain(std::iter::repeat_with(Counters::default));
    items.iter().cloned().zip(counters).collect()
}

/// The values of the variables and collections after the changes of a trace,
/// from those a run starts with.
fn replayed(trace: &Trace) -> (BTreeMap<String, Value>, Held) {
    let mut variables = BTreeMap::new();
    let mut collections: Held = trace
        .start
        .iter()
        .map(|(name, items)| {
            let counters = trace.start_counters.get(name);
            let counters = counters.map_or(&[][..], Vec::as_slice);
            (name.clone(), copies(items, counters))
        })
        .collect();
    for entry in trace.steps.iter().flat_map(|step| &step.events) {
        match &entry.what {
            What::Change { variable, from, to } => {
                let held = variables.insert(variable.clone(), to.clone());
                assert!(held.is_none_or(|held| held == *from), "{variable}");
            }
            What::Collection {
                collection,
                from,
                to,
                from_counters,
                to_counters,
            } => {
                let held = collections.insert(collection.clone(), copies(to, to_counters));
                let from = copies(from, from_counters);
                assert!(held.is_none_or(|held| held == from), "{collection}");
            }
            What::Counter {
                collection,
                index,
                item,
                counter,
                from,
                to,
            } => {
                let (name, counters) = &mut collections.get_mut(collection).unwrap()[*index];
                assert_eq!(name, item);
                let mut counters = counters.0.iter_mut();
                let (_, value) = counters.find(|(name, _)| name == counter).unwrap();
                assert_eq!(value, from);
                *value = *to;
            }
            What::Draw {
                into,
                kept,
                items,
                counters,
                ..
            } => {
                let held = collections.entry(into.clone()).or_default();
                held.truncate(*kept);
                held.extend(copies(items, counters));
            }
            _ => {}
        }
    }
    (variables, collections)
}

/// Asserts that a trace, followed step by step, gives what a collection holds.
#[track_caller]
fn followed(model: &Model, state: &State, collection: &str, held: &[(String, Counters)]) {
    let names = model.items(state, collection).unwrap();
    let counters = model.counters(state, collection).unwrap();
    let found: Vec<(String, Counters)> = names
        .zip(counters)
        .map(|(name, counters)| {
            let counters = counters.into_iter();
            let counters = counters.map(|(name, value)| (name.to_string(), value));
            (name.to_string(), Counters(counters.collect()))
        })
        .collect();
    assert_eq!(found, held, "{collection}");
}

#[test]
fn a_trace_is_the_run_that_is_simulated() {
    let project = Tower::with_modules().load().into_project().unwrap();
    let model = Model::new(&project, &common::registry()).unwrap();
    let campaign = NonZeroU64::new(5).unwrap();
    for name in ["random", "big_spender", "combo_seeker"] {
        let policy = model.policy(name);
        let plan = Plan {
            policy,
            campaign,
            ..plan(None, 9, 8, 2)
        };
        let runs = model
            .simulate(
                &plan,
                Vec::new,
                |runs, run| runs.push((run.snapshot().clone(), run.records().to_vec())),
                |runs, part| runs.extend(part),
                |_| {},
            )
            .unwrap();
        for (number, (snapshot, records)) in runs.iter().enumerate() {
            let trace = model.trace(policy, 9, number as u64, campaign);
            assert_eq!(trace.error, None);
            assert_eq!(trace.steps.len(), snapshot.steps() as usize);
            let end = snapshot.end().unwrap();
            assert_eq!(trace.end.as_deref(), Some(model.name(end).1));
            let recorded = trace
                .steps
                .iter()
                .flat_map(|step| &step.events)
                .filter(|entry| matches!(entry.what, What::Record { .. }))
                .count();
            assert_eq!(recorded, records.len());
            let (variables, collections) = replayed(&trace);
            for (variable, value) in variables {
                let found = match model.variable(snapshot.state(), &variable).unwrap() {
                    Scalar::Number(n) => Value::Number(n),
                    Scalar::Boolean(b) => Value::Boolean(b),
                    Scalar::Text(t) => Value::Text(t),
                };
                assert_eq!(found, value, "run {number}: {variable}");
            }
            for (collection, items) in collections {
                followed(&model, snapshot.state(), &collection, &items);
            }
        }
    }
}

/// Abilities, moves of everything and draws from a pile among them.
#[test]
fn a_trace_of_the_deck_can_be_followed() {
    let model = build(&example("deck").into_project().unwrap());
    let collections = [
        "deck", "hand", "discard", "spent", "rewards", "powers", "charms",
    ];
    for policy in ["random", "attacker", "careful"] {
        let policy = model.policy(policy);
        for number in 0..200 {
            let trace = model.trace(policy, 4, number, NonZeroU64::MIN);
            assert_eq!(trace.error, None);
            let mut run = model.start(policy, 4, number);
            run.finish().unwrap();
            let state = run.snapshot().state();
            let (_, held) = replayed(&trace);
            for name in collections {
                followed(
                    &model,
                    state,
                    name,
                    held.get(name).map_or(&[], Vec::as_slice),
                );
            }
        }
    }
}

/// Copies with counters, changed in place, moved and drawn.
#[test]
fn a_trace_follows_each_copy() {
    let model = small(&[
        (
            "state.yaml",
            "variables:
  x: { type: number, start: 0 }
collections:
  deck: { start: { c: 3 } }
  hand: {}
  out: { active: true }
",
        ),
        (
            "items.yaml",
            "c:
  counters: { n: 0 }
  modifiers: [{ event: tick, if: \"item.n < 9\", do: [{ add: item.n, by: 1 }] }]
  abilities:
    play: { do: [{ add: item.n, by: 3 }, { move: item, to: out }, { emit: tick }] }
",
        ),
        ("policies.yaml", "r: { type: random }\n"),
        (
            "main.yaml",
            "  a: { type: chance, draw: { from: deck, into: hand, count: 2, keep: true }, next: b }
  b: { type: choice, pick: { from: hand }, do: [{ use: play }], next: c, pass: c }
  c: { type: effect, do: [{ add: x, by: 1 }, { move: all, from: out, to: deck }], next: d }
  d: { type: check, cases: [{ if: \"x < 6\", next: a }], else: e }
  e: { type: end }
",
        ),
    ]);
    let policy = model.policy("r");
    for number in 0..100 {
        let trace = model.trace(policy, 4, number, NonZeroU64::MIN);
        assert_eq!(trace.error, None);
        let mut run = model.start(policy, 4, number);
        run.finish().unwrap();
        let (_, held) = replayed(&trace);
        for name in ["deck", "hand", "out"] {
            let held = held.get(name).map_or(&[][..], Vec::as_slice);
            followed(&model, run.snapshot().state(), name, held);
        }
    }
}

#[test]
fn a_trace_leads_up_to_the_error() {
    let model = small(&[
        (
            "state.yaml",
            "variables:\n  x: { type: number, start: 0 }\n  n: { type: number, start: 0, lasts: campaign }\n",
        ),
        (
            "main.yaml",
            "  a: { type: effect, do: [{ add: n, by: 1 }], next: b }
  b: { type: effect, do: [{ add: x, by: 5 }, { set: x, to: \"x / (3 - n)\" }], next: c }
  c: { type: end }
",
        ),
    ]);
    let campaign = NonZeroU64::new(10).unwrap();
    let fine = model.trace(None, 1, 1, campaign);
    assert_eq!(
        (fine.run, &fine.error, fine.end.as_deref()),
        (1, &None, Some("c"))
    );
    // The third run of the player fails, so later ones are never reached.
    for asked in [2, 7] {
        let failed = model.trace(None, 1, asked, campaign);
        assert_eq!(failed.run, 2);
        assert_eq!(failed.error.as_ref().unwrap().message, "division by zero");
        assert_eq!(failed.steps.len(), 2);
        assert_eq!(failed.steps[1].node, "main.b");
        let change = What::Change {
            variable: "x".to_string(),
            from: Value::Number(0.0),
            to: Value::Number(5.0),
        };
        assert_eq!(failed.steps[1].events[0].what, change);
        assert_eq!(failed.end, None);
    }
}

#[test]
fn an_example_without_policies_reports_one() {
    let model = build(&example("coinflip").into_project().unwrap());
    let report = report(&model, &plan(None, 1, 10, 1));
    assert_eq!(report.policies.len(), 1);
    assert_eq!(report.policies[0].policy, None);
    assert_eq!(report.project.as_deref(), Some("Coin flip"));
}
