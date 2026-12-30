//! The signals of `project.yaml`: how they are read, and what reports say of them.

mod common;

use std::collections::BTreeMap;
use std::num::NonZeroU64;

use mcbuilder_engine::report::{Gap, PolicySignals, Report, WallRow};
use mcbuilder_engine::runtime::{Model, Plan, PolicyId};
use mcbuilder_engine::{Loaded, Registry, load};

use crate::common::{Tower, build, coinflip, plan};

/// A project held in memory: state variables, the nodes of its one graph, its
/// metrics, its signals, and its policies.
struct Project<'a> {
    state: &'a str,
    nodes: &'a str,
    metrics: &'a str,
    signals: &'a str,
    policies: &'a str,
}

impl Default for Project<'_> {
    fn default() -> Self {
        Self {
            state: "",
            nodes: "  a: { type: end, outcome: win }\n",
            metrics: "p: { value: \"x\", at: run_end }\nm: { value: \"y\", at: run_end }\n",
            signals: "signals: { win: win, progress: p, margin: m, near: 3 }\n",
            policies: "",
        }
    }
}

impl Project<'_> {
    fn load(&self) -> Loaded {
        let main = format!(
            "version: 1\nstart: main\n{}include: {{ state: state.yaml, graphs: main.yaml, \
             policies: policies.yaml, metrics: metrics.yaml }}\n",
            self.signals
        );
        let state = format!(
            "variables:\n  x: {{ type: number, start: 0 }}\n  y: {{ type: number, start: 0 }}\n{}",
            self.state
        );
        load(&Registry::default(), |file| {
            Ok(match file {
                "project.yaml" => main.clone(),
                "state.yaml" => state.clone(),
                "policies.yaml" => self.policies.to_string(),
                "metrics.yaml" => self.metrics.to_string(),
                _ => format!("id: main\nentry: a\nnodes:\n{}", self.nodes),
            })
        })
    }

    fn build(&self) -> Model {
        build(&self.load().into_project().unwrap())
    }
}

fn campaigns(seed: u64, players: u64, campaign: u64, threads: usize) -> Plan {
    Plan {
        campaign: NonZeroU64::new(campaign).unwrap(),
        ..plan(None, seed, players, threads)
    }
}

/// A report of every policy.
fn report(model: &Model, plan: &Plan) -> Report {
    let mut policies: Vec<Option<PolicyId>> =
        model.policies().map(|name| model.policy(name)).collect();
    if policies.is_empty() {
        policies.push(None);
    }
    model.report_policies(plan, &policies, |_| {}).unwrap()
}

fn signals(report: &Report, policy: usize) -> &PolicySignals {
    report.policies[policy].signals.as_ref().unwrap()
}

#[track_caller]
fn close(found: f64, expected: f64) {
    assert!((found - expected).abs() < 1e-9, "{found} is not {expected}");
}

/// The Wilson interval, worked out here as published.
fn wilson(p: f64, n: f64) -> (f64, f64) {
    let z = 1.959963984540054_f64;
    let centre = p + z * z / (2.0 * n);
    let half = z * (p * (1.0 - p) / n + z * z / (4.0 * n * n)).sqrt();
    let scale = 1.0 + z * z / n;
    ((centre - half) / scale, (centre + half) / scale)
}

/// One run of a script: how it ends, and its `progress` and `margin`.
type Step = (&'static str, f64, f64);

/// A node `pick` with an option for each of `count` ways on, `s0` and up.
fn choice(count: usize) -> String {
    let options: String = (0..count)
        .map(|i| format!("      s{i}: {{ next: s{i} }}\n"))
        .collect();
    format!("  pick:\n    type: choice\n    options:\n{options}")
}

/// Policies `p0` and up, each with its own fixed way.
fn choosers(count: usize) -> String {
    let policy = |i| {
        let scores: Vec<String> = (0..count)
            .map(|j| format!("s{j}: \"{}\"", u8::from(i == j)))
            .collect();
        let scores = scores.join(", ");
        format!("p{i}: {{ type: weighted, scores: {{ main.pick: {{ {scores} }} }} }}\n")
    };
    (0..count).map(policy).collect()
}

/// A player's run `k`, from 1, is the `k`th step of the script of the policy,
/// the same for every player. With two scripts there are two policies.
fn scripted(scripts: &[&[Step]]) -> Model {
    let mut nodes = String::from("  a: { type: effect, do: [{ add: k, by: 1 }], next: pick }\n");
    nodes += &choice(scripts.len());
    let mut outcomes: Vec<&str> = vec!["win"];
    for (i, script) in scripts.iter().enumerate() {
        nodes += &format!("  s{i}:\n    type: check\n    cases:\n");
        for k in 1..script.len() {
            nodes += &format!("      - {{ if: \"k == {k}\", next: s{i}_{k} }}\n");
        }
        nodes += &format!("    else: s{i}_{}\n", script.len());
        for (k, &(outcome, p, m)) in script.iter().enumerate() {
            let k = k + 1;
            nodes += &format!(
                "  s{i}_{k}: {{ type: effect, do: [{{ set: x, to: {p} }}, {{ set: y, to: {m} }}], next: end_{outcome} }}\n"
            );
            if !outcomes.contains(&outcome) {
                outcomes.push(outcome);
            }
        }
    }
    for outcome in &outcomes {
        let used = scripts
            .iter()
            .any(|s| s.iter().any(|step| step.0 == *outcome));
        if !used {
            continue;
        }
        let named = match *outcome {
            "none" => String::new(),
            name => format!(", outcome: {name}"),
        };
        nodes += &format!("  end_{outcome}: {{ type: end{named} }}\n");
    }
    Project {
        state: "  k: { type: number, start: 0, lasts: campaign }\n",
        nodes: &nodes,
        policies: &choosers(scripts.len()),
        ..Project::default()
    }
    .build()
}

#[test]
fn mistakes_in_signals_name_the_file_line_and_field() {
    let edit = |from: &str, to: &str| Tower::new().edit("project.yaml", from, to);
    for (from, to, line, path, what) in [
        (
            "win: win",
            "win: wni ",
            15,
            "win",
            "no outcome called 'wni' (did you mean 'win'?)",
        ),
        (
            "progress: floor_reached",
            "progress: floor",
            16,
            "progress",
            "no metric called 'floor'",
        ),
        (
            "margin: final_margin",
            "margin: nope",
            17,
            "margin",
            "no metric called 'nope'",
        ),
        (
            "power: fight_margin",
            "power: nope",
            19,
            "power",
            "no metric called 'nope'",
        ),
        (
            "progress: floor_reached",
            "progress: fight_margin",
            16,
            "progress",
            "needs a metric at run_end",
        ),
        (
            "margin: final_margin",
            "margin: fight_margin",
            17,
            "margin",
            "needs a metric at run_end",
        ),
        (
            "power: fight_margin",
            "power: gold_left",
            19,
            "power",
            "needs a metric with 'by'",
        ),
        (
            "near: 3",
            "near: -1",
            18,
            "near",
            "must be a number, 0 or more",
        ),
        (
            "near: 3",
            "near: \"3\"",
            18,
            "near",
            "must be a number, 0 or more",
        ),
        (
            "win: win",
            "wins: win",
            15,
            "wins",
            "unknown field 'wins' (did you mean 'win'?)",
        ),
        ("win: win", "win: 3   ", 15, "win", "expected text"),
    ] {
        let place = format!("project.yaml: signals.{path}: ");
        let errors = edit(from, to).errors();
        assert_eq!(errors.len(), 1, "{to}: {errors:#?}");
        assert!(errors[0].starts_with(&place), "{errors:?}");
        assert!(errors[0].contains(what), "{errors:?}");
        assert!(errors[0].ends_with(&format!("(line {line})")), "{errors:?}");
    }
    let metrics = "metrics.yaml";
    for value in ["\"gold > 0\"", "true"] {
        Tower::new()
            .edit(metrics, "value: \"floor\"", &format!("value: {value}"))
            .fails(&[("project.yaml: signals.progress: ", "a number is needed")]);
    }
    // A formula that is wrong is reported once, at the metric.
    Tower::new()
        .edit(metrics, "value: \"floor\"", "value: \"nope\"")
        .fails(&[("metrics.yaml: floor_reached.value: ", "nope")]);
}

#[test]
fn a_block_must_be_a_mapping_with_something_in_it() {
    for (signals, what) in [
        ("signals:\n", "needs at least one of"),
        ("signals: {}\n", "needs at least one of"),
        ("signals: { note: later }\n", "needs at least one of"),
        ("signals: 3\n", "expected a mapping"),
        ("signals: [win]\n", "expected a mapping"),
        ("signals: { near: 1 }\n", "'near' needs 'margin'"),
    ] {
        let project = Project {
            signals,
            ..Project::default()
        };
        let errors = project.load().errors().to_vec();
        assert_eq!(errors.len(), 1, "{signals}: {errors:#?}");
        assert!(errors[0].message.contains(what), "{errors:#?}");
        assert!(errors[0].path.starts_with("signals"));
    }
    // A note is allowed, and each field may stand alone.
    for signals in [
        "signals: { note: why, win: win }\n",
        "signals: { progress: p }\n",
        "signals: { margin: m, near: 0 }\n",
    ] {
        let project = Project {
            signals,
            ..Project::default()
        };
        assert_eq!(project.load().errors(), [], "{signals}");
    }
}

#[test]
fn a_broken_file_gives_no_errors_about_names_in_it() {
    let broken = Tower::new().set("metrics.yaml", "a: [\n");
    broken.fails(&[("metrics.yaml: ", "invalid YAML")]);
    let broken = Tower::new().set("graphs/climb.yaml", "a: [\n");
    let errors = broken.errors();
    assert!(!errors.iter().any(|e| e.contains("signals")), "{errors:#?}");
}

/// Two ways to lose, besides an end without an outcome.
const LOSSES: [Step; 4] = [
    ("crash", 1.0, -1.0),
    ("win", 4.0, 2.0),
    ("fade", 3.0, -5.0),
    ("none", 2.0, -3.0),
];

#[test]
fn losses_are_all_runs_not_won_and_near_ones_are_within_near() {
    let model = scripted(&[&LOSSES]);
    let report = report(&model, &campaigns(1, 3, 4, 2));
    let losses = signals(&report, 0).losses.as_ref().unwrap();
    // Margins -1, -5 and -3 for each of 3 players. -1 and -3 are near.
    let margin = &losses.margin;
    assert_eq!(margin.count, 9);
    close(margin.mean.unwrap(), -3.0);
    assert_eq!((margin.min, margin.max), (Some(-5.0), Some(-1.0)));
    assert_eq!(margin.quantiles.p50, Some(-3.0));
    // Every player alike: no spread between them.
    close(margin.low.unwrap(), -3.0);
    let near = losses.near.as_ref().unwrap();
    assert_eq!(near.runs, 6);
    close(near.share, 2.0 / 3.0);
    // Players alike say nothing against the 9 losses being independent.
    let (low, high) = wilson(2.0 / 3.0, 9.0);
    close(near.low, low);
    close(near.high, high);

    // One run each: only the crash.
    let one = self::report(&model, &campaigns(1, 5, 1, 1));
    let near = signals(&one, 0)
        .losses
        .as_ref()
        .unwrap()
        .near
        .clone()
        .unwrap();
    assert_eq!((near.runs, near.share), (5, 1.0));
    close(near.low, wilson(1.0, 5.0).0);
}

#[test]
fn without_a_loss_there_is_no_near_share() {
    let model = scripted(&[&[("win", 1.0, 1.0), ("win", 1.0, 1.0)]]);
    let report = report(&model, &campaigns(1, 3, 2, 1));
    let losses = signals(&report, 0).losses.as_ref().unwrap();
    assert_eq!((losses.margin.count, losses.margin.mean), (0, None));
    assert_eq!(losses.near, None);
}

#[track_caller]
fn row(found: &WallRow, value: f64, reached: u64, stopped: u64, runs: u64, players: f64) {
    assert_eq!(
        (found.value, found.reached, found.stopped),
        (value, reached, stopped)
    );
    close(found.reached_share, reached as f64 / runs as f64);
    if reached == 0 {
        assert_eq!((found.share, found.low, found.high), (None, None, None));
        return;
    }
    let share = stopped as f64 / reached as f64;
    close(found.share.unwrap(), share);
    // All players are alike, so a share between 0 and 1 is as good as that of independent runs. At
    // the ends, the only evidence is the players.
    let independent = match stopped {
        0 => players,
        s if s == reached => players,
        _ => reached as f64,
    };
    let (low, high) = wilson(share, independent);
    close(found.low.unwrap(), if stopped == 0 { 0.0 } else { low });
    close(
        found.high.unwrap(),
        if stopped == reached { 1.0 } else { high },
    );
}

#[test]
fn the_wall_counts_the_runs_that_reached_each_value() {
    let model = scripted(&[
        &[("loss", -2.5, -1.0), ("win", 0.0, 1.0), ("loss", 0.0, -1.0)],
        // 7 is only here, and a run that won there.
        &[
            ("loss", -2.5, -1.0),
            ("loss", -2.5, -1.0),
            ("win", 7.0, 1.0),
        ],
    ]);
    let report = report(&model, &campaigns(1, 2, 3, 2));
    let first = signals(&report, 0).wall.as_ref().unwrap();
    assert_eq!(first.len(), 3);
    row(&first[0], -2.5, 6, 2, 6, 2.0);
    row(&first[1], 0.0, 4, 2, 6, 2.0);
    row(&first[2], 7.0, 0, 0, 6, 2.0);
    let second = signals(&report, 1).wall.as_ref().unwrap();
    row(&second[0], -2.5, 6, 4, 6, 2.0);
    row(&second[1], 0.0, 2, 0, 6, 2.0);
    row(&second[2], 7.0, 2, 0, 6, 2.0);
}

/// Each run `k` of a player, from 1, wins with a `progress` of `k` and the
/// offset of the policy.
fn climbing(offsets: &[u32]) -> Model {
    let mut nodes = String::from("  a: { type: effect, do: [{ add: k, by: 1 }], next: pick }\n");
    nodes += &choice(offsets.len());
    for (i, offset) in offsets.iter().enumerate() {
        nodes += &format!(
            "  s{i}: {{ type: effect, do: [{{ set: x, to: \"k + {offset}\" }}], next: end }}\n"
        );
    }
    nodes += "  end: { type: end, outcome: win }\n";
    Project {
        state: "  k: { type: number, start: 0, lasts: campaign }\n",
        nodes: &nodes,
        policies: &choosers(offsets.len()),
        ..Project::default()
    }
    .build()
}

#[test]
fn there_is_no_wall_with_more_than_50_values() {
    let fits = report(&climbing(&[0]), &campaigns(1, 3, 50, 2));
    assert_eq!(signals(&fits, 0).wall.as_ref().unwrap().len(), 50);
    let over = report(&climbing(&[0]), &campaigns(1, 3, 51, 2));
    assert_eq!(signals(&over, 0).wall, None);
    // Also when the values pile up across chunks, of which there are many.
    let over = report(&climbing(&[0]), &campaigns(1, 100, 60, 4));
    assert_eq!(signals(&over, 0).wall, None);
    // Each policy has 30, and they have 60 together.
    let apart = report(&climbing(&[0, 30]), &campaigns(1, 3, 30, 2));
    assert_eq!(signals(&apart, 0).wall, None);
    assert_eq!(signals(&apart, 1).wall, None);
}

/// Players who differ, so that the runs of one are alike.
fn varied() -> Model {
    Project {
        state: "  skill: { type: number, start: 0, lasts: campaign }\n",
        nodes: "  a: { type: check, cases: [{ if: \"skill == 0\", next: born }], else: go }
  born:
    type: chance
    outcomes:
      poor: { weight: 1, do: [{ set: skill, to: 1 }] }
      good: { weight: 1, do: [{ set: skill, to: 6 }] }
    next: go
  go:
    type: chance
    outcomes:
      one: { weight: 4, do: [{ set: x, to: 1 }, { set: y, to: -5 }], next: loss }
      two: { weight: 2, do: [{ set: x, to: 2 }, { set: y, to: -1 }], next: loss }
      three: { weight: \"skill\", do: [{ set: x, to: 3 }, { set: y, to: 1 }], next: win }
      late: { weight: 1, do: [{ set: x, to: 3 }, { set: y, to: -2 }], next: loss }
  win: { type: end, outcome: win }
  loss: { type: end, outcome: loss }
",
        ..Project::default()
    }
    .build()
}

/// What every run of a plan gave, by player: whether won, progress, margin.
fn runs(model: &Model, plan: &Plan) -> Vec<Vec<(bool, f64, f64)>> {
    let campaign = plan.campaign.get();
    let names: Vec<&str> = model.metrics().collect();
    let at = |name| names.iter().position(|n| *n == name).unwrap();
    let (p, m) = (at("p"), at("m"));
    model
        .simulate(
            plan,
            BTreeMap::new,
            |all: &mut BTreeMap<u64, (bool, f64, f64)>, run| {
                let value = |i| run.records().iter().find(|r| r.metric == i).unwrap().value;
                let won = model.outcome(run.snapshot().end().unwrap()) == Some("win");
                all.insert(run.snapshot().run(), (won, value(p), value(m)));
            },
            |all, part| all.extend(part),
            |_| {},
        )
        .unwrap()
        .into_values()
        .collect::<Vec<_>>()
        .chunks(campaign as usize)
        .map(<[_]>::to_vec)
        .collect()
}

/// A share that is a ratio over players, and its interval, from what each
/// player has of `y` and `n`.
fn ratio(each: &[(u64, u64)], campaign: u64) -> (f64, f64, f64) {
    let y: u64 = each.iter().map(|e| e.0).sum();
    let n: u64 = each.iter().map(|e| e.1).sum();
    let with = each.iter().filter(|e| e.1 > 0).count() as f64;
    let p = y as f64 / n as f64;
    let all = each.len() as f64;
    let squares: f64 = each
        .iter()
        .map(|&(y, n)| (y as f64 - p * n as f64).powi(2))
        .sum();
    let variance = all / (all - 1.0) * squares / (n as f64).powi(2);
    let independent = if campaign == 1 {
        n as f64
    } else if y == 0 || y == n || all < 2.0 {
        with
    } else {
        (p * (1.0 - p) / variance).clamp(with, n as f64)
    };
    let (low, high) = wilson(p, independent);
    (
        p,
        if y == 0 { 0.0 } else { low },
        if y == n { 1.0 } else { high },
    )
}

#[test]
fn shares_that_are_ratios_match_a_direct_calculation() {
    let model = varied();
    let mut narrower = 0;
    for (seed, players, campaign) in [
        (1, 2, 5),
        (2, 7, 3),
        (3, 40, 7),
        (4, 40, 1),
        (5, 25, 12),
        (6, 3000, 7),
    ] {
        let plan = campaigns(seed, players, campaign, 3);
        let found = report(&model, &plan);
        let each = runs(&model, &plan);
        let check = |low: f64, high: f64, share: f64, direct: (f64, f64, f64)| {
            close(share, direct.0);
            close(low, direct.1);
            close(high, direct.2);
        };
        let losses = signals(&found, 0).losses.as_ref().unwrap();
        let near: Vec<(u64, u64)> = each
            .iter()
            .map(|runs| {
                let lost = || runs.iter().filter(|r| !r.0);
                let missed = lost().filter(|r| r.2 >= -3.0).count();
                (missed as u64, lost().count() as u64)
            })
            .collect();
        let found_near = losses.near.as_ref().unwrap();
        let direct = ratio(&near, campaign);
        check(found_near.low, found_near.high, found_near.share, direct);
        for row in signals(&found, 0).wall.as_ref().unwrap() {
            let at: Vec<(u64, u64)> = each
                .iter()
                .map(|runs| {
                    let stopped = runs.iter().filter(|r| !r.0 && r.1 == row.value);
                    let reached = runs.iter().filter(|r| r.1 >= row.value);
                    (stopped.count() as u64, reached.count() as u64)
                })
                .collect();
            let direct = ratio(&at, campaign);
            check(
                row.low.unwrap(),
                row.high.unwrap(),
                row.share.unwrap(),
                direct,
            );
            let independent = wilson(direct.0, row.reached as f64);
            narrower += u32::from(direct.2 - direct.1 > independent.1 - independent.0 + 1e-6);
        }
    }
    // The players differ enough that the design shows.
    assert!(narrower > 3, "{narrower}");
}

#[test]
fn any_number_of_threads_gives_the_same() {
    let model = build(&Tower::new().load().into_project().unwrap());
    let one = report(&model, &campaigns(3, 700, 20, 1));
    let many = report(&model, &campaigns(3, 700, 20, 8));
    assert_eq!(one, many);
    assert_eq!(one.gaps.len(), 3);
    let pairs: Vec<(&str, &str)> = one
        .gaps
        .iter()
        .map(|g| (g.policy.as_deref().unwrap(), g.other.as_deref().unwrap()))
        .collect();
    assert_eq!(
        pairs,
        [
            ("random", "big_spender"),
            ("random", "combo_seeker"),
            ("big_spender", "combo_seeker")
        ]
    );
}

/// The `random` policy takes millions of states to solve, so is left out.
#[test]
fn tower_agrees_with_its_exact_chances() {
    let model = build(&Tower::new().load().into_project().unwrap());
    let runs = 200_000;
    let names = ["big_spender", "combo_seeker"];
    let policies = names.map(|name| model.policy(name));
    let found = model.report_policies(&plan(None, 11, runs, 8), &policies, |_| {});
    let found = found.unwrap();
    let mut wins = Vec::new();
    let mut floors = Vec::new();
    for (index, name) in names.into_iter().enumerate() {
        let exact = model.report_exact(model.policy(name), 1_000_000, |_| {});
        let exact = exact.unwrap().policies.remove(0);
        let metric = |name: &str| exact.metrics.iter().find(|m| m.metric == name).unwrap();
        let outcome = |name: &str| {
            let at = exact.outcomes.iter();
            at.clone()
                .position(|o| o.outcome.as_deref() == Some(name))
                .unwrap()
        };
        let (win, loss) = (outcome("win"), outcome("loss"));
        let lost = exact.outcomes[loss].share;
        wins.push(exact.outcomes[win].share);
        let margins = metric("final_margin").outcomes[loss]
            .summary
            .values
            .clone()
            .unwrap();
        let signals = signals(&found, index);
        let losses = signals.losses.as_ref().unwrap();

        // Each quantile: no more than that share of the losses is below it, and no less is at or
        // below it. The margin is 4 standard errors.
        let q = losses.margin.quantiles;
        for (share, value) in [
            (0.05, q.p5),
            (0.25, q.p25),
            (0.5, q.p50),
            (0.75, q.p75),
            (0.95, q.p95),
        ] {
            let value = value.unwrap();
            let slack = 4.0 * (share * (1.0 - share) / losses.margin.count as f64).sqrt();
            let below = |to: f64, equal: bool| -> f64 {
                let held = margins
                    .iter()
                    .filter(|v| v.value < to || (equal && v.value == to));
                held.map(|v| v.share).sum()
            };
            assert!(
                below(value, false) <= share + slack,
                "{name} {share} {value}"
            );
            assert!(
                below(value, true) >= share - slack,
                "{name} {share} {value}"
            );
        }

        let near = losses.near.as_ref().unwrap();
        let expected: f64 = margins
            .iter()
            .filter(|v| v.value >= -3.0)
            .map(|v| v.share)
            .sum();
        let slack = near.high - near.low;
        assert!(
            (near.share - expected).abs() < 1.2 * slack,
            "{name} {near:?} {expected}"
        );

        let all = metric("floor_reached").all.values.clone().unwrap();
        let stopped = metric("floor_reached").outcomes[loss]
            .summary
            .values
            .clone()
            .unwrap();
        let wall = signals.wall.as_ref().unwrap();
        assert_eq!(wall.len(), all.len());
        for (row, value) in wall.iter().zip(&all) {
            assert_eq!(row.value, value.value);
            let reached: f64 = all
                .iter()
                .filter(|v| v.value >= row.value)
                .map(|v| v.share)
                .sum();
            let stop = stopped.iter().find(|v| v.value == row.value);
            let expected = stop.map_or(0.0, |v| v.share) * lost / reached;
            let slack = row.high.unwrap() - row.low.unwrap();
            let share = row.share.unwrap();
            assert!(
                (share - expected).abs() <= 1.2 * slack,
                "{name} {row:?} {expected}"
            );
            assert!((row.reached_share - reached).abs() < 0.005);
        }
        let mean = metric("floor_reached").all.mean.unwrap();
        floors.push(mean);
    }

    assert_eq!(found.gaps.len(), 1);
    for (gap, (a, b)) in found.gaps.iter().zip([(0, 1)]) {
        for (found, exact) in [
            (gap.win.as_ref().unwrap(), wins[a] - wins[b]),
            (gap.progress.as_ref().unwrap(), floors[a] - floors[b]),
        ] {
            let slack = found.high.unwrap() - found.low.unwrap();
            assert!((found.difference - exact).abs() <= slack, "{gap:?} {exact}");
        }
        // The difference is that of what is reported for each.
        let share = |p: usize| found.policies[p].outcomes[0].share;
        close(gap.win.as_ref().unwrap().difference, share(a) - share(b));
    }
}

/// Every run wins with a chance of 0.3.
fn coin() -> Model {
    Project {
        nodes: "  a:
    type: chance
    outcomes:
      won: { weight: 3, next: win }
      lost: { weight: 7, next: loss }
  win: { type: end, outcome: win }
  loss: { type: end, outcome: loss }
",
        metrics: "",
        signals: "signals: { win: win }\n",
        ..Project::default()
    }
    .build()
}

#[test]
fn waits_of_a_coin_are_geometric_however_short_the_campaigns() {
    let model = coin();
    // The share of waits no longer than t is 1 - 0.7^t. It is 0.3, 0.51, 0.657 and 0.76 for t = 1
    // to 4, 0.942 at 8 and 0.96 at 9.
    let expected = [
        (2, [Some(1), Some(1), None, None, None]),
        (3, [Some(1), Some(1), Some(2), None, None]),
        (5, [Some(1), Some(1), Some(2), Some(4), None]),
        (20, [Some(1), Some(1), Some(2), Some(4), Some(9)]),
        (200, [Some(1), Some(1), Some(2), Some(4), Some(9)]),
    ];
    for (campaign, expected) in expected {
        let players = 600_000 / campaign;
        let report = report(&model, &campaigns(1, players, campaign, 8));
        let waits = signals(&report, 0).waits.as_ref().unwrap();
        let q = waits.quantiles;
        let found = [q.p5, q.p25, q.p50, q.p75, q.p95];
        assert_eq!(found, expected, "campaigns of {campaign}");
        // Long campaigns of a coin see no wait near their own length.
        match campaign {
            2..=5 => assert_eq!(waits.longest, campaign - 1),
            _ => assert!((9..campaign).contains(&waits.longest), "{waits:?}"),
        }
        // Every win except one in the last run begins a wait. Every player with a win has one wait
        // that is cut off, unless the last run won.
        let with_run_after = 0.3 * (players * (campaign - 1)) as f64;
        assert!((waits.count as f64 / with_run_after - 1.0).abs() < 0.02);
        let never = 0.7f64.powi(campaign as i32);
        let last = 0.3;
        let cut = players as f64 * (1.0 - never - last);
        assert!((waits.cut_off as f64 / cut - 1.0).abs() < 0.02, "{waits:?}");
    }
    // Without campaigns there is nothing to wait for.
    let report = report(&model, &campaigns(1, 100, 1, 1));
    assert_eq!(signals(&report, 0).waits, None);
}

#[test]
fn leaving_out_the_waits_cut_off_would_make_them_look_short() {
    let model = Project {
        nodes: "  a:
    type: chance
    outcomes:
      won: { weight: 3, do: [{ set: x, to: 1 }], next: win }
      lost: { weight: 7, next: loss }
  win: { type: end, outcome: win }
  loss: { type: end, outcome: loss }
",
        metrics: "p: { value: \"x\", at: run_end }\nm: { value: \"y\", at: run_end }\n",
        signals: "signals: { win: win }\n",
        ..Project::default()
    }
    .build();
    let plan = campaigns(1, 40_000, 5, 8);
    let mut ended = Vec::new();
    for player in runs(&model, &plan) {
        let wins: Vec<usize> = (0..player.len()).filter(|&i| player[i].0).collect();
        ended.extend(wins.windows(2).map(|w| w[1] - w[0]));
    }
    ended.sort_unstable();
    // Short waits fit a campaign of 5 more often. The chances of waits of 1 to 4 are in the ratio
    // 4, 3 x 0.7, 2 x 0.49 and 0.343.
    let at = |percent: usize| ended[(ended.len() * percent).div_ceil(100) - 1];
    assert_eq!([at(5), at(25), at(50), at(75), at(95)], [1, 1, 1, 2, 3]);
    let report = report(&model, &plan);
    let q = signals(&report, 0).waits.as_ref().unwrap().quantiles;
    assert_eq!([q.p50, q.p75, q.p95], [Some(2), Some(4), None]);
}

/// Two policies: the second wins less and stops sooner. A player is good or
/// bad, either for the whole campaign or anew in each run.
fn skilled(alike: bool, hopeless: bool) -> Model {
    let redraw = if alike { "skill == 0" } else { "skill >= 0" };
    let weights = |good: [u32; 3], bad: [u32; 3]| -> String {
        ["won", "close", "far"]
            .iter()
            .zip(good.iter().zip(bad))
            .map(|(name, (&good, bad))| {
                let good = if hopeless && *name == "won" { 0 } else { good };
                let bad = if hopeless && *name == "won" { 0 } else { bad };
                let (x, y, next) = match *name {
                    "won" => (3, 1, "win"),
                    "close" => (2, -1, "loss"),
                    _ => (1, -5, "loss"),
                };
                format!(
                    "      {name}: {{ weight: \"if(skill == 1, {good}, {bad})\", do: [{{ set: x, to: {x} }}, {{ set: y, to: {y} }}], next: {next} }}\n"
                )
            })
            .collect()
    };
    let nodes = format!(
        "  a: {{ type: check, cases: [{{ if: \"{redraw}\", next: born }}], else: pick }}
  born:
    type: chance
    outcomes:
      good: {{ weight: 1, do: [{{ set: skill, to: 1 }}] }}
      bad: {{ weight: 1, do: [{{ set: skill, to: 2 }}] }}
    next: pick
  pick:
    type: choice
    options:
      one: {{ next: one }}
      two: {{ next: two }}
  one:
    type: chance
    outcomes:
{}  two:
    type: chance
    outcomes:
{}  win: {{ type: end, outcome: win }}
  loss: {{ type: end, outcome: loss }}
",
        weights([5, 4, 1], [1, 2, 7]),
        weights([3, 3, 4], [1, 1, 8]),
    );
    Project {
        state: "  skill: { type: number, start: 0, lasts: campaign }\n",
        nodes: &nodes,
        policies: "one: { type: weighted, scores: { main.pick: { one: \"1\", two: \"0\" } } }
two: { type: weighted, scores: { main.pick: { one: \"0\", two: \"1\" } } }
",
        ..Project::default()
    }
    .build()
}

#[test]
fn intervals_hold_the_truth_about_19_times_in_20() {
    let seeds = 400;
    for alike in [true, false] {
        let model = skilled(alike, false);
        let mut covered = [0u32; 6];
        for seed in 0..seeds {
            let report = report(&model, &campaigns(seed, 60, 8, 2));
            let holds = |low: f64, high: f64, truth: f64| u32::from(low <= truth && truth <= high);
            let near = |p: usize| signals(&report, p).losses.as_ref().unwrap().near.clone();
            // Close and far losses are 0.3 and 0.4 of runs under the first
            // policy, 0.2 and 0.6 under the second.
            let near_one = near(0).unwrap();
            covered[0] += holds(near_one.low, near_one.high, 3.0 / 7.0);
            let near_two = near(1).unwrap();
            covered[1] += holds(near_two.low, near_two.high, 0.25);
            // Far losses stop at 1, of all runs. Close ones stop at 2, of the 0.6 or 0.4 that reach
            // it.
            let wall = signals(&report, 0).wall.as_ref().unwrap();
            covered[2] += holds(wall[0].low.unwrap(), wall[0].high.unwrap(), 0.4);
            covered[3] += holds(wall[1].low.unwrap(), wall[1].high.unwrap(), 0.5);
            // Wins: 0.3 against 0.2. Progress: 1.9 against 1.6.
            let Gap { win, progress, .. } = &report.gaps[0];
            let win = win.as_ref().unwrap();
            covered[4] += holds(win.low.unwrap(), win.high.unwrap(), 0.1);
            let progress = progress.as_ref().unwrap();
            covered[5] += holds(progress.low.unwrap(), progress.high.unwrap(), 0.3);
        }
        for (part, &covered) in covered.iter().enumerate() {
            let share = f64::from(covered) / seeds as f64;
            assert!(
                (0.92..=0.98).contains(&share),
                "alike {alike}, part {part}: {share}"
            );
        }
    }
}

#[test]
fn a_gap_between_policies_that_never_win_is_not_empty() {
    let model = skilled(true, true);
    let report = report(&model, &campaigns(1, 60, 8, 2));
    let win = report.gaps[0].win.as_ref().unwrap();
    assert_eq!(win.difference, 0.0);
    assert!(win.low.unwrap() < 0.0 && win.high.unwrap() > 0.0, "{win:?}");
}

/// Newcombe's interval and that of the difference in means, worked out player
/// by player.
fn direct_gaps(a: &[Vec<(bool, f64, f64)>], b: &[Vec<(bool, f64, f64)>]) -> [(f64, f64, f64); 2] {
    let players = a.len() as f64;
    let runs = (a.len() * a[0].len()) as f64;
    let sums = |all: &[Vec<(bool, f64, f64)>], of: fn(&(bool, f64, f64)) -> f64| {
        all.iter()
            .map(|player| player.iter().map(of).sum::<f64>())
            .collect::<Vec<_>>()
    };
    let residuals = |sums: &[f64]| {
        let mean = sums.iter().sum::<f64>() / runs;
        let each = a[0].len() as f64;
        (
            mean,
            sums.iter().map(|s| s - mean * each).collect::<Vec<_>>(),
        )
    };
    let dot = |x: &[f64], y: &[f64]| x.iter().zip(y).map(|(x, y)| x * y).sum::<f64>();

    let (p1, r1) = residuals(&sums(a, |r| f64::from(u8::from(r.0))));
    let (p2, r2) = residuals(&sums(b, |r| f64::from(u8::from(r.0))));
    let phi = dot(&r1, &r2) / (dot(&r1, &r1) * dot(&r2, &r2)).sqrt();
    // Each share's own interval, as reported: Wilson's, of the runs that the
    // spread over players makes them worth.
    let own = |p: f64, r: &[f64]| {
        let variance = players / (players - 1.0) * dot(r, r) / runs / runs;
        let independent = if a[0].len() == 1 {
            runs
        } else {
            (p * (1.0 - p) / variance).clamp(players, runs)
        };
        wilson(p, independent)
    };
    let ((l1, u1), (l2, u2)) = (own(p1, &r1), own(p2, &r2));
    let root = |x: f64, y: f64| (x * x - 2.0 * phi * x * y + y * y).sqrt();
    let d = p1 - p2;
    let win = (d, d - root(p1 - l1, u2 - p2), d + root(u1 - p1, p2 - l2));

    let (m1, r1) = residuals(&sums(a, |r| r.1));
    let (m2, r2) = residuals(&sums(b, |r| r.1));
    let apart: f64 = r1.iter().zip(&r2).map(|(x, y)| (x - y) * (x - y)).sum();
    let half = 1.959963984540054 * (players / (players - 1.0) * apart).sqrt() / runs;
    let d = m1 - m2;
    [win, (d, d - half, d + half)]
}

fn gaps(report: &Report) -> [(f64, f64, f64); 2] {
    let gap = &report.gaps[0];
    [&gap.win, &gap.progress].map(|d| {
        let d = d.as_ref().unwrap();
        (d.difference, d.low.unwrap(), d.high.unwrap())
    })
}

/// What a plan's runs gave under one policy.
fn under(model: &Model, policy: &str, plan: &Plan) -> Vec<Vec<(bool, f64, f64)>> {
    runs(
        model,
        &Plan {
            policy: model.policy(policy),
            ..*plan
        },
    )
}

#[test]
fn gaps_match_a_direct_calculation() {
    let model = skilled(true, false);
    for plan in [campaigns(1, 500, 6, 3), campaigns(2, 3000, 1, 2)] {
        let found = gaps(&report(&model, &plan));
        let direct = direct_gaps(&under(&model, "one", &plan), &under(&model, "two", &plan));
        for (found, direct) in found.iter().zip(direct) {
            close(found.0, direct.0);
            close(found.1, direct.1);
            close(found.2, direct.2);
        }
    }
    let one = report(&model, &campaigns(1, 1, 6, 1));
    let progress = one.gaps[0].progress.as_ref().unwrap();
    assert_eq!((progress.low, progress.high), (None, None));
    assert!(one.gaps[0].win.as_ref().unwrap().low.is_some());
}

#[test]
fn many_players_are_compared_in_groups_to_much_the_same_effect() {
    let model = skilled(false, false);
    // Over 65,536, so players are taken two at a time.
    let plan = campaigns(1, 70_000, 2, 8);
    let found = gaps(&report(&model, &plan));
    let direct = direct_gaps(&under(&model, "one", &plan), &under(&model, "two", &plan));
    for (found, direct) in found.iter().zip(direct) {
        close(found.0, direct.0);
        let (width, expected) = (found.2 - found.1, direct.2 - direct.1);
        assert!((width / expected - 1.0).abs() < 0.02, "{width} {expected}");
    }
}

#[test]
fn a_project_without_signals_reports_none_and_the_rest_as_before() {
    let report = report(&build(&coinflip()), &plan(None, 1, 100, 2));
    assert_eq!(report.signals, None);
    assert!(report.gaps.is_empty());
    assert_eq!(report.policies[0].signals, None);
    let json = serde_json::to_value(&report).unwrap();
    assert!(json["signals"].is_null() && json["policies"][0]["signals"].is_null());
    assert_eq!(json["gaps"], serde_json::json!([]));

    let tower = Tower::new();
    let with = build(&tower.load().into_project().unwrap());
    let text = &tower.0["project.yaml"];
    let text = text[..text.find("signals:").unwrap()].to_string();
    let without = build(
        &tower
            .set("project.yaml", &text)
            .load()
            .into_project()
            .unwrap(),
    );
    let plan = campaigns(1, 100, 5, 2);
    let mut found = self::report(&with, &plan);
    found.signals = None;
    found.gaps.clear();
    found.policies.iter_mut().for_each(|p| p.signals = None);
    assert_eq!(found, self::report(&without, &plan));
}
