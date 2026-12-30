//! Modules written in Rust, and draws.

mod common;

use std::num::NonZeroU64;
use std::num::NonZeroUsize;
use std::panic::{self, AssertUnwindSafe};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use mcbuilder_engine::formula::{Parameter, Returns};
use mcbuilder_engine::module::{
    Call, Cause, ChanceCall, EffectCall, Input, Module, StackView, Use,
};
use mcbuilder_engine::project::Scalar;
use mcbuilder_engine::runtime::{Model, Snapshot, Solution, Trace, Unsolved, What};
use mcbuilder_engine::{Error, Registry};

use crate::common::{Small, agrees, chain, close, finish, held, left, number};

type Body = Box<dyn Fn(&mut EffectCall) -> Result<(), String> + Send + Sync>;

/// A module effect written as a closure.
struct Script(Vec<Input>, Body);

impl Module for Script {
    fn inputs(&self) -> Vec<Input> {
        self.0.clone()
    }

    fn uses(&self) -> Vec<Use> {
        vec![Use::Effects]
    }

    fn effects(&self, call: &mut EffectCall) -> Result<(), String> {
        (self.1)(call)
    }
}

/// The default registry and one module effect, `m`.
fn with(
    inputs: Vec<Input>,
    body: impl Fn(&mut EffectCall) -> Result<(), String> + Send + Sync + 'static,
) -> Registry {
    let mut registry = Registry::default();
    registry.register_module("m", Script(inputs, Box::new(body)));
    registry
}

const STATE: &str = "variables:
  x: { type: number, start: 7 }
  n: { type: number, start: 0 }
  log: { type: number, start: 0 }
  flag: { type: boolean, start: false }
  mood: { type: text, values: [calm, angry], start: calm }
collections:
  held: { active: true }
  bag: {}
";

const STATUSES: &str = "s: { expires: { after: 2, event: tock }, modifiers: [] }
t: { expires: { after: 1, event: tock }, modifiers: [] }
";

/// Draws every item into `held`, then runs these `do` lists.
fn drawn(effects: &[&str]) -> String {
    format!(
        "  a: {{ type: chance, draw: {{ from: items, count: 9, into: held }}, next: b }}\n{}",
        chain(effects).replacen("  a:", "  b:", 1)
    )
}

fn small<'a>(items: &'a str, nodes: &'a str) -> Small<'a> {
    Small {
        events: "tick, tock",
        state: STATE,
        items,
        statuses: STATUSES,
        nodes,
        ..Small::default()
    }
}

#[test]
fn a_module_reads_the_call_and_the_state_and_queues_effects() {
    let inputs = vec![
        Input::required("amount", Parameter::Number),
        Input::required("label", Parameter::Text),
        Input::optional("loud", Parameter::Boolean),
    ];
    let registry = with(inputs, |call| {
        assert_eq!(call.number("amount"), Some(14.0));
        assert_eq!(call.text("label"), Some("angry"));
        assert_eq!(call.boolean("loud"), None);
        assert!(call.get("other").is_none());
        assert_eq!(call.number("label"), None);
        assert_eq!(call.variable("x"), Some(Scalar::Number(7.0)));
        let mood = Scalar::Text("calm".into());
        assert_eq!(call.variable("mood"), Some(mood));
        assert_eq!(call.variable("other"), None);
        assert!(call.items("other").is_none());
        assert_eq!(call.items("bag").unwrap().count(), 0);
        let owner = call.item().ok_or("no item")?;
        assert_eq!(owner.name(), "a");
        assert_eq!(owner.tags(), ["blade"]);
        assert_eq!(owner.attr("cost"), Some(&Scalar::Number(14.0)));
        assert_eq!(owner.attr("other"), None);
        assert_eq!(owner.attrs().count(), 1);
        assert_eq!(call.items("held").unwrap().collect::<Vec<_>>(), [owner]);

        call.set("log", Scalar::Number(5.0));
        call.add("log", 1.0);
        // The reaction to this appends a 3.
        call.emit("tock");
        call.add("log", 1.0);
        call.set("flag", Scalar::Boolean(true));
        call.set("mood", Scalar::Text("angry".into()));
        call.set("x", Scalar::Number(-0.0));
        call.gain("s");
        // Nothing has been applied yet.
        assert_eq!(call.variable("log"), Some(Scalar::Number(0.0)));
        Ok(())
    });
    let items = "a:
  tags: [blade]
  attrs: { cost: 14 }
  modifiers:
    - event: tick
      do: [{ module: m, with: { amount: \"item.cost\", label: \"'angry'\" } }]
    - event: tock
      do: [{ set: log, to: \"log * 10 + 3\" }]
";
    let nodes = drawn(&["{ emit: tick }"]);
    let model = small(items, &nodes).build_with(&registry);
    let end = finish(&model, 0, 0);
    let state = end.state();
    assert_eq!(number(&model, state, "log"), 64.0);
    assert_eq!(number(&model, state, "x").to_bits(), 0);
    assert_eq!(model.variable(state, "flag"), Some(Scalar::Boolean(true)));
    assert_eq!(
        model.variable(state, "mood"),
        Some(Scalar::Text("angry".into()))
    );
    // Gained during `tick`, after the nested `tock`.
    assert_eq!(left(&model, state, "s"), [2]);
}

#[test]
fn a_module_at_a_node_has_no_item() {
    let registry = with(Vec::new(), |call| {
        assert!(call.item().is_none());
        call.add("n", 1.0);
        Ok(())
    });
    let nodes = chain(&["{ module: m }, { add: n, by: \"n * 10\" }"]);
    let model = small("", &nodes).build_with(&registry);
    assert_eq!(number(&model, finish(&model, 0, 0).state(), "n"), 11.0);
}

/// A module that writes two rolls of 1 to 1000 after those in `log`.
fn roller() -> Registry {
    with(Vec::new(), |call| {
        let Some(Scalar::Number(mut log)) = call.variable("log") else {
            return Err("no log".into());
        };
        for _ in 0..2 {
            log = log * 1000.0 + (call.random() * 1000.0).floor();
        }
        call.set("log", Scalar::Number(log));
        Ok(())
    })
}

fn all_runs(model: &Model, threads: usize) -> Vec<Snapshot> {
    common::simulate(
        model,
        None,
        4,
        5000,
        NonZeroUsize::new(threads).unwrap(),
        Vec::new,
        |all: &mut Vec<Snapshot>, snapshot| all.push(snapshot.clone()),
        |all, part| all.extend(part),
    )
    .unwrap()
}

#[test]
fn random_modules_can_be_reproduced() {
    let nodes = chain(&["{ module: m }, { module: m }", "{ module: m }"]);
    let model = small("", &nodes).build_with(&roller());
    let one = all_runs(&model, 1);
    assert_eq!(all_runs(&model, 8), one);
    assert_ne!(one[0].state(), one[1].state());
    // Calls in one node visit carry on from each other.
    let mut run = model.start(None, 4, 0);
    run.step().unwrap();
    let log = number(&model, run.snapshot().state(), "log");
    let pairs = [(log / 1e6).floor(), (log % 1e6).floor()];
    assert_ne!(pairs[0], pairs[1]);
    loop {
        let mut resumed = model.resume(run.snapshot().clone());
        resumed.finish().unwrap();
        assert_eq!(*resumed.snapshot(), one[0]);
        if !run.step().unwrap() {
            break;
        }
    }
}

#[test]
fn a_module_after_a_pick_does_not_move_the_rolls() {
    let build = |extra: &str| {
        let nodes = format!(
            "  a:
    type: chance
    outcomes:
      one: {{ weight: 1, do: [{{ set: x, to: 1 }}{extra}], next: b }}
      two: {{ weight: 1, do: [{{ set: x, to: 2 }}{extra}], next: b }}
  b:
    type: chance
    outcomes:
      one: {{ weight: 1, do: [{{ set: n, to: 1 }}], next: c }}
      two: {{ weight: 1, do: [{{ set: n, to: 2 }}], next: c }}
  c: {{ type: end }}
"
        );
        small("", &nodes).build_with(&roller())
    };
    let (plain, rolling) = (build(""), build(", { module: m }"));
    let mut logs = Vec::new();
    for run in 0..200 {
        let (before, after) = (finish(&plain, 9, run), finish(&rolling, 9, run));
        for name in ["x", "n"] {
            assert_eq!(
                number(&plain, before.state(), name),
                number(&rolling, after.state(), name)
            );
        }
        logs.push(number(&rolling, after.state(), "log"));
    }
    logs.dedup();
    assert!(logs.len() > 150);
}

#[test]
fn what_a_module_does_wrong_is_reported() {
    let registry = with(vec![Input::required("what", Parameter::Text)], |call| {
        let text = |text: &str| Scalar::Text(text.into());
        match call.text("what").unwrap() {
            "set" => call.set("y", Scalar::Number(1.0)),
            "add" => call.add("nn", 1.0),
            "type" => call.set("x", Scalar::Boolean(true)),
            "add_type" => call.add("mood", 1.0),
            "value" => call.set("mood", text("glad")),
            "infinite" => call.set("x", Scalar::Number(f64::INFINITY)),
            "nan" => call.add("x", f64::NAN),
            "large" => {
                call.set("x", Scalar::Number(1e308));
                call.add("x", 1e308);
            }
            "event" => call.emit("tik"),
            "run_end" => call.emit("run_end"),
            "status" => call.gain("u"),
            _ => return Err("it broke".into()),
        }
        Ok(())
    });
    let cases = [
        ("set", "no variable called 'y'"),
        ("add", "no variable called 'nn'"),
        ("type", "'x' needs a number"),
        (
            "add_type",
            "'add' needs a number variable, and 'mood' is not one",
        ),
        ("value", "'mood' cannot be 'glad'"),
        ("infinite", "inf is not a finite number"),
        ("nan", "NaN is not a finite number"),
        ("large", "the result is too large to represent"),
        ("event", "no event called 'tik' can be raised"),
        ("run_end", "no event called 'run_end' can be raised"),
        ("status", "no status called 'u'"),
        ("err", "it broke"),
    ];
    for (what, message) in cases {
        let effects = format!("{{ module: m, with: {{ what: \"'{what}'\" }} }}");
        let nodes = chain(&[&effects]);
        let model = small("", &nodes).build_with(&registry);
        let error = model.start(None, 0, 0).finish().unwrap_err();
        assert_eq!(error.message, format!("module 'm': {message}"));
        assert_eq!(error.path, "nodes.a.do[0].module");
        assert!(error.line.is_some());
    }
}

#[test]
fn a_queued_event_nests_like_any_other() {
    let registry = with(Vec::new(), |call| {
        call.emit("tick");
        Ok(())
    });
    let items = "a: { modifiers: [{ event: tick, do: [{ module: m }] }] }\n";
    let nodes = drawn(&["{ module: m }"]);
    let model = small(items, &nodes).build_with(&registry);
    let error: Error = model.start(None, 0, 0).finish().unwrap_err();
    assert_eq!(error.message, "events are nested more than 10 deep");
    assert_eq!(error.path, "a.modifiers[0].do[0].module");
}

/// Fails as a stacking rule.
struct Broken;

impl Module for Broken {
    fn inputs(&self) -> Vec<Input> {
        vec![Input::required("size", Parameter::Number)]
    }

    fn uses(&self) -> Vec<Use> {
        vec![Use::Stacking]
    }

    fn stack(&self, call: &Call, _: Cause, _: &mut [StackView]) -> Result<(), String> {
        Err(format!("size {}", call.number("size").unwrap()))
    }
}

#[test]
fn a_stacking_module_that_fails_is_reported() {
    let mut registry = Registry::default();
    registry.register_module("broken", Broken);
    let statuses = "s:
  expires: { after: 1, event: tick }
  stacking: { module: broken, with: { size: \"x + 1\" } }
  modifiers: []
";
    let model = Small {
        statuses,
        nodes: &chain(&["{ gain: s }"]),
        ..Small::default()
    }
    .build_with(&registry);
    let error = model.start(None, 0, 0).finish().unwrap_err();
    assert_eq!(
        error.to_string(),
        "statuses.yaml: s.stacking.module: module 'broken': size 1 (line 3)"
    );
}

#[test]
fn wrong_uses_of_modules_do_not_load() {
    let mut registry = with(
        vec![
            Input::required("size", Parameter::Number),
            Input::optional("name", Parameter::Text),
        ],
        |_| Ok(()),
    );
    registry.register_module("broken", Broken);
    let errors = |effect: &str, stacking: &str| -> Vec<String> {
        let statuses = format!(
            "s:\n  expires: {{ after: 1, event: tick }}\n  stacking: {stacking}\n  modifiers: []\n"
        );
        let nodes = chain(&[effect]);
        let loaded = Small {
            state: STATE,
            statuses: &statuses,
            nodes: &nodes,
            ..Small::default()
        }
        .load(&registry);
        loaded.errors().iter().map(ToString::to_string).collect()
    };
    let good = "{ module: m, with: { size: 2, name: \"mood\" } }";
    assert_eq!(errors(good, "{ module: together }"), Vec::<String>::new());

    let effect = "main.yaml: nodes.a.do[0]";
    let cases: [(&str, &str, &str); 9] = [
        ("{ module: mm }", ".module", "no module called 'mm'"),
        (
            "{ module: together }",
            ".module",
            "module 'together' cannot be used in a 'do' list",
        ),
        (
            "{ module: m }",
            ".module",
            "module 'm' needs 'size' in 'with'",
        ),
        (
            "{ module: m, with: { size: 1, nme: \"'a'\" } }",
            ".with.nme",
            "module 'm' takes no 'nme' (did you mean 'name'?)",
        ),
        (
            "{ module: m, with: { size: true } }",
            ".with.size",
            "this needs a number",
        ),
        (
            "{ module: m, with: { size: \"mood\" } }",
            ".with.size",
            "this needs a number, but the formula gives text",
        ),
        (
            "{ module: m, with: { size: 1, name: 3 } }",
            ".with.name",
            "this needs text",
        ),
        (
            "{ module: m, with: { size: 1, name: \"x\" } }",
            ".with.name",
            "this needs text",
        ),
        (
            "{ module: m, with: { size: \"item.cost\" } }",
            ".with.size",
            "there is no item here",
        ),
    ];
    for (use_, at, message) in cases {
        let found = errors(use_, "{ module: together }");
        assert_eq!(found.len(), 1, "{use_}: {found:#?}");
        let start = format!("{effect}{at}: ");
        assert!(found[0].starts_with(&start), "{use_}: {found:#?}");
        assert!(found[0].contains(message), "{use_}: {found:#?}");
    }

    let cases = [
        (
            "{ module: togethr }",
            "s.stacking.module",
            "no module called 'togethr' (did you mean 'together'?)",
        ),
        (
            "{ module: m }",
            "s.stacking.module",
            "module 'm' cannot be used for stacking",
        ),
        (
            "{ module: broken }",
            "s.stacking.module",
            "module 'broken' needs 'size' in 'with'",
        ),
        (
            "{ module: together, with: { wen: true } }",
            "s.stacking.with.wen",
            "module 'together' takes no 'wen' (did you mean 'when'?)",
        ),
        (
            "{ module: together, with: { when: 1 } }",
            "s.stacking.with.when",
            "this needs true or false, not a number",
        ),
        (
            "{ module: together, with: { when: \"1 + 1\" } }",
            "s.stacking.with.when",
            "this needs true or false",
        ),
    ];
    for (stacking, path, message) in cases {
        let found = errors(good, stacking);
        assert_eq!(found.len(), 1, "{stacking}: {found:#?}");
        let start = format!("statuses.yaml: {path}: ");
        assert!(found[0].starts_with(&start), "{stacking}: {found:#?}");
        assert!(found[0].contains(message), "{stacking}: {found:#?}");
    }
}

#[test]
fn a_model_built_with_another_registry_reports_what_is_missing() {
    let registry = with(Vec::new(), |_| Ok(()));
    let nodes = chain(&["{ module: m }"]);
    let loaded = small("", &nodes).load(&registry);
    let project = loaded.into_project().unwrap();
    let errors = Model::new(&project, &Registry::default()).unwrap_err();
    assert_eq!(errors.len(), 1, "{errors:#?}");
    assert_eq!(errors[0].message, "no module called 'm'");
}

#[test]
fn a_registry_refuses_mistakes_of_the_program() {
    let script = |inputs| Script(inputs, Box::new(|_: &mut EffectCall| Ok(())));
    let refused = |add: &dyn Fn(&mut Registry)| {
        let mut registry = with(Vec::new(), |_| Ok(()));
        registry.register("f", &[], Returns::Number, |_| Ok(Scalar::Number(1.0)));
        let added = panic::catch_unwind(AssertUnwindSafe(|| add(&mut registry)));
        assert!(added.is_err());
    };
    for name in ["m", "f", "together", "Bad", "item", "count"] {
        refused(&|registry| registry.register_module(name, script(Vec::new())));
    }
    refused(&|registry| {
        registry.register("m", &[], Returns::Number, |_| Ok(Scalar::Number(1.0)));
    });
    let twice = vec![
        Input::required("a", Parameter::Number),
        Input::optional("a", Parameter::Text),
    ];
    refused(&|registry| registry.register_module("new", script(twice.clone())));
    let bad = vec![Input::required("A", Parameter::Number)];
    refused(&|registry| registry.register_module("new", script(bad.clone())));
}

// Draws.

fn solve(model: &Model) -> Solution {
    model
        .solve(model.start(None, 0, 0).into_snapshot(), 100_000)
        .unwrap()
}

/// The chance that `collection` ends with these items in this order.
fn chance_of(model: &Model, solution: &Solution, collection: &str, items: &[&str]) -> f64 {
    solution.chance(|end| held(model, &end.state, collection) == items)
}

/// Items `a`, `b` and `c`, with attribute `w` of 1, 2 and 3.
const ABC: &str = "a: { attrs: { w: 1 } }\nb: { attrs: { w: 2 } }\nc: { attrs: { w: 3 } }\n";

/// One draw into `held`, with these other fields.
fn draw(fields: &str) -> String {
    format!(
        "  a: {{ type: chance, draw: {{ from: items, into: held, {fields} }}, next: b }}\n  \
         b: {{ type: end }}\n"
    )
}

#[test]
fn a_draw_has_the_hand_calculated_chances() {
    let nodes = draw("count: 2, weight: \"item.w\"");
    let model = small(ABC, &nodes).build();
    let solution = solve(&model);
    assert_eq!(solution.ends.len(), 6);
    // The first by 1, 2 and 3 of 6, the second among what is left.
    for (items, chance) in [
        (["a", "b"], 1.0 / 6.0 * 2.0 / 5.0),
        (["a", "c"], 1.0 / 6.0 * 3.0 / 5.0),
        (["b", "a"], 2.0 / 6.0 * 1.0 / 4.0),
        (["b", "c"], 2.0 / 6.0 * 3.0 / 4.0),
        (["c", "a"], 3.0 / 6.0 * 1.0 / 3.0),
        (["c", "b"], 3.0 / 6.0 * 2.0 / 3.0),
    ] {
        close(chance_of(&model, &solution, "held", &items), chance);
    }
    agrees(&model, None, &solution);
}

#[test]
fn a_draw_leaves_out_what_cannot_be_drawn() {
    // Without weights every item weighs 1. `bag` holds `b`, and `c` weighs 0.
    let nodes = "  a: { type: chance, draw: { from: items, count: 1, into: bag, \
                 weight: \"if(item.w == 2, 1, 0)\" }, next: b }
  b: { type: chance, draw: { from: items, count: 9, into: held, exclude: [bag], \
                 weight: \"if(item.w == 3, 0, 1)\" }, next: c }
  c: { type: end }
";
    let model = small(ABC, nodes).build();
    let end = finish(&model, 0, 0);
    assert_eq!(held(&model, end.state(), "bag"), ["b"]);
    assert_eq!(held(&model, end.state(), "held"), ["a"]);
    assert_eq!(solve(&model).ends.len(), 1);

    // Each draw empties the collection first, even if nothing can be drawn.
    let nodes = "  a: { type: chance, draw: { from: items, count: 9, into: held }, next: b }
  b: { type: chance, draw: { from: items, count: 2, into: held, weight: \"x - 7\" }, next: c }
  c: { type: end }
";
    let model = small(ABC, nodes).build();
    assert!(held(&model, finish(&model, 0, 0).state(), "held").is_empty());
    let solution = solve(&model);
    assert_eq!(solution.ends.len(), 1);
    close(solution.ends[0].chance, 1.0);
}

#[test]
fn bad_draws_are_reported() {
    let fail = |weight: &str| {
        let nodes = draw(&format!("count: 1, weight: \"{weight}\""));
        let model = small(ABC, &nodes).build();
        model.start(None, 0, 0).finish().unwrap_err()
    };
    let error = fail("2 - item.w");
    assert_eq!(error.message, "a weight cannot be negative: -1 for 'c'");
    assert_eq!(error.path, "nodes.a.draw.weight");
    let error = fail(&format!("1{}", "0".repeat(308)));
    assert_eq!(error.message, "the weights are too large to add up");

    let state = "variables: {}\ncollections:\n  held: { capacity: 2 }\n";
    let load = |count: u32| {
        let nodes = draw(&format!("count: {count}"));
        let loaded = Small {
            state,
            items: ABC,
            nodes: &nodes,
            ..Small::default()
        }
        .load(&Registry::default());
        loaded.errors().iter().map(ToString::to_string).collect()
    };
    assert_eq!(load(2), Vec::<String>::new());
    let found: Vec<String> = load(3);
    assert_eq!(
        found,
        ["main.yaml: nodes.a.draw.count: cannot draw 3: 'held' holds at most 2 (line 4)"]
    );
}

#[test]
fn a_combo_of_two_items_scores_by_hand() {
    // A strike does 1 damage. The blade adds 2 and the glass triples the
    // multiplier, so together they score (1 + 2) * 3 = 9, and each alone 3.
    let items = "blade:
  modifiers: [{ event: tick, do: [{ add: x, by: 2 }] }]
glass:
  modifiers: [{ event: tick, do: [{ set: n, to: \"n * 3\" }] }]
dud: {}
";
    let nodes = "  a: { type: chance, draw: { from: items, count: 2, into: held }, next: b }
  b: { type: end, do: [{ set: x, to: 1 }, { set: n, to: 1 }, { emit: tick }, \
                 { set: log, to: \"x * n\" }] }
";
    let model = small(items, nodes).build();
    let solution = solve(&model);
    let scoring = |score| solution.chance(|end| number(&model, &end.state, "log") == score);
    // One pair of the three holds both.
    close(scoring(9.0), 1.0 / 3.0);
    close(scoring(3.0), 2.0 / 3.0);
    agrees(&model, None, &solution);
}

#[test]
fn many_orders_of_a_draw_are_bounded() {
    let items: String = (0..14).map(|i| format!("i{i}: {{}}\n")).collect();
    let nodes = draw("count: 14");
    let model = small(&items, &nodes).build();
    // 14! orders, which could not all be built.
    let result = model.solve(model.start(None, 0, 0).into_snapshot(), 1000);
    assert_eq!(result, Err(Unsolved::TooLarge { most: 1000 }));

    // Nothing drawn at the last step is followed.
    let limited = Small {
        limits: "steps: 1",
        ..small(&items, &nodes)
    }
    .build();
    let solution = solve(&limited);
    assert_eq!((solution.unfinished, solution.states), (1.0, 1));
}

// The solver with stacks and modules.

/// Each of these `do` lists, with even chance, then an end.
fn either(first: &str, second: &str) -> String {
    format!(
        "  a:
    type: chance
    outcomes:
      one: {{ weight: 1, do: [{first}], next: b }}
      two: {{ weight: 1, do: [{second}], next: b }}
  b: {{ type: effect, do: [], next: c }}
  c: {{ type: end }}
"
    )
}

#[test]
fn states_merge_only_with_the_same_stacks() {
    let ends = |first: &str, second: &str| {
        let nodes = either(first, second);
        let solution = solve(&small("", &nodes).build());
        (solution.ends.len(), solution.states)
    };
    let gain = "{ gain: s }, { gain: t }";
    assert_eq!(ends(gain, gain), (1, 3));
    // Another order.
    assert_eq!(ends(gain, "{ gain: t }, { gain: s }"), (2, 5));
    // Another countdown.
    assert_eq!(ends("{ gain: s }", "{ gain: s }, { emit: tock }"), (2, 5));
    assert_eq!(ends("{ gain: t }, { emit: tock }", ""), (1, 3));
}

#[test]
fn a_module_that_rolls_cannot_be_solved() {
    let registry = with(Vec::new(), |call| {
        // Would not end if the numbers never varied.
        while call.random() < 0.5 {}
        Ok(())
    });
    let solve = |nodes: &str| {
        let model = small("", nodes).build_with(&registry);
        model.solve(model.start(None, 0, 0).into_snapshot(), 100)
    };
    for nodes in [
        chain(&["{ module: m }"]),
        either("{ module: m }", ""),
        "  a: { type: end, do: [{ module: m }] }\n".to_string(),
    ] {
        let Err(Unsolved::Random(error)) = solve(&nodes) else {
            panic!("{nodes} was solved");
        };
        assert_eq!(
            error.message,
            "module 'm' uses randomness, so the project can only be simulated"
        );
        assert!(error.path.ends_with(".module"), "{error}");
    }
    // Also if the module then fails, since the number was made up.
    let failing = with(Vec::new(), |call| Err(call.random().to_string()));
    let model = small("", &chain(&["{ module: m }"])).build_with(&failing);
    let error = model.solve(model.start(None, 0, 0).into_snapshot(), 100);
    assert!(matches!(error, Err(Unsolved::Random(e)) if e.message.contains("uses randomness")));
    // Only where it can be reached.
    let unreachable = "  a: { type: check, cases: [{ if: \"false\", next: b }], else: c }
  b: { type: effect, do: [{ module: m }], next: c }
  c: { type: end }
";
    assert!(solve(unreachable).is_ok());
}

#[test]
fn deterministic_modules_match_simulation() {
    let registry = with(Vec::new(), |call| {
        let items = call.items("held").ok_or("no items")?.count();
        call.add("n", items as f64);
        call.gain("s");
        call.emit("tick");
        Ok(())
    });
    let items = "a: { modifiers: [{ event: tick, do: [{ add: x, by: 1 }] }] }
b: { modifiers: [{ event: tick, do: [{ set: x, to: \"x * 2\" }] }] }
c: { modifiers: [{ event: tick, if: \"x > 10\", do: [{ gain: t }] }] }
";
    let statuses = "s:
  expires: { after: 2, event: tock }
  stacking: { module: together, with: { when: \"x > 9\" } }
  modifiers: [{ event: tick, do: [{ add: n, by: 1 }] }]
t: { expires: { after: 1, event: tock }, modifiers: [] }
";
    let nodes = "  a: { type: chance, draw: { from: items, count: 2, into: held }, next: b }
  b: { type: effect, do: [{ module: m }], next: c }
  c:
    type: chance
    outcomes:
      again: { weight: 1, do: [{ emit: tock }, { add: log, by: 1 }], next: d }
      stop: { weight: 1, next: e }
  d: { type: check, cases: [{ if: \"log < 3\", next: b }], else: e }
  e: { type: end }
";
    let small = Small {
        statuses,
        ..small(items, nodes)
    };
    let model = small.build_with(&registry);
    let solution = solve(&model);
    close(solution.chance(|_| true), 1.0);
    assert!(solution.ends.len() > 6, "{}", solution.ends.len());
    agrees(&model, None, &solution);
}

/// A chance module that leaves a note, and fails if `fail` is true.
struct Noted(Arc<AtomicUsize>);

impl Module for Noted {
    fn inputs(&self) -> Vec<Input> {
        vec![Input::required("fail", Parameter::Boolean)]
    }

    fn uses(&self) -> Vec<Use> {
        vec![Use::Chance]
    }

    fn chance(&self, call: &mut ChanceCall) -> Result<(), String> {
        call.note(|| {
            self.0.fetch_add(1, Ordering::Relaxed);
            "weighed".to_string()
        });
        call.weigh("yes", 1.0);
        match call.boolean("fail") {
            Some(true) => Err("no".to_string()),
            _ => Ok(()),
        }
    }
}

/// An effect module `m` that writes a note before and after it queues an effect, and a chance
/// module `c`. The number counts the written notes.
fn noting(fail: bool) -> (Registry, Arc<AtomicUsize>) {
    let written = Arc::new(AtomicUsize::new(0));
    let count = written.clone();
    let mut registry = with(Vec::new(), move |call| {
        call.note(|| {
            count.fetch_add(1, Ordering::Relaxed);
            "first".to_string()
        });
        call.add("x", 1.0);
        call.note(|| {
            count.fetch_add(1, Ordering::Relaxed);
            "second".to_string()
        });
        match fail {
            true => Err("no".to_string()),
            false => Ok(()),
        }
    });
    registry.register_module("c", Noted(written.clone()));
    (registry, written)
}

fn traced(model: &Model) -> Trace {
    model.trace(None, 1, 0, NonZeroU64::MIN)
}

/// The notes, changes and outcomes of a trace, in order.
fn told(trace: &Trace) -> Vec<String> {
    let entries = trace.steps.iter().flat_map(|step| &step.events);
    entries
        .map(|entry| match &entry.what {
            What::Note { module, text } => format!("{module}: {text}"),
            What::Change { variable, .. } => variable.clone(),
            What::Chance { picked, .. } => picked.clone(),
            other => format!("{other:?}"),
        })
        .collect()
}

#[test]
fn notes_come_before_what_the_module_does() {
    let (registry, written) = noting(false);
    let nodes = "  a: { type: effect, do: [{ module: m }], next: b }
  b: { type: chance, module: c, with: { fail: false }, outcomes: { yes: { next: z } } }
  z: { type: end }
";
    let model = small("", nodes).build_with(&registry);
    let plain = finish(&model, 1, 0);
    assert_eq!(written.load(Ordering::Relaxed), 0);

    let trace = traced(&model);
    assert_eq!(written.load(Ordering::Relaxed), 3);
    assert_eq!(
        told(&trace),
        ["m: first", "m: second", "x", "c: weighed", "yes"]
    );
    let json = serde_json::to_value(&trace).unwrap();
    assert_eq!(
        json["steps"][0]["events"][0],
        serde_json::json!({ "depth": 0, "type": "note", "module": "m", "text": "first" })
    );
    assert_eq!(number(&model, plain.state(), "x"), 8.0);
    let mut run = model.start(None, 1, 0);
    run.finish().unwrap();
    assert_eq!(run.snapshot().state(), plain.state());
}

#[test]
fn notes_of_a_module_that_fails_are_kept() {
    for nodes in [
        "  a: { type: effect, do: [{ module: m }], next: z }\n  z: { type: end }\n",
        "  a: { type: chance, module: c, with: { fail: true }, outcomes: { yes: { next: z } } }\n  z: { type: end }\n",
    ] {
        let (registry, _) = noting(true);
        let model = small("", nodes).build_with(&registry);
        let trace = traced(&model);
        assert!(trace.error.is_some());
        let told = told(&trace);
        assert!(
            told[0].ends_with("first") || told[0] == "c: weighed",
            "{told:?}"
        );
        assert!(told.iter().all(|line| line.contains(": ")), "{told:?}");
    }
}
