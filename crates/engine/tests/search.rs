//! [`Tree::search`]: the first step of each run that has a name, or after which a formula is true.

mod common;

use std::num::{NonZeroU64, NonZeroUsize};
use std::sync::Arc;

use mcbuilder_engine::report::{
    Chance, Found, FoundPath, Matched, OtherPaths, Search, Searched, Tree, TreeError, TreeSettings,
    TreeStep,
};
use mcbuilder_engine::runtime::Model;
use mcbuilder_engine::{Registry, load};

use crate::common::{Small, Tower, all_policies, main_graph, registry, tree};

const RUNS: u64 = 4000;

fn name(tree: &Tree, name: &str) -> Found {
    tree.search(&Search::Name(name.to_string()), |_| {})
        .unwrap()
}

fn formula(tree: &Tree, source: &str) -> Found {
    tree.search(&Search::Formula(source.to_string()), |_| {})
        .unwrap()
}

fn texts(found: &Found) -> Vec<String> {
    found
        .paths
        .iter()
        .map(|p| TreeStep::path_text(&p.path))
        .collect()
}

fn runs_of(path: &FoundPath, policy: usize) -> u64 {
    path.policies[policy].map_or(0, |chance| chance.runs)
}

/// Every share is of all runs, and the paths listed and not listed add up to those found.
#[track_caller]
fn adds_up(found: &Found, runs: u64) {
    for (index, total) in found.policies.iter().enumerate() {
        assert_eq!(total.share, total.runs as f64 / runs as f64);
        let listed: u64 = found.paths.iter().map(|p| runs_of(p, index)).sum();
        assert_eq!(listed + found.others.runs[index], total.runs);
    }
}

/// The mean of a `run_end` metric over all runs, times the runs, for each policy.
fn counted(tree: &Tree, metric: &str) -> Vec<u64> {
    let root = tree.open(&[], |_| {}).unwrap();
    let count = |follows: &mcbuilder_engine::report::Follows| {
        let found = follows.metrics.iter().find(|m| m.metric == metric);
        let count = found.unwrap().mean * tree.info().runs as f64;
        assert!((count - count.round()).abs() < 1e-6);
        count.round() as u64
    };
    let each = root.policies.iter();
    each.map(|p| count(p.follows.as_ref().unwrap())).collect()
}

/// Every path opens, and gives a node with those runs or more.
#[track_caller]
fn opens(tree: &Tree, found: &Found) {
    for path in &found.paths {
        let node = tree.open(&path.path, |_| {}).unwrap();
        for (index, policy) in node.policies.iter().enumerate() {
            assert!(policy.here.runs >= runs_of(path, index));
        }
    }
}

fn tower() -> Arc<Model> {
    let tower = Tower::new().append(
        "metrics.yaml",
        "third_floor: { value: \"floor >= 3\", at: run_end }\n",
    );
    let project = tower.load().into_project().unwrap();
    Arc::new(Model::new(&project, &registry()).unwrap())
}

#[test]
fn a_formula_finds_the_runs_that_a_metric_of_it_counts() {
    let tree = tree(&tower(), RUNS, &[]);
    let found = formula(&tree, "floor >= 3");
    let found_runs: Vec<u64> = found.policies.iter().map(|c| c.runs).collect();
    assert_eq!(found_runs, counted(&tree, "third_floor"));
    assert!(found_runs.iter().any(|&runs| runs > 0 && runs < RUNS));
    assert_eq!(
        found.search,
        Searched::Formula {
            formula: "floor >= 3".to_string()
        }
    );
    adds_up(&found, RUNS);
    opens(&tree, &found);
}

/// `main` calls `grant` twice, and each call gives `marker` with chance 1/4, in a folded graph.
fn planted() -> Arc<Model> {
    let main = main_graph(
        "  a: { type: call, graph: grant, next: { got: b, none: b } }
  b: { type: call, graph: grant, next: { got: c, none: c } }
  c: { type: end }
",
    );
    let grant = "id: grant
entry: roll
nodes:
  roll: { type: chance, outcomes: { yes: { weight: 1, next: give }, no: { weight: 3, next: none } } }
  give: { type: chance, draw: { from: items, count: 1, into: hand }, next: got }
  got: { type: end, outcome: got }
  none: { type: end, outcome: none }
";
    let files = |file: &str| {
        Ok(match file {
            "project.yaml" => {
                "version: 1\nstart: main\nlimits: { steps: 100 }\ninclude: { state: state.yaml, \
                 items: items.yaml, graphs: [main.yaml, grant.yaml], metrics: metrics.yaml }\n"
            }
            "state.yaml" => "collections:\n  hand: {}\n",
            "items.yaml" => "marker: {}\n",
            "metrics.yaml" => "marked: { value: \"count(hand) > 0\", at: run_end }\n",
            "main.yaml" => &main,
            _ => grant,
        }
        .to_string())
    };
    let project = load(&Registry::default(), files).into_project().unwrap();
    Arc::new(Model::new(&project, &Registry::default()).unwrap())
}

#[test]
fn a_name_finds_an_item_planted_in_a_folded_graph_at_its_chance() {
    let tree = tree(&planted(), 10_000, &[]);
    let found = name(&tree, "marker");
    assert_eq!(
        found.search,
        Searched::Name {
            name: "marker".to_string(),
            matched: vec![Matched::Item],
        }
    );
    assert!(found.notes.is_empty());
    let all = found.policies[0];
    assert!(all.low <= 7.0 / 16.0 && 7.0 / 16.0 <= all.high, "{all:?}");
    assert_eq!(vec![all.runs], counted(&tree, "marked"));
    assert_eq!(texts(&found), ["main.a: got", "main.a: none > main.b: got"]);
    assert_eq!(found.paths[0].path[0].graph.as_deref(), Some("grant"));
    adds_up(&found, 10_000);
    opens(&tree, &found);
}

#[test]
fn a_node_has_at_each_path_the_runs_that_get_there() {
    let tree = tree(&planted(), RUNS, &[]);
    let found = name(&tree, "main.b");
    assert_eq!(found.paths.len(), 4);
    assert_eq!(found.policies[0].runs, RUNS);
    for path in &found.paths {
        let node = tree.open(&path.path, |_| {}).unwrap();
        assert_eq!(node.policies[0].here.runs, runs_of(path, 0));
    }
    // A bare name stands for the node that has it.
    assert_eq!(name(&tree, "b").paths, found.paths);
    // The likeliest first.
    let counts: Vec<u64> = found.paths.iter().map(|p| runs_of(p, 0)).collect();
    assert!(counts.is_sorted_by(|a, b| a >= b));
}

#[test]
fn a_name_only_inside_folds_has_a_note_and_no_paths() {
    let model = planted();
    let folded = tree(&model, 100, &[]);
    let found = name(&folded, "grant.roll");
    assert_eq!(
        found.notes,
        ["`grant.roll` is inside the folded graph `grant`: unfold it to find its steps."]
    );
    assert!(found.paths.is_empty());
    assert_eq!(found.policies[0].runs, 0);
    let way = name(&folded, "yes");
    assert_eq!(
        way.notes,
        ["The way `yes` is inside the folded graph `grant`: unfold it to find its steps."]
    );
    // An outcome of the graph is the way of its call, though the node of that name is inside.
    let outcome = name(&folded, "got");
    assert_eq!(
        outcome.notes,
        ["`grant.got` is inside the folded graph `grant`: unfold it to find its steps."]
    );
    assert!(outcome.policies[0].runs > 0);

    let open = tree(&model, 100, &["grant"]);
    let found = name(&open, "grant.roll");
    assert!(found.notes.is_empty());
    assert_eq!(found.policies[0].runs, 100);
}

#[test]
fn a_search_says_what_is_wrong() {
    let tree = tree(&planted(), 100, &[]);
    let error = |search: Search| match tree.search(&search, |_| {}) {
        Err(TreeError::Search(message)) => message,
        other => panic!("{other:?}"),
    };
    assert_eq!(
        error(Search::Name("markr".to_string())),
        "no node, outcome, option or item is called 'markr' (did you mean 'marker'?)"
    );
    let formula = |source: &str| error(Search::Formula(source.to_string()));
    assert!(formula("count(hand) >").contains("expected"));
    assert!(formula("count(hand) + 1").contains("this needs true or false"));
    assert!(formula("flor > 1").contains("no variable called 'flor'"));
    assert!(formula("item.cost > 1").contains("there is no item here"));
    // A fault in a run names the policy and the run.
    let failed = tree.search(&Search::Formula("1 / count(hand) > 0".to_string()), |_| {});
    let Err(TreeError::Run(failed)) = failed else {
        panic!("{failed:?}");
    };
    assert!(failed.to_string().contains("search: formula"), "{failed}");
}

/// Two policies that choose differently at `a`, and go on to a chance node.
fn chosen() -> Arc<Model> {
    let small = Small {
        state: "variables:\n  phase: { type: text, values: [a, b], start: a }\n\
                collections:\n  hand: { start: { pear: 1 } }\n",
        items: "apple: {}\npear: {}\n",
        policies: "left: { type: weighted, scores: { main.a: { left: \"1\", right: \"0\" } } }
random: { type: random }\n",
        nodes: "  a: { type: choice, options: { left: { next: b }, right: { next: b } } }
  b: { type: chance, outcomes: { stay: { weight: 1, next: z }, turn: { weight: 1, next: c } } }
  c: { type: effect, do: [{ set: phase, to: \"'b'\" }], next: d }
  d: { type: chance, outcomes: { on: { weight: 1, next: z }, off: { weight: 1, next: z } } }
  z: { type: end }
",
        ..Small::default()
    };
    Arc::new(small.build())
}

#[test]
fn a_formula_reads_texts_and_is_checked_at_the_start() {
    let tree = tree(&chosen(), 1000, &[]);
    let found = formula(&tree, "phase == 'b'");
    assert!(found.policies[0].runs > 300 && found.policies[0].runs < 700);
    for path in texts(&found) {
        assert!(path.ends_with("main.b: turn"), "{path}");
    }
    let at_start = formula(&tree, "phase == 'a'");
    assert_eq!(texts(&at_start), [""]);
    assert_eq!(at_start.policies[0].runs, 1000);
    // As an item that is held at the start.
    let held = name(&tree, "pear");
    assert_eq!(texts(&held), [""]);
    assert!(name(&tree, "apple").paths.is_empty());
}

#[test]
fn each_policy_finds_what_it_finds_alone() {
    let model = chosen();
    let merged = tree(&model, 1000, &[]);
    let searches = [
        Search::Name("turn".to_string()),
        Search::Name("left".to_string()),
        Search::Formula("phase == 'b'".to_string()),
    ];
    for search in searches {
        let all = merged.search(&search, |_| {}).unwrap();
        for (index, policy) in all_policies(&model).into_iter().enumerate() {
            let settings = TreeSettings {
                runs: NonZeroU64::new(1000).unwrap(),
                threads: NonZeroUsize::MIN,
                ..TreeSettings::new(vec![policy])
            };
            let alone = model.tree(settings, |_| {}).unwrap();
            let alone = alone.search(&search, |_| {}).unwrap();
            assert_eq!(all.policies[index], alone.policies[0]);
            let of_all = all.paths.iter().filter(|p| p.policies[index].is_some());
            assert_eq!(of_all.clone().count(), alone.paths.len());
            for path in of_all {
                let one = alone.paths.iter().find(|one| one.path == path.path);
                assert_eq!(one.unwrap().policies[0], path.policies[index]);
            }
        }
    }
}

#[test]
fn the_likeliest_twenty_paths_are_listed_and_the_rest_counted() {
    let tree = tree(&tower(), 2000, &["fight"]);
    let found = formula(&tree, "floor >= 3");
    assert_eq!(found.paths.len(), 20);
    assert!(found.others.paths > 0);
    adds_up(&found, 2000);
}

/// Each policy's runs, the number of paths, and the runs and text of the first path.
type Summary = ([u64; 3], usize, [u64; 3], &'static str);

#[track_caller]
fn same(policies: &[Chance], paths: &[FoundPath], others: &OtherPaths, expected: Summary) {
    let (runs, count, first, text) = expected;
    let found: Vec<u64> = policies.iter().map(|chance| chance.runs).collect();
    assert_eq!(found, runs);
    assert_eq!((paths.len(), others.paths), (count, 0));
    let found: Vec<u64> = (0..3).map(|policy| runs_of(&paths[0], policy)).collect();
    assert_eq!(found, first);
    assert_eq!(TreeStep::path_text(&paths[0].path), text);
}

#[test]
fn an_item_is_counted_anywhere_and_in_each_collection() {
    let tree = tree(&tower(), 2000, &[]);
    let shop = "climb.fight: cleared > climb.at_top: between > climb.between: shop";
    let twice = format!("{shop} > {shop}").leak();
    // What a search of one collection alone gave, anywhere and then in `owned` and `offers`.
    let cases: [(&str, [Summary; 3]); 2] = [
        (
            "lucky_coin",
            [
                ([874, 1387, 1340], 14, [457, 942, 942], shop),
                ([445, 489, 0], 14, [192, 489, 0], shop),
                ([500, 898, 1340], 13, [265, 453, 942], shop),
            ],
        ),
        (
            "loaded_dice",
            [
                ([499, 1077, 649], 15, [207, 417, 417], shop),
                ([213, 652, 630], 13, [71, 345, 391], shop),
                ([302, 448, 26], 14, [40, 212, 0], twice),
            ],
        ),
    ];
    for (item, [anywhere, owned, offers]) in cases {
        let found = name(&tree, item);
        adds_up(&found, 2000);
        same(&found.policies, &found.paths, &found.others, anywhere);
        let collections: Vec<&str> = found.held.iter().map(|h| h.collection.as_str()).collect();
        assert_eq!(collections, ["owned", "offers"]);
        for (held, expected) in found.held.iter().zip([owned, offers]) {
            same(&held.policies, &held.paths, &held.others, expected);
            for (index, (held_by, all)) in held.policies.iter().zip(&found.policies).enumerate() {
                let listed: u64 = held.paths.iter().map(|p| runs_of(p, index)).sum();
                assert_eq!(listed + held.others.runs[index], held_by.runs);
                assert!(held_by.runs <= all.runs);
            }
            // At each path, the runs that found the item there hold it.
            for path in &held.paths {
                let node = tree.open(&path.path, |_| {}).unwrap();
                for (index, policy) in node.policies.iter().enumerate() {
                    let Some(state) = &policy.state else {
                        assert_eq!(runs_of(path, index), 0);
                        continue;
                    };
                    let collection = state.collections.iter();
                    let mut collection = collection.filter(|c| c.collection == held.collection);
                    let items = &collection.next().unwrap().items;
                    let share = items
                        .iter()
                        .find(|i| i.item == item)
                        .map_or(0.0, |i| i.share);
                    assert!(share * policy.here.runs as f64 + 1e-6 >= runs_of(path, index) as f64);
                }
            }
        }
    }
}

#[test]
fn only_an_item_has_collections_and_only_those_that_held_it() {
    let tree = tree(&planted(), 4000, &[]);
    let found = name(&tree, "marker");
    // `grant` draws it into `hand`, and no other collection gets it.
    assert_eq!(found.held.len(), 1);
    assert_eq!(found.held[0].collection, "hand");
    assert_eq!(found.held[0].paths, found.paths);
    assert_eq!(found.held[0].policies, found.policies);
    assert!(name(&tree, "main.b").held.is_empty());
    assert!(formula(&tree, "true").held.is_empty());

    let error = |result: Result<(), TreeError>| match result {
        Err(TreeError::Search(message)) => message,
        other => panic!("{other:?}"),
    };
    tree.check_item("marker").unwrap();
    tree.check_collection("hand").unwrap();
    assert_eq!(
        error(tree.check_collection("hnd")),
        "no collection called 'hnd' (did you mean 'hand'?)"
    );
    assert_eq!(
        error(tree.check_item("markr")),
        "no item is called 'markr' (did you mean 'marker'?)"
    );
    // A node is not an item.
    assert_eq!(
        error(tree.check_item("main.b")),
        "no item is called 'main.b'"
    );
}
