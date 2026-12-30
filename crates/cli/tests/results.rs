//! The `run`, `options`, `tree`, `exact` and `trace` commands.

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
            "project.yaml",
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

/// A copy of Tower, whose files a test can change, removed afterwards.
struct Copy(PathBuf);

impl Copy {
    fn new(name: &str) -> Self {
        let root = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name);
        let _ = fs::remove_dir_all(&root);
        for folder in ["", "graphs"] {
            fs::create_dir_all(root.join(folder)).unwrap();
            for entry in fs::read_dir(example("tower").join(folder)).unwrap() {
                let entry = entry.unwrap();
                if entry.file_type().unwrap().is_file() {
                    fs::copy(entry.path(), root.join(folder).join(entry.file_name())).unwrap();
                }
            }
        }
        Self(root)
    }

    fn edit(&self, file: &str, change: impl FnOnce(&str) -> String) {
        let path = self.0.join(file);
        let text = fs::read_to_string(&path).unwrap();
        fs::write(path, change(&text)).unwrap();
    }

    fn run(&self, campaign: &str) -> String {
        let output = Command::new(env!("CARGO_BIN_EXE_mcb"))
            .arg("run")
            .arg(&self.0)
            .args(["--runs", "2000", "--campaign", campaign])
            .output()
            .unwrap();
        assert!(output.status.success(), "{}", text(&output.stderr));
        text(&output.stdout)
    }
}

impl Drop for Copy {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn run_writes_the_signals_between_the_outcomes_and_the_policies() {
    let copy = Copy::new("signals-text");
    let with = copy.run("5");
    let parts = [
        "Outcome",
        "Lost runs: final_margin",
        "within 3 of winning",
        "Lost at each floor_reached, of the runs that reached it",
        "Runs from one win to the next",
        ">4",
        "Gaps",
        "win, points",
        "random - big_spender",
        "big_spender - combo_seeker",
        "=== random ===",
    ];
    let mut from = 0;
    for part in parts {
        let at = with[from..].find(part);
        from += at.unwrap_or_else(|| panic!("no {part:?} in order in:\n{with}"));
    }
    // Without campaigns there are no waits.
    assert!(!copy.run("1").contains("Runs from one win"));

    // Without the block, the rest is as it was.
    let start = with.find("\nLost runs:").unwrap();
    let end = with.find("\n=== random ===").unwrap();
    let expected = format!("{}{}", &with[..start], &with[end..]);
    copy.edit("project.yaml", |text| {
        text[..text.find("signals:").unwrap()].to_string()
    });
    assert_eq!(copy.run("5"), expected);
}

#[test]
fn run_says_when_there_are_too_many_values_for_a_wall() {
    let copy = Copy::new("signals-wall");
    copy.edit("metrics.yaml", |text| {
        text.replace(
            "floor_reached: { value: \"floor\"",
            "floor_reached: { value: \"gold * 7 + floor\"",
        )
    });
    let found = copy.run("1");
    let line = "There are over 50 values of floor_reached, so it is not shown where runs end: \
                use a coarser metric, such as \"floor(floor_reached / 100)\".";
    assert!(found.contains(line), "{found}");
    assert!(!found.contains("Lost at each"));
}

#[test]
fn options_tries_every_option_and_counts_as_run_does() {
    let arguments = ["options", "--runs", "90", "--campaign", "4", "--json"];
    let found = json(&arguments, "tower");
    assert_eq!((&found["runs"], &found["seed"]), (&92.into(), &1.into()));
    assert_eq!(found["progress"], "floor_reached");
    assert_eq!(found["measures"][0]["measure"], "win");
    assert_eq!(found["measures"][0]["of"], "outcome");
    assert_eq!(found["measures"][0]["type"], "boolean");
    assert_eq!(found["measures"][1]["type"], "number");
    let run = json(
        &["run", "--runs", "90", "--campaign", "4", "--json"],
        "tower",
    );
    for policy in 0..3 {
        let [tested, run] = [&found, &run].map(|r| &r["policies"][policy]["choices"]);
        for node in 0..2 {
            for key in ["node", "runs", "visits", "open"] {
                assert_eq!(tested[node][key], run[node][key], "{key}");
            }
        }
    }
    // The default number of runs.
    let found = json(&["options", "--json", "--policy", "random"], "tower");
    assert_eq!(found["runs"], 10_000);
}

#[test]
fn options_writes_a_table_for_each_node_and_measure() {
    let output = mcb(&["options", "--runs", "500"], "tower");
    assert!(output.status.success(), "{}", text(&output.stderr));
    let found = text(&output.stdout);
    for part in [
        "Tower: every option tried, 500 runs of each policy, seed 1",
        "=== combo_seeker ===",
        "climb.between: ",
        "shop.buy: ",
        "The policy's own choice: win ",
        "difference, points",
        "floor_reached  tests",
        "(pass)",
    ] {
        assert!(found.contains(part), "no {part:?} in:\n{found}");
    }
    // Only `win` and `progress` of the signals are shown.
    assert!(!found.contains("gold_left"), "{found}");
    let widest = found.lines().map(|line| line.chars().count()).max();
    assert!(widest.unwrap() <= 100, "{found}");

    // Coin flip records nothing at the end and has no signals.
    let output = mcb(&["options", "--runs", "10"], "coinflip");
    assert_eq!(output.status.code(), Some(1));
    let found = text(&output.stderr);
    assert!(found.contains("there is nothing to measure"), "{found}");

    let output = mcb(&["run", "--runs", "500"], "tower");
    let found = text(&output.stdout);
    for part in [
        "Choices: available as a share of visits",
        "shop.buy: reached by ",
        "(pass)",
    ] {
        assert!(found.contains(part), "no {part:?} in:\n{found}");
    }
    let output = mcb(&["run", "--runs", "10"], "coinflip");
    assert!(!text(&output.stdout).contains("Choices"));
}

#[test]
fn options_shows_a_boolean_metric_as_a_share_and_its_difference_in_points() {
    let root = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("a boolean measure");
    fs::create_dir_all(&root).unwrap();
    let files = [
        (
            "project.yaml",
            "version: 1
start: main
include: { state: state.yaml, graphs: main.yaml, policies: policies.yaml, metrics: metrics.yaml }
",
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
    type: choice
    options:
      low: { next: b }
      high: { do: [{ set: x, to: 1 }], next: b }
  b: { type: end }
",
        ),
        (
            "policies.yaml",
            "w: { type: weighted, scores: { main.a: { low: \"1\", high: \"0\" } } }\n",
        ),
        ("metrics.yaml", "up: { value: \"x > 0\", at: run_end }\n"),
    ];
    for (name, content) in files {
        fs::write(root.join(name), content).unwrap();
    }
    let output = Command::new(env!("CARGO_BIN_EXE_mcb"))
        .args(["options", "--runs", "10"])
        .arg(&root)
        .output()
        .unwrap();
    assert!(output.status.success(), "{}", text(&output.stderr));
    let found = text(&output.stdout);
    for part in [
        "The policy's own choice: up 0%",
        "share",
        "difference, points",
        "100%",
        "+100 [",
    ] {
        assert!(found.contains(part), "no {part:?} in:\n{found}");
    }
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn a_failed_trial_gives_the_command_that_leads_up_to_it() {
    let root = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("a failing option");
    fs::create_dir_all(&root).unwrap();
    let main = "version: 1
start: main
include: { state: state.yaml, graphs: main.yaml, policies: policies.yaml, metrics: metrics.yaml }
";
    let graph = "id: main
entry: a
nodes:
  a:
    type: choice
    options:
      keep: { next: b }
      bad: { do: [{ set: x, to: \"1 / x\" }], next: b }
  b: { type: end }
";
    let files = [
        ("project.yaml", main),
        (
            "state.yaml",
            "variables:\n  x: { type: number, start: 0 }\n",
        ),
        ("main.yaml", graph),
        (
            "policies.yaml",
            "w: { type: weighted, scores: { main.a: { keep: \"1\", bad: \"0\" } } }\n",
        ),
        ("metrics.yaml", "x: { value: \"x\", at: run_end }\n"),
    ];
    for (name, content) in files {
        fs::write(root.join(name), content).unwrap();
    }
    let mcb = env!("CARGO_BIN_EXE_mcb");
    let output = Command::new(mcb)
        .arg("options")
        .arg(&root)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty());
    let found = text(&output.stderr);
    let message = "run 0 under policy 'w' failed after trying 'bad' at visit 1 of main.a: ";
    assert!(found.contains(message), "{found}");
    assert!(found.contains("what comes later there differs"), "{found}");
    let command = found.lines().last().unwrap().trim();
    assert!(
        command.ends_with(" --policy w --seed 1 --run 0 --campaign 1"),
        "{found}"
    );

    // The same project without the choice has nothing to try.
    fs::write(
        root.join("main.yaml"),
        "id: main\nentry: a\nnodes:\n  a: { type: end }\n",
    )
    .unwrap();
    fs::write(root.join("policies.yaml"), "w: { type: random }\n").unwrap();
    let output = Command::new(mcb)
        .arg("options")
        .arg(&root)
        .output()
        .unwrap();
    let found = text(&output.stdout);
    assert!(found.contains("no choice nodes"), "{found}");
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn combos_ranks_every_pair_and_counts_neither_as_run_does() {
    let arguments = ["combos", "--runs", "600", "--json"];
    let found = json(&arguments, "tower");
    assert_eq!(found["runs"], 600);
    assert_eq!((&found["screen"], &found["top"]), (&0.into(), &10.into()));
    assert_eq!(found["measure"]["measure"], "win");
    assert_eq!(
        (&found["into"], &found["at"]),
        (&"owned".into(), &Value::Null)
    );
    assert_eq!(
        (&found["tried"], found["items"].as_array().unwrap().len()),
        (&10.into(), 5)
    );
    let run = json(&["run", "--runs", "600", "--json"], "tower");
    for policy in 0..3 {
        let [found, run] = [&found, &run].map(|r| &r["policies"][policy]);
        assert_eq!(found["granted"], 600);
        assert_eq!(found["pairs"].as_array().unwrap().len(), 10);
        let outcomes = run["outcomes"].as_array().unwrap();
        let win = outcomes.iter().find(|o| o["outcome"] == "win").unwrap();
        assert_eq!(found["normal"]["mean"], win["share"]);
    }
    let one = json(&[&arguments[..], &["--threads", "1"]].concat(), "tower");
    assert_eq!(one, found);

    let fewer = [
        "combos",
        "--runs",
        "50",
        "--screen",
        "40",
        "--top",
        "2",
        "--measure",
        "gold_left",
        "--policy",
        "random",
        "--json",
    ];
    let found = json(&fewer, "tower");
    assert_eq!((&found["screen"], &found["top"]), (&40.into(), &2.into()));
    assert_eq!(found["measure"]["measure"], "gold_left");
    assert_eq!(found["policies"][0]["pairs"].as_array().unwrap().len(), 2);
}

#[test]
fn combos_writes_a_table_for_each_policy() {
    let output = mcb(&["combos", "--runs", "200"], "tower");
    assert!(output.status.success(), "{}", text(&output.stderr));
    let found = text(&output.stdout);
    for part in [
        "Tower: pairs of items by win, 200 runs for each, seed 1",
        "5 items tried, 10 pairs, given into owned when a run begins.",
        "=== combo_seeker ===",
        "Normal win ",
        "A alone",
        "loaded_dice + glass_blade",
    ] {
        assert!(found.contains(part), "no {part:?} in:\n{found}");
    }
    assert!(!found.contains("Screening"), "{found}");
    let widest = found.lines().map(|line| line.chars().count()).max();
    assert!(widest.unwrap() <= 100, "{found}");
    let output = mcb(&["combos", "--runs", "20", "--top", "1"], "tower");
    let found = text(&output.stdout);
    let kept = "All were tried with 2,000 runs, and the highest measured again.";
    assert!(found.contains(kept), "{found}");
    assert!(
        found.contains("Screening could miss combos up to +"),
        "{found}"
    );
    assert!(!found.contains("down to"), "{found}");

    let output = mcb(&["combos", "--runs", "20", "--top", "3"], "tower");
    let found = text(&output.stdout);
    assert!(
        found.contains("the 2 highest and 1 lowest measured again."),
        "{found}"
    );
    assert!(found.contains(", and down to -"), "{found}");
    let widest = found.lines().map(|line| line.chars().count()).max();
    assert!(widest.unwrap() <= 100, "{found}");

    let output = mcb(&["combos"], "coinflip");
    assert_eq!(output.status.code(), Some(1));
    let found = text(&output.stderr);
    assert!(found.contains("no `combos` block"), "{found}");
    assert!(found.contains("combos:\n  into: owned"), "{found}");
    let output = mcb(&["combos", "--measure", "gold"], "tower");
    let found = text(&output.stderr);
    assert!(found.contains("no measure called 'gold'"), "{found}");
}

/// A project of its own in a folder, with one item to fail with.
fn combo_project(name: &str, items: &str, graph: &str) -> PathBuf {
    let root = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name);
    fs::create_dir_all(&root).unwrap();
    let main = "version: 1
start: main
include: { state: state.yaml, items: items.yaml, graphs: main.yaml }
combos: { into: owned, measure: x }
";
    let main = main.replace(
        "graphs: main.yaml",
        "graphs: main.yaml, metrics: metrics.yaml",
    );
    let files = [
        ("project.yaml", main.as_str()),
        (
            "state.yaml",
            "variables:\n  x: { type: number, start: 0 }\ncollections:\n  owned: {}\n",
        ),
        ("items.yaml", items),
        ("main.yaml", graph),
        ("metrics.yaml", "x: { value: \"x\", at: run_end }\n"),
    ];
    for (name, content) in files {
        fs::write(root.join(name), content).unwrap();
    }
    root
}

#[test]
fn long_names_of_a_pair_take_a_line_of_their_own() {
    let items = "an_item_with_a_very_long_name_which_is_the_first: {}
an_item_with_a_very_long_name_which_is_the_other: {}
";
    let graph = "id: main\nentry: a\nnodes:\n  a: { type: end }\n";
    let root = combo_project("long names", items, graph);
    let output = Command::new(env!("CARGO_BIN_EXE_mcb"))
        .args(["combos", "--runs", "10"])
        .arg(&root)
        .output()
        .unwrap();
    assert!(output.status.success(), "{}", text(&output.stderr));
    let found = text(&output.stdout);
    let pair = "\nan_item_with_a_very_long_name_which_is_the_first + \
                an_item_with_a_very_long_name_which_is_the_other\n";
    assert!(found.contains(pair), "{found}");
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn a_failed_combo_gives_the_command_that_shows_it() {
    let items = "a: {}\nb: {}\n";
    let graph = "id: main
entry: a
nodes:
  a: { type: effect, do: [{ set: x, to: \"1 / (2 - count(owned))\" }], next: b }
  b: { type: end }
";
    let root = combo_project("a failing pair", items, graph);
    let mcb = env!("CARGO_BIN_EXE_mcb");
    let output = Command::new(mcb)
        .args(["combos", "--runs", "10", "--seed", "5"])
        .arg(&root)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty());
    let found = text(&output.stderr);
    let message = "run 0 given 'a' and 'b' failed: ";
    assert!(found.contains(message), "{found}");
    let command = found.lines().last().unwrap().trim();
    assert!(
        command.ends_with(" --seed 5 --run 0 --campaign 1 --grant a,b"),
        "{found}"
    );
    // The command as it is, but for the program and folder, which it quotes.
    let arguments: Vec<&str> = command.split(" --").skip(1).collect();
    let arguments = arguments.iter().flat_map(|part| {
        format!("--{part}")
            .split(' ')
            .map(String::from)
            .collect::<Vec<_>>()
    });
    let traced = Command::new(mcb)
        .arg("trace")
        .arg(&root)
        .args(arguments)
        .output()
        .unwrap();
    assert!(traced.status.success(), "{}", text(&traced.stderr));
    let traced = text(&traced.stdout);
    assert!(traced.contains("given a, b in owned"), "{traced}");
    assert!(traced.contains("Failed: "), "{traced}");
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn trace_gives_a_run_the_items_asked_for() {
    let arguments = [
        "trace",
        "--policy",
        "combo_seeker",
        "--grant",
        "glass_blade,loaded_dice",
    ];
    let output = mcb(&arguments, "tower");
    assert!(output.status.success(), "{}", text(&output.stderr));
    let found = text(&output.stdout);
    let given = "1. climb.fight\n   given loaded_dice, glass_blade in owned\n";
    assert!(found.contains(given), "{found}");
    let found = json(&[&arguments[..], &["--json"]].concat(), "tower");
    let event = &found["steps"][0]["events"][0];
    assert_eq!(event["type"], "grant");
    assert_eq!(event["to"], "owned");
    assert_eq!(
        event["items"],
        serde_json::json!(["loaded_dice", "glass_blade"])
    );

    // Three fit, and four do not.
    let four = "loaded_dice,glass_blade,whetstone,lucky_coin";
    let output = mcb(&["trace", "--policy", "random", "--grant", four], "tower");
    let found = text(&output.stdout);
    let never = "The run was never given whetstone, lucky_coin, loaded_dice, glass_blade: \
                 'owned' had no room for them when it began.";
    assert!(found.contains(never), "{found}");

    for (arguments, project, message) in [
        (&["--grant", "sword"][..], "tower", "no item called 'sword'"),
        (
            &["--grant", "whetstone", "--campaign", "2"],
            "tower",
            "only be given without campaigns",
        ),
        (&["--grant", "a"], "coinflip", "needs a `combos` block"),
    ] {
        let policy: &[&str] = if project == "tower" {
            &["--policy", "random"]
        } else {
            &[]
        };
        let output = mcb(&[&["trace"], arguments, policy].concat(), project);
        assert_eq!(output.status.code(), Some(1), "{arguments:?}");
        let found = text(&output.stderr);
        assert!(found.contains(message), "{found}");
    }
}

#[test]
fn tree_writes_json_with_the_shown_children_opened() {
    let found = json(
        &["tree", "--runs", "2000", "--depth", "2", "--json"],
        "tower",
    );
    assert_eq!(found["project"], "Tower");
    assert_eq!((&found["seed"], &found["runs"]), (&1.into(), &2000.into()));
    let node = &found["node"];
    assert_eq!(node["policies"].as_array().unwrap().len(), 3);
    let children = node["children"].as_array().unwrap();
    assert!(!children.is_empty());
    for child in children {
        // Opened if shown and not ended, and no further at depth 2.
        let opened = child["shown"] == true && child["leaf"] == false;
        assert_eq!(child.get("node").is_some(), opened, "{child}");
        if opened {
            let below = child["node"]["children"].as_array().unwrap();
            assert!(below.iter().all(|child| child.get("node").is_none()));
        }
    }
}

/// The paths of the lines of a tree written as text, each with the number of
/// runs that its first policy shows.
fn lines(found: &str) -> Vec<(String, String)> {
    let tree = found.split_once("joined with \" > \".\n").unwrap().1;
    let mut above: Vec<&str> = Vec::new();
    let mut lines = Vec::new();
    let mut waiting = None;
    for line in tree.lines() {
        let label = line.trim_start().split("  ").next().unwrap();
        let chain = label.contains(": ") && label.starts_with(|c: char| c.is_ascii_lowercase());
        let cells = if chain {
            above.truncate((line.len() - line.trim_start().len()) / 2);
            above.push(label);
            waiting = Some(above.join(" > "));
            line.trim_start().strip_prefix(label).unwrap()
        } else {
            line
        };
        // The numbers are on the same line, or else on the next.
        if let Some((_, after)) = cells.split_once(") ")
            && let Some(path) = waiting.take()
        {
            let runs = after.split_whitespace().next().unwrap();
            lines.push((path, runs.replace(',', "")));
        }
    }
    lines
}

#[test]
fn a_line_of_a_tree_can_be_opened() {
    let arguments = [
        "tree", "--runs", "2000", "--depth", "2", "--policy", "random",
    ];
    let output = mcb(&arguments, "tower");
    assert!(output.status.success(), "{}", text(&output.stderr));
    let found = text(&output.stdout);
    let lines = lines(&found);
    assert!(lines.len() >= 4, "{found}");
    for (path, runs) in lines {
        let opened = json(
            &[&arguments[..], &["--json", "--open", &path]].concat(),
            "tower",
        );
        let here = &opened["node"]["policies"][0]["here"]["runs"];
        assert_eq!(here.to_string(), runs, "{path}");
    }

    let path = "climb.fight: cleared > climb.at_top: between";
    let output = mcb(&[&arguments[..], &["--open", path]].concat(), "tower");
    let found = text(&output.stdout);
    assert!(found.contains(&format!("\nAt {path}\n")), "{found}");
}

#[test]
fn a_forced_line_of_a_tree_is_listed_and_opened() {
    let arguments = [
        "tree",
        "--runs",
        "2000",
        "--depth",
        "1",
        "--policy",
        "big_spender",
    ];
    let output = mcb(&arguments, "tower");
    assert!(output.status.success(), "{}", text(&output.stderr));
    let found = text(&output.stdout);
    let note = "A line with 'force' plays the same runs again with that option: give its path \
                to --open.\n";
    assert!(found.contains(note), "{found}");
    let path = "climb.fight: cleared > climb.at_top: between > force climb.between: train";
    // A sibling of its child, at the same indent.
    assert!(found.contains(&format!("\n{path}\n")), "{found}");
    assert!(found.contains(" could: 1,"), "{found}");

    let found = json(&[&arguments[..], &["--json"]].concat(), "tower");
    let untaken = &found["node"]["untaken"][0];
    assert_eq!(untaken["child"], 0);
    assert_eq!(untaken["path"][2]["forced"], true);
    assert!(untaken["path"][0].get("forced").is_none());

    let opened = json(
        &[&arguments[..], &["--json", "--open", path]].concat(),
        "tower",
    );
    let held = &opened["node"]["policies"][0];
    assert_eq!(held["here"]["runs"], untaken["policies"][0]);
    assert_eq!(held["what_if"]["runs"], untaken["policies"][0]);

    let output = mcb(&[&arguments[..], &["--open", path]].concat(), "tower");
    let found = text(&output.stdout);
    for part in [
        "\nWhat the force changes, for the same runs\nbig_spender: could take it: ",
        "win points -",
        "floor_reached",
    ] {
        assert!(found.contains(part), "{found}");
    }
}

#[test]
fn a_force_that_cannot_be_is_refused() {
    let choice = "climb.fight: cleared > climb.at_top: between";
    for (path, message) in [
        (
            "force climb.fight: cleared".to_string(),
            "'climb.fight' is not a choice: only the option or item of a choice can be forced",
        ),
        (
            format!("{choice} > force climb.between: shp"),
            "'climb.between' has no way 'shp' (did you mean 'shop'?)",
        ),
        // No run fails the first fight and still chooses.
        (
            "climb.fight: failed > force climb.between: train".to_string(),
            "no run takes this path; the longest part of it that runs take is: \
             climb.fight: failed",
        ),
    ] {
        let output = mcb(&["tree", "--runs", "50", "--open", &path], "tower");
        assert_eq!(output.status.code(), Some(1), "{path}");
        assert!(output.stdout.is_empty());
        let error = text(&output.stderr);
        assert!(error.contains(message), "{error}");
    }
}

#[test]
fn tree_says_what_is_wrong() {
    for (arguments, message) in [
        (
            &["tree", "--runs", "50", "--open", "climb.fight"][..],
            "write 'graph.node: way'",
        ),
        (
            &["tree", "--runs", "50", "--open", "climb.cellar: x"],
            "no node called 'climb.cellar'",
        ),
        (
            &["tree", "--runs", "50", "--unfold", "cellar"],
            "the project has: climb, fight, shop",
        ),
    ] {
        let output = mcb(arguments, "tower");
        assert_eq!(output.status.code(), Some(1));
        assert!(output.stdout.is_empty());
        let error = text(&output.stderr);
        assert!(error.contains(message), "{error}");
    }
}

#[test]
fn a_tree_of_two_policies_has_a_line_for_the_gap_between_them() {
    let arguments = [
        "tree", "--runs", "500", "--depth", "1", "--policy", "random",
    ];
    let gaps = |more: &[&str]| {
        let output = mcb(&[&arguments[..], more].concat(), "tower");
        assert!(output.status.success(), "{}", text(&output.stderr));
        let found = text(&output.stdout);
        let lines = found.lines().filter(|line| line.contains(" less "));
        lines.map(str::to_string).collect::<Vec<_>>()
    };
    assert!(gaps(&[]).is_empty());
    let lines = gaps(&["--policy", "big_spender"]);
    let [line] = &lines[..] else {
        panic!("{lines:?}");
    };
    assert!(
        line.starts_with("big_spender less random: win points "),
        "{line}"
    );
    assert!(line.contains(", floor_reached "), "{line}");
    // Every run gets to the start under both.
    assert!(line.ends_with(", here points 0 [0, 0]"), "{line}");
}

#[test]
fn a_tree_has_the_exact_chances_beside_the_sampled_ones_or_says_why_not() {
    let run = |arguments: &[&str], project: &str| {
        let output = mcb(arguments, project);
        assert!(output.status.success(), "{}", text(&output.stderr));
        text(&output.stdout)
    };
    let found = run(&["tree", "--runs", "500", "--depth", "1"], "coinflip");
    assert!(
        found.contains("\nExact from the start, 1 state\n"),
        "{found}"
    );
    assert!(found.contains("= 68.256%"), "{found}");
    assert!(found.contains("= 60%"), "{found}");
    let found = run(
        &["tree", "--runs", "500", "--depth", "1", "--most", "1"],
        "tower",
    );
    assert!(
        found.contains("random: Not exact: there are more than 1 states"),
        "{found}"
    );
    assert!(!found.contains(" = "), "{found}");
    // The limit has digit groups, and only the text says how to raise it.
    let small = ["tree", "--runs", "500", "--depth", "1", "--most", "1000"];
    let found = run(&small, "tower");
    let why = "there are more than 1,000 states to follow";
    assert!(found.contains(why), "{found}");
    assert!(found.contains("(raise it with --most)"), "{found}");
    let found = run(&[&small[..], &["--json"]].concat(), "tower");
    assert!(found.contains(why), "{found}");
    assert!(!found.contains("raise it"), "{found}");
    // Three policies are too wide for the exact chances to stand beside the others.
    let found = run(&["tree", "--runs", "10000", "--depth", "1"], "tower");
    assert!(
        found
            .lines()
            .any(|line| line.trim_start().starts_with("= ")),
        "{found}"
    );
}

#[test]
fn tree_search_finds_names_and_formulas_and_its_paths_open() {
    let arguments = ["tree", "--runs", "2000", "--policy", "random"];
    let run = |more: &[&str]| {
        let output = mcb(&[&arguments[..], more].concat(), "tower");
        assert!(output.status.success(), "{}", text(&output.stderr));
        text(&output.stdout)
    };
    let found = run(&["--search", "lucky_coin"]);
    assert!(
        found.contains("Search for the name 'lucky_coin': an item."),
        "{found}"
    );
    assert!(found.contains("runs that found it"), "{found}");
    let found = run(&["--find", "floor >= 3"]);
    assert!(
        found.contains("Search for the formula: floor >= 3"),
        "{found}"
    );
    let folded = run(&["--search", "shop.buy"]);
    assert!(
        folded.contains("`shop.buy` is inside the folded graph `shop`"),
        "{folded}"
    );
    assert!(folded.contains("No run found it."), "{folded}");

    for more in [["--search", "lucky_coin"], ["--find", "floor >= 3"]] {
        let found = json(&[&arguments[..], &more, &["--json"]].concat(), "tower");
        assert_eq!(found["runs"], 2000);
        let found = &found["found"];
        let all = found["policies"][0]["runs"].as_u64().unwrap();
        assert!(all > 0 && all <= 2000);
        // Each path is as `--open` takes it, and is a line of the text.
        let written = run(&more);
        let path = found["paths"][0]["path"].as_array().unwrap();
        let path: Vec<String> = path
            .iter()
            .map(|step| {
                format!(
                    "{}: {}",
                    step["node"].as_str().unwrap(),
                    step["way"].as_str().unwrap()
                )
            })
            .collect();
        let path = path.join(" > ");
        assert!(
            written.lines().any(|line| line.starts_with(&path)),
            "{written}"
        );
        let opened = json(
            &[&arguments[..], &["--json", "--open", &path]].concat(),
            "tower",
        );
        let here = opened["node"]["policies"][0]["here"]["runs"]
            .as_u64()
            .unwrap();
        assert!(here >= found["paths"][0]["policies"][0]["runs"].as_u64().unwrap());
    }

    let output = mcb(&["tree", "--runs", "50", "--find", "flor > 1"], "tower");
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty());
    let error = text(&output.stderr);
    assert!(error.contains("no variable called 'flor'"), "{error}");
    let both = ["tree", "--search", "a", "--find", "b"];
    assert_eq!(mcb(&both, "tower").status.code(), Some(2));
}

#[test]
fn several_paths_are_opened_in_turn_and_a_lost_one_says_so() {
    let kept = "climb.fight: cleared > climb.at_top: between";
    let lost = "climb.fight: cleared > climb.at_top: nowhere";
    let arguments = [
        "tree", "--runs", "500", "--depth", "1", "--policy", "random",
    ];
    let several = [&arguments[..], &["--open", lost, "--open", kept]].concat();
    let output = mcb(&several, "tower");
    assert_eq!(output.status.code(), Some(1));
    let found = text(&output.stdout);
    assert!(
        found.contains(&format!("At {lost}\nno run takes this path")),
        "{found}"
    );
    assert!(
        found.contains("is: climb.fight: cleared"),
        "the part that is reached: {found}"
    );
    assert!(found.contains(&format!("\nAt {kept}\n")), "{found}");

    let output = mcb(&[&several[..], &["--json"]].concat(), "tower");
    assert_eq!(output.status.code(), Some(1));
    let found: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert!(found.get("node").is_none());
    let nodes = found["nodes"].as_array().unwrap();
    assert_eq!(nodes.len(), 2);
    assert_eq!(nodes[0]["lost"]["taken"][0]["way"], "cleared");
    assert_eq!(nodes[0]["path"][1]["way"], "nowhere");
    // The kept one is as `--open` gives it alone.
    let alone = [&arguments[..], &["--json", "--open", kept]].concat();
    assert_eq!(nodes[1], json(&alone, "tower")["node"]);

    // One lost path alone fails as before.
    let output = mcb(&[&arguments[..], &["--open", lost]].concat(), "tower");
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty());
}

#[test]
fn tree_search_shows_each_collection_and_lists_the_paths_of_one() {
    let arguments = [
        "tree",
        "--runs",
        "2000",
        "--policy",
        "random",
        "--search",
        "lucky_coin",
    ];
    let with = |more: &[&str]| {
        let output = mcb(&[&arguments[..], more].concat(), "tower");
        assert!(output.status.success(), "{}", text(&output.stderr));
        text(&output.stdout)
    };
    let any = with(&[]);
    for row in ["runs that found it", "in owned", "in offers"] {
        assert!(
            any.lines().any(|line| line.starts_with(row)),
            "{row}: {any}"
        );
    }
    assert!(any.contains("The path to the first step found"), "{any}");
    let owned = with(&["--in", "owned"]);
    assert!(
        owned.contains("The path to the first step after which 'owned' held it"),
        "{owned}"
    );
    // The same shares, and other paths.
    let shares = |found: &str| found.split("The path").next().unwrap().to_string();
    assert_eq!(shares(&any), shares(&owned));
    assert_ne!(any, owned);

    let found = |more: &[&str]| json(&[&arguments[..], &["--json"], more].concat(), "tower");
    let all = found(&[]);
    assert_eq!(found(&["--in", "owned"]), all);
    assert_eq!(all["found"]["held"][0]["collection"], "owned");
    assert_eq!(all["found"]["held"][1]["collection"], "offers");

    let failed = |more: &[&str]| {
        let output = mcb(&[more, &["--policy", "random"]].concat(), "tower");
        assert_eq!(output.status.code(), Some(1), "{more:?}");
        text(&output.stderr)
    };
    let error = failed(&["tree", "--search", "lucky_coin", "--in", "owed"]);
    assert!(
        error.contains("no collection called 'owed' (did you mean 'owned'?)"),
        "{error}"
    );
    let error = failed(&["tree", "--search", "shop.buy", "--in", "owned"]);
    assert!(
        error.contains("'--in' needs an item: no item is called 'shop.buy'"),
        "{error}"
    );
    for wrong in [
        &["tree", "--in", "owned"][..],
        &["tree", "--find", "floor > 1", "--in", "owned"],
    ] {
        assert_eq!(mcb(wrong, "tower").status.code(), Some(2), "{wrong:?}");
    }

    // A policy that never buys owns nothing that it saw.
    let output = mcb(
        &[
            "tree",
            "--runs",
            "2000",
            "--policy",
            "combo_seeker",
            "--search",
            "lucky_coin",
            "--in",
            "owned",
        ],
        "tower",
    );
    assert!(output.status.success(), "{}", text(&output.stderr));
    let none = text(&output.stdout);
    assert!(none.contains("No run had it in 'owned'."), "{none}");
}
