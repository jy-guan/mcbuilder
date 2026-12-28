//! Projects for tests: the examples, small ones held in memory, and copies of
//! Tower to break.

// Each test binary uses its own part of this.
#![allow(dead_code)]

use std::collections::BTreeMap;

use mcbuilder_engine::model::Project;
use mcbuilder_engine::runtime::Game;
use mcbuilder_engine::{Loaded, Registry, load};

pub const FILES: [&str; 9] = [
    "game.yaml",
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
        self.load_with(&Registry::default())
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

pub fn build(project: &Project) -> Game {
    Game::new(project, &Registry::default()).unwrap()
}

/// A project with these variables and graphs, starting in graph `main`.
pub fn project(limit: u32, variables: &str, graphs: &[&str]) -> Project {
    let files: Vec<String> = (0..graphs.len()).map(|i| format!("g{i}.yaml")).collect();
    let game = format!(
        "version: 1\nstart: main\nlimits: {{ steps: {limit} }}\n\
         include: {{ state: state.yaml, graphs: [{}] }}\n",
        files.join(", ")
    );
    let state = format!("variables:\n{variables}");
    let loaded = load(&Registry::default(), |file| {
        Ok(match file {
            "game.yaml" => game.clone(),
            "state.yaml" => state.clone(),
            _ => graphs[files.iter().position(|f| f == file).unwrap()].to_string(),
        })
    });
    loaded.into_project().unwrap()
}

/// A game of one graph, `main`, with these nodes; `entry` is `a`.
pub fn game(variables: &str, nodes: &str) -> Game {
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
