//! Projects for tests: the examples, small ones held in memory, and copies of
//! Tower to break.

// Each test binary uses its own part of this.
#![allow(dead_code)]

use std::collections::BTreeMap;
use std::num::{NonZeroU64, NonZeroUsize};
use std::sync::Arc;

use mcbuilder_engine::formula::Parameter;
use mcbuilder_engine::formula::State;
use mcbuilder_engine::module::{ChanceCall, EffectCall, Input, Module, Use};
use mcbuilder_engine::project::{Project, Scalar};
use mcbuilder_engine::report::{Tree, TreeSettings, TreeStep};
use mcbuilder_engine::runtime::{
    End, Failure, Model, Plan, PolicyId, SimulateError, Snapshot, Solution,
};
use mcbuilder_engine::{Loaded, Registry, load};

/// The module effect that [`Tower::with_modules`] uses.
struct Bonus;

impl Module for Bonus {
    fn inputs(&self) -> Vec<Input> {
        Vec::new()
    }

    fn uses(&self) -> Vec<Use> {
        vec![Use::Effects]
    }

    fn effects(&self, call: &mut EffectCall) -> Result<(), String> {
        call.add("gold", 1.0);
        Ok(())
    }
}

/// The chance module that [`Tower::with_modules`] uses.
struct SwingTable;

impl Module for SwingTable {
    fn inputs(&self) -> Vec<Input> {
        vec![
            Input::required("size", Parameter::Number),
            Input::required("odds", Parameter::Number),
        ]
    }

    fn uses(&self) -> Vec<Use> {
        vec![Use::Chance]
    }

    fn chance(&self, call: &mut ChanceCall) -> Result<(), String> {
        call.weigh("hit", call.number("size").unwrap_or_default());
        call.weigh("crit", call.number("odds").unwrap_or_default());
        Ok(())
    }
}

/// The registry that goes with [`Tower::with_modules`].
pub fn registry() -> Registry {
    let mut registry = Registry::default();
    registry.register_module("bonus", Bonus);
    registry.register_module("swing_table", SwingTable);
    registry
}

pub const FILES: [&str; 9] = [
    "project.yaml",
    "state.yaml",
    "items.yaml",
    "statuses.yaml",
    "policies.yaml",
    "metrics.yaml",
    "graphs/climb.yaml",
    "graphs/fight.yaml",
    "graphs/shop.yaml",
];

#[derive(Clone)]
pub struct Tower(pub BTreeMap<String, String>);

impl Tower {
    pub fn new() -> Self {
        let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/tower");
        let read = |file: &str| {
            let text = std::fs::read_to_string(format!("{root}/{file}")).unwrap();
            (file.to_string(), text.replace("\r\n", "\n"))
        };
        Self(FILES.into_iter().map(read).collect())
    }

    /// Tower using a module in each place the format allows one.
    pub fn with_modules() -> Self {
        Self::new()
            .edit(
                "statuses.yaml",
                "  modifiers:",
                "  stacking: { module: together, with: { when: \"count(owned) > 0\" } }\n  modifiers:",
            )
            .edit(
                "graphs/climb.yaml",
                "[{ add: gold, by: \"2 + floor\" }]",
                "[{ add: gold, by: \"2 + floor\" }, { module: bonus }]",
            )
            .edit(
                "graphs/fight.yaml",
                "    outcomes:\n",
                "    module: swing_table\n    with: { size: 2, odds: \"crit_weight\" }\n    outcomes:\n",
            )
            .edit("graphs/fight.yaml", "weight: 30, ", "")
            .edit("graphs/fight.yaml", "weight: 50, ", "")
            .edit("graphs/fight.yaml", "weight: \"crit_weight\", ", "")
    }

    /// Replaces the first occurrence of `from`, which must exist.
    pub fn edit(mut self, file: &str, from: &str, to: &str) -> Self {
        let text = self.0.get_mut(file).unwrap();
        assert!(text.contains(from), "{file} has no {from:?}");
        *text = text.replacen(from, to, 1);
        self
    }

    pub fn set(mut self, file: &str, text: &str) -> Self {
        self.0.insert(file.to_string(), text.to_string());
        self
    }

    pub fn append(mut self, file: &str, text: &str) -> Self {
        self.0.get_mut(file).unwrap().push_str(text);
        self
    }

    pub fn load(&self) -> Loaded {
        self.load_with(&registry())
    }

    pub fn load_with(&self, registry: &Registry) -> Loaded {
        load(registry, |file| {
            self.0.get(file).cloned().ok_or("no such file".to_string())
        })
    }

    pub fn errors(&self) -> Vec<String> {
        self.load()
            .errors()
            .iter()
            .map(ToString::to_string)
            .collect()
    }

    /// Asserts that exactly these problems are found. Each is given as the
    /// start of the message, through the file and field, and a part of the rest.
    #[track_caller]
    pub fn fails(&self, expected: &[(&str, &str)]) {
        let errors = self.errors();
        for (place, what) in expected {
            assert!(
                errors
                    .iter()
                    .any(|e| e.starts_with(place) && e.contains(what)),
                "no error '{place}… {what}' among {errors:#?}"
            );
        }
        assert_eq!(errors.len(), expected.len(), "{errors:#?}");
    }
}

/// Loads a project from the examples folder.
pub fn example(name: &str) -> Loaded {
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples");
    load(&Registry::default(), |file| {
        std::fs::read_to_string(format!("{root}/{name}/{file}")).map_err(|e| e.to_string())
    })
}

pub fn coinflip() -> Project {
    example("coinflip").into_project().unwrap()
}

pub fn build(project: &Project) -> Model {
    Model::new(project, &Registry::default()).unwrap()
}

/// A project with these variables and graphs, which starts in graph `main`.
pub fn project(limit: u32, variables: &str, graphs: &[&str]) -> Project {
    let files: Vec<String> = (0..graphs.len()).map(|i| format!("g{i}.yaml")).collect();
    let main = format!(
        "version: 1\nstart: main\nlimits: {{ steps: {limit} }}\n\
         include: {{ state: state.yaml, graphs: [{}] }}\n",
        files.join(", ")
    );
    let state = format!("variables:\n{variables}");
    let loaded = load(&Registry::default(), |file| {
        Ok(match file {
            "project.yaml" => main.clone(),
            "state.yaml" => state.clone(),
            _ => graphs[files.iter().position(|f| f == file).unwrap()].to_string(),
        })
    });
    loaded.into_project().unwrap()
}

/// A model of one graph, `main`, with these nodes. `entry` is `a`.
pub fn model(variables: &str, nodes: &str) -> Model {
    build(&project(1000, variables, &[&main_graph(nodes)]))
}

pub fn main_graph(nodes: &str) -> String {
    format!("id: main\nentry: a\nnodes:\n{nodes}")
}

pub const X: &str = "  x: { type: number, start: 0 }\n";

/// `main` calls `count`, which calls itself until `x` is 5 and then `leaf`.
pub fn nested() -> Project {
    let main = main_graph(
        "  a: { type: call, graph: count, next: { odd: b, even: c } }
  b: { type: end, outcome: odd }
  c: { type: end, outcome: even }
",
    );
    let count = "id: count
entry: more
nodes:
  more: { type: effect, do: [{ add: x, by: 1 }], next: enough }
  enough:
    type: check
    cases: [{ if: \"x < 5\", next: again }]
    else: last
  again: { type: call, graph: count, next: { odd: back_odd, even: back_even } }
  back_odd: { type: effect, do: [{ add: returns, by: 1 }], next: odd }
  back_even: { type: effect, do: [{ add: returns, by: 1 }], next: even }
  last: { type: call, graph: leaf, next: pick }
  pick:
    type: chance
    outcomes:
      odd: { weight: 1, next: odd }
      even: { weight: 1, next: even }
  odd: { type: end, outcome: odd }
  even: { type: end, outcome: even }
";
    let leaf = "id: leaf
entry: a
nodes:
  a: { type: end, do: [{ add: x, by: 100 }] }
";
    let variables = format!("{X}  returns: {{ type: number, start: 0 }}\n");
    project(1000, &variables, &[&main, count, leaf])
}

/// A project held in memory, with events and items.
pub struct Small<'a> {
    pub events: &'a str,
    pub limits: &'a str,
    /// The whole state file.
    pub state: &'a str,
    pub items: &'a str,
    pub statuses: &'a str,
    pub policies: &'a str,
    /// The nodes of the one graph, whose entry is `a`.
    pub nodes: &'a str,
}

impl Default for Small<'_> {
    fn default() -> Self {
        Self {
            events: "tick",
            limits: "steps: 1000",
            state: "variables:\n  x: { type: number, start: 0 }\n",
            items: "",
            statuses: "",
            policies: "",
            nodes: "  a: { type: end }\n",
        }
    }
}

impl Small<'_> {
    pub fn load(&self, registry: &Registry) -> Loaded {
        let main = format!(
            "version: 1\nstart: main\nevents: [{}]\nlimits: {{ {} }}\n\
             include: {{ state: state.yaml, items: items.yaml, statuses: statuses.yaml, \
             graphs: main.yaml, policies: policies.yaml }}\n",
            self.events, self.limits
        );
        load(registry, |file| {
            Ok(match file {
                "project.yaml" => main.clone(),
                "state.yaml" => self.state.to_string(),
                "items.yaml" => self.items.to_string(),
                "statuses.yaml" => self.statuses.to_string(),
                "policies.yaml" => self.policies.to_string(),
                _ => main_graph(self.nodes),
            })
        })
    }

    pub fn build_with(&self, registry: &Registry) -> Model {
        let project = self.load(registry).into_project().unwrap();
        Model::new(&project, registry).unwrap()
    }

    pub fn build(&self) -> Model {
        self.build_with(&Registry::default())
    }
}

/// An `effect` node for each `do` list, in order, from `a`, then an end.
pub fn chain(effects: &[&str]) -> String {
    let name = |i: usize| match i {
        0 => "a".to_string(),
        i => format!("n{i}"),
    };
    let mut nodes: String = effects
        .iter()
        .enumerate()
        .map(|(i, effects)| {
            let (this, next) = (name(i), name(i + 1));
            format!("  {this}: {{ type: effect, do: [{effects}], next: {next} }}\n")
        })
        .collect();
    nodes.push_str(&format!("  {}: {{ type: end }}\n", name(effects.len())));
    nodes
}

/// The end of one run.
#[track_caller]
pub fn finish(model: &Model, seed: u64, run: u64) -> Snapshot {
    let mut run = model.start(None, seed, run);
    run.finish().unwrap();
    run.into_snapshot()
}

#[track_caller]
pub fn number(model: &Model, state: &State, name: &str) -> f64 {
    match model.variable(state, name) {
        Some(Scalar::Number(n)) => n,
        other => panic!("{name} is {other:?}"),
    }
}

/// What is left of each stack of a status.
#[track_caller]
pub fn left(model: &Model, state: &State, status: &str) -> Vec<u32> {
    model.stacks(state, status).unwrap().collect()
}

/// The names of the items in a collection.
#[track_caller]
pub fn held<'a>(model: &'a Model, state: &'a State, collection: &str) -> Vec<&'a str> {
    model.items(state, collection).unwrap().collect()
}

/// Asserts that the simulation gives each end of the solution about as often as its chance says.
#[track_caller]
pub fn agrees(model: &Model, policy: Option<PolicyId>, solution: &Solution) {
    let runs = 100_000;
    let counts = simulate(
        model,
        policy,
        2,
        runs,
        NonZeroUsize::new(4).unwrap(),
        || vec![0u64; solution.ends.len()],
        |counts, snapshot| {
            let same =
                |end: &End| Some(end.node) == snapshot.end() && end.state == *snapshot.state();
            counts[solution.ends.iter().position(same).unwrap()] += 1;
        },
        |counts, part| {
            for (count, part) in counts.iter_mut().zip(part) {
                *count += part;
            }
        },
    )
    .unwrap();
    for (end, count) in solution.ends.iter().zip(counts) {
        near(count, runs, end.chance);
    }
}

/// Asserts that `count` of `runs` fits a chance, to within 5 standard errors.
#[track_caller]
pub fn near(count: u64, runs: u64, chance: f64) {
    let share = count as f64 / runs as f64;
    let error = (chance * (1.0 - chance) / runs as f64).sqrt();
    assert!(
        (share - chance).abs() <= 5.0 * error,
        "{share} is not within {} of {chance}",
        5.0 * error
    );
}

#[track_caller]
pub fn close(found: f64, expected: f64) {
    assert!(
        (found - expected).abs() < 1e-12,
        "{found} is not {expected}"
    );
}

/// A plan for new players only, one run each.
pub fn plan(policy: Option<PolicyId>, seed: u64, runs: u64, threads: usize) -> Plan {
    Plan {
        policy,
        seed,
        players: runs,
        campaign: NonZeroU64::MIN,
        threads: NonZeroUsize::new(threads).unwrap(),
    }
}

/// [`Model::simulate`] without campaigns, for tests that look at the ends only.
#[allow(clippy::too_many_arguments)]
pub fn simulate<T: Send>(
    model: &Model,
    policy: Option<PolicyId>,
    seed: u64,
    runs: u64,
    threads: NonZeroUsize,
    init: impl Fn() -> T + Sync,
    each: impl Fn(&mut T, &Snapshot) + Sync,
    merge: impl Fn(&mut T, T) + Sync,
) -> Result<T, Failure> {
    model
        .simulate(
            &plan(policy, seed, runs, threads.get()),
            init,
            |total, run| each(total, run.snapshot()),
            merge,
            |_| {},
        )
        .map_err(|error| match error {
            SimulateError::Failed(failure) => failure,
            SimulateError::Stopped => unreachable!("a closure never stops"),
        })
}

/// Every policy of a model, or none if it has none.
pub fn all_policies(model: &Model) -> Vec<Option<PolicyId>> {
    model.choose_policies(&[]).unwrap()
}

/// A tree of every policy with these runs and unfolded graphs.
pub fn tree(model: &Arc<Model>, runs: u64, unfold: &[&str]) -> Tree {
    let settings = TreeSettings {
        runs: NonZeroU64::new(runs).unwrap(),
        threads: NonZeroUsize::new(4).unwrap(),
        unfold: unfold.iter().map(ToString::to_string).collect(),
        // Few, as the walks open thousands of nodes and do not look at the exact numbers.
        states: 1000,
        ..TreeSettings::new(all_policies(model))
    };
    model.tree(settings, |_| {}).unwrap()
}

/// Opens every node of a tree and gives each leaf: its full path, and its runs
/// of each policy.
pub fn leaves(tree: &Tree) -> Vec<(Vec<TreeStep>, Vec<u64>)> {
    let mut leaves = Vec::new();
    let mut open = vec![Vec::new()];
    while let Some(path) = open.pop() {
        let node = tree.open(&path, |_| {}).unwrap();
        let start = [&node.path[..], &node.chain].concat();
        if node.children.is_empty() {
            let runs = node.policies.iter().map(|p| p.here.runs).collect();
            leaves.push((start.clone(), runs));
        }
        for child in node.children {
            let path = [&start[..], &child.chain].concat();
            // Those that only a spread reaches hold no runs, and may be without end.
            if child.policies.iter().all(|p| p.here.runs == 0) {
                continue;
            }
            if child.leaf {
                let runs = child.policies.iter().map(|p| p.here.runs).collect();
                leaves.push((path, runs));
            } else {
                open.push(path);
            }
        }
    }
    leaves
}

/// Asserts that the leaves of a tree hold, at each `end` node, exactly the runs of a report with
/// the same seed. The root must also say of what follows what the report does.
#[track_caller]
pub fn ends_add_up(model: &Arc<Model>, runs: u64, unfold: &[&str]) {
    let policies = all_policies(model);
    let report = model
        .report_policies(&plan(None, 1, runs, 4), &policies, |_| {})
        .unwrap();
    let tree = tree(model, runs, unfold);
    let leaves = leaves(&tree);
    let root = tree.open(&[], |_| {}).unwrap();
    for (index, (policy, node)) in report.policies.iter().zip(&root.policies).enumerate() {
        let mut found = BTreeMap::new();
        for (path, runs) in &leaves {
            let end = &path.last().expect("every run has an end step").node;
            let end = end.split_once('.').unwrap().1.to_string();
            *found.entry(end).or_insert(0) += runs[index];
        }
        found.retain(|_, runs| *runs > 0);
        let expected: BTreeMap<String, u64> = policy
            .ends
            .iter()
            .filter(|end| end.runs > 0)
            .map(|end| (end.node.clone(), end.runs))
            .collect();
        assert_eq!(found, expected, "{:?}", policy.policy);

        assert_eq!(node.policy, policy.policy);
        assert_eq!(node.here.runs, runs);
        let follows = node.follows.as_ref().expect("the root has every run");
        assert_eq!(follows.ends, policy.ends);
        assert_eq!(follows.outcomes, policy.outcomes);
        let at_end = policy.metrics.iter().filter(|m| m.at == "run_end");
        assert_eq!(follows.metrics.len(), at_end.clone().count());
        for (mine, theirs) in follows.metrics.iter().zip(at_end) {
            assert_eq!(mine.metric, theirs.metric);
            let near = |a: Option<f64>, b: Option<f64>| match (a, b) {
                (Some(a), Some(b)) => (a - b).abs() <= 1e-9 * b.abs().max(1.0),
                _ => a == b,
            };
            assert!(near(Some(mine.mean), theirs.all.mean), "{}", mine.metric);
            assert!(near(mine.low, theirs.all.low), "{}", mine.metric);
            assert!(near(mine.high, theirs.all.high), "{}", mine.metric);
        }
    }
}
