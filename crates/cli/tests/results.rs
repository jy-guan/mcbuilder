//! The `run`, `exact` and `trace` commands.

use std::fs;
use std::io::Read;
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};

use serde_json::Value;

fn example(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples")
        .join(name)
}

fn command(arguments: &[&str], project: &str) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_mcb"));
    command.arg(arguments[0]).arg(example(project));
    command.args(&arguments[1..]);
    command
}

fn mcb(arguments: &[&str], project: &str) -> Output {
    command(arguments, project).output().unwrap()
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

#[track_caller]
fn json(arguments: &[&str], project: &str) -> Value {
    let output = mcb(arguments, project);
    assert!(output.status.success(), "{}", text(&output.stderr));
    assert!(output.stderr.is_empty(), "{}", text(&output.stderr));
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn run_reports_every_policy_or_those_asked_for() {
    let all = json(
        &["run", "--runs", "90", "--campaign", "4", "--json"],
        "tower",
    );
    assert_eq!(all["project"], "Tower");
    assert_eq!((&all["seed"], &all["campaign"]), (&1.into(), &4.into()));
    // Rounded up to whole campaigns.
    assert_eq!(all["runs"], 92);
    let names: Vec<&str> = all["policies"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["policy"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["random", "big_spender", "combo_seeker"]);

    let arguments = [
        "run",
        "--runs",
        "3000",
        "--policy",
        "combo_seeker",
        "--json",
    ];
    let one = json(&[&arguments[..], &["--threads", "1"]].concat(), "tower");
    let many = json(&[&arguments[..], &["--threads", "8"]].concat(), "tower");
    assert_eq!(one, many);
    assert_eq!(one["policies"].as_array().unwrap().len(), 1);
    let other = json(&[&arguments[..], &["--seed", "2"]].concat(), "tower");
    assert_ne!(one["policies"], other["policies"]);
}

#[test]
fn run_and_exact_write_text() {
    let output = mcb(&["run", "--runs", "2000", "--campaign", "10"], "tower");
    assert!(output.status.success());
    let found = text(&output.stdout);
    for part in [
        "Tower: 2,000 runs of each policy, seed 1, campaigns of 10",
        "Outcome",
        "=== combo_seeker ===",
        "Runs until first",
        "fight_margin",
        "  by 5",
        "  outcome win",
        "  values  1: ",
    ] {
        assert!(found.contains(part), "no {part:?} in:\n{found}");
    }
    // A short run without a terminal shows no progress.
    assert!(output.stderr.is_empty(), "{}", text(&output.stderr));

    let output = mcb(&["exact"], "shop");
    let found = text(&output.stdout);
    assert!(
        found.contains("33.33%") && found.contains("41.67%"),
        "{found}"
    );
    assert!(found.contains("states followed"));

    // No policies, so one unnamed column.
    let output = mcb(&["run", "--runs", "100"], "coinflip");
    assert!(text(&output.stdout).contains("share"));
}

#[test]
fn exact_prints_json() {
    let shop = json(&["exact", "--json", "--policy", "priciest"], "shop");
    let policy = &shop["policies"][0];
    assert_eq!(policy["policy"], "priciest");
    assert!(policy["states"].as_u64().unwrap() > 0);
    assert_eq!(policy["outcomes"][0]["outcome"], "win");
    assert!((policy["outcomes"][0]["share"].as_f64().unwrap() - 1.0).abs() < 1e-12);
    assert!(shop.get("seed").is_none());
}

#[test]
fn trace_explains_a_run() {
    let arguments = ["trace", "--policy", "big_spender", "--run", "3"];
    let found = json(&[&arguments[..], &["--json"]].concat(), "tower");
    assert_eq!((&found["run"], &found["campaign"]), (&3.into(), &1.into()));
    assert_eq!(found["steps"][0]["node"], "climb.fight");
    assert!(found["error"].is_null() && found["end"].is_string());

    let output = mcb(&arguments, "tower");
    let found = text(&output.stdout);
    for part in [
        "Tower: run 3, policy big_spender, seed 1",
        "1. climb.fight",
        "chance: miss (30%), hit (50%), crit (20%) -> ",
        "event fight_end",
        "record fight_margin = ",
        "choice: shop (score ",
        "Ended at ",
    ] {
        assert!(found.contains(part), "no {part:?} in:\n{found}");
    }
}

#[test]
fn wrong_arguments_say_what_is_wrong() {
    for (arguments, expected) in [
        (
            vec!["run", "--policy", "nobody"],
            "no policy called 'nobody'; the project has: random, big_spender, combo_seeker",
        ),
        (
            vec!["trace"],
            "choose a policy with --policy: random, big_spender, combo_seeker",
        ),
        (vec!["run", "--runs", "0"], "--runs"),
        (vec!["run", "--threads", "0"], "--threads"),
        (vec!["run", "--campaign", "0"], "--campaign"),
        (vec!["trace", "--campaign", "0"], "--campaign"),
    ] {
        let output = mcb(&arguments, "tower");
        assert!(!output.status.success(), "{arguments:?}");
        assert!(output.stdout.is_empty());
        let found = text(&output.stderr);
        assert!(found.contains(expected), "{arguments:?}: {found}");
    }
}

#[test]
fn exact_says_what_to_do_when_it_cannot() {
    let output = mcb(&["exact", "--most", "100"], "tower");
    assert_eq!(output.status.code(), Some(1));
    let found = text(&output.stderr);
    assert!(found.contains("more than 100 states"), "{found}");
    assert!(
        found.contains("--most") && found.contains(" run "),
        "{found}"
    );

    let output = mcb(&["exact"], "target");
    assert_eq!(output.status.code(), Some(1));
    assert!(text(&output.stderr).contains(" run "));
}

#[test]
fn a_failed_run_gives_the_command_that_explains_it() {
    let root = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("a failing project");
    fs::create_dir_all(&root).unwrap();
    let files = [
        (
            "game.yaml",
            "version: 1\nstart: main\ninclude: { state: state.yaml, graphs: main.yaml }\n",
        ),
        (
            "state.yaml",
            "variables:\n  x: { type: number, start: 0 }\n",
        ),
        (
            "main.yaml",
            "id: main
entry: a
nodes:
  a:
    type: chance
    outcomes:
      fine: { weight: 50, next: b }
      broken: { weight: 1, next: c }
  b: { type: end }
  c: { type: end, do: [{ set: x, to: \"1 / x\" }] }
",
        ),
    ];
    for (name, content) in files {
        fs::write(root.join(name), content).unwrap();
    }
    let mcb = env!("CARGO_BIN_EXE_mcb");
    let output = Command::new(mcb).arg("run").arg(&root).output().unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty());
    let found = text(&output.stderr);
    assert!(found.contains("failed: main.yaml: nodes.c.do[0].to: division by zero"));
    let command = found.lines().last().unwrap().trim();
    assert!(command.contains(" trace "), "{found}");
    assert!(command.contains(" --seed 1 --run "), "{found}");
    assert!(command.ends_with(" --campaign 1"), "{found}");

    // The command, as a shell reads it, explains that very run.
    #[cfg(unix)]
    {
        let output = Command::new("sh").args(["-c", command]).output().unwrap();
        let trace = text(&output.stdout);
        assert!(trace.contains("-> broken"), "{command}\n{trace}");
        assert!(trace.contains("Failed: main.yaml: "), "{trace}");
    }
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn a_reader_that_goes_away_ends_the_program_quietly() {
    for (arguments, project) in [
        (vec!["validate"], "tower"),
        (vec!["run", "--runs", "100"], "tower"),
        (vec!["exact", "--json"], "shop"),
        (vec!["trace", "--policy", "random"], "tower"),
    ] {
        let mut child = command(&arguments, project)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        // Closed before anything is written.
        drop(child.stdout.take());
        let mut errors = String::new();
        let mut stderr = child.stderr.take().unwrap();
        stderr.read_to_string(&mut errors).unwrap();
        assert!(child.wait().unwrap().success(), "{arguments:?}: {errors}");
        assert_eq!(errors, "", "{arguments:?}");
    }
    // Errors that nobody reads must not turn into a panic.
    let mut child = command(&["run", "--policy", "nobody"], "tower")
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    drop(child.stderr.take());
    assert_eq!(child.wait().unwrap().code(), Some(1));
}

#[test]
fn a_trace_shows_starting_items_abilities_and_piles() {
    let arguments = ["trace", "--policy", "careful"];
    let output = mcb(&arguments, "deck");
    let shown = text(&output.stdout);
    for part in [
        "At the start:\n   deck: [jab, ",
        "item guard uses play",
        "draw from deck into hand: [",
        "draw from deck, adding to hand: [",
    ] {
        assert!(shown.contains(part), "{part}");
    }
    let trace = json(&[&arguments[..], &["--json"]].concat(), "deck");
    assert_eq!(trace["start"]["charms"][0], "ring");
    let events: Vec<&Value> = trace["steps"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|step| step["events"].as_array().unwrap())
        .collect();
    let of = |kind: &str| events.iter().find(|event| event["type"] == kind).unwrap();
    assert_eq!(of("draw")["from"], "deck");
    assert_eq!(of("ability")["ability"], "play");
    assert_eq!(of("counter")["counter"], "hits");
    assert_eq!(trace["start_counters"]["charms"][1]["hits"], 0.0);
    assert!(shown.contains("charms: [ring, drum (hits 0)]"), "{shown}");
    assert!(shown.contains("drum (number 2 in charms): hits 0 -> 1"));
}
