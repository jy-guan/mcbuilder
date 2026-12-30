//! Chance modules, the entries they take in `with`, and `table`.

mod common;

use std::panic::{self, AssertUnwindSafe};
use std::sync::{Arc, Mutex};

use mcbuilder_engine::formula::Parameter;
use mcbuilder_engine::module::{
    Call, Cause, ChanceCall, EffectCall, Input, Module, Shape, StackView, Use,
};
use mcbuilder_engine::project::Scalar;
use mcbuilder_engine::runtime::{Model, Solution, Unsolved};
use mcbuilder_engine::{Error, Registry};

use crate::common::{Small, agrees, close, finish, near, number};

type Body = Box<dyn Fn(&mut ChanceCall) -> Result<(), String> + Send + Sync>;

/// A chance module written as a closure.
struct Script(Vec<Input>, Body);

impl Module for Script {
    fn inputs(&self) -> Vec<Input> {
        self.0.clone()
    }

    fn uses(&self) -> Vec<Use> {
        vec![Use::Chance]
    }

    fn chance(&self, call: &mut ChanceCall) -> Result<(), String> {
        (self.1)(call)
    }
}

/// The default registry and one chance module, `m`.
fn with(
    inputs: Vec<Input>,
    body: impl Fn(&mut ChanceCall) -> Result<(), String> + Send + Sync + 'static,
) -> Registry {
    let mut registry = Registry::default();
    registry.register_module("m", Script(inputs, Box::new(body)));
    registry
}

const STATE: &str = "variables:
  x: { type: number, start: 0 }
  luck: { type: number, start: 10 }
  plan: { type: text, values: [flush, pair], start: pair }
";

/// Node `a` uses a module with outcomes `one` and `two`; `x` ends as 1 or 2.
fn node(module: &str) -> String {
    format!(
        "  a:
    type: chance
    module: {module}
    outcomes:
      one: {{ do: [{{ set: x, to: 1 }}], next: b }}
      two: {{ do: [{{ set: x, to: 2 }}], next: b }}
  b: {{ type: end }}
"
    )
}

fn small(nodes: &str) -> Small<'_> {
    Small {
        state: STATE,
        nodes,
        ..Small::default()
    }
}

fn solve(model: &Model) -> Result<Solution, Unsolved> {
    model.solve(model.start(None, 0, 0).into_snapshot(), 1000)
}

/// The chance that `x` ends as `value`.
fn chance(model: &Model, solution: &Solution, value: f64) -> f64 {
    solution.chance(|end| number(model, &end.state, "x") == value)
}

fn fail(model: &Model) -> Error {
    model.start(None, 0, 0).finish().unwrap_err()
}

#[test]
fn weights_add_up_and_are_followed() {
    let registry = with(Vec::new(), |call| {
        assert_eq!(call.outcomes().collect::<Vec<_>>(), ["one", "two"]);
        call.weigh("one", 1.0);
        call.weigh("two", 1.0);
        call.weigh("one", 2.0);
        call.weigh("two", -0.0);
        Ok(())
    });
    let model = small(&node("m")).build_with(&registry);
    let solution = solve(&model).unwrap();
    close(chance(&model, &solution, 1.0), 0.75);
    close(chance(&model, &solution, 2.0), 0.25);
    agrees(&model, None, &solution);
}

#[test]
fn what_a_chance_module_does_wrong_is_reported() {
    let registry = with(vec![Input::required("what", Parameter::Text)], |call| {
        match call.text("what").unwrap() {
            "unknown" => {
                call.weigh("three", 1.0);
                // Only the first problem is reported.
                call.weigh("one", -1.0);
            }
            "negative" => call.weigh("one", -1.0),
            "nan" => call.weigh("two", f64::NAN),
            "infinite" => call.weigh("two", f64::INFINITY),
            "zero" => call.weigh("one", 0.0),
            "large" => {
                call.weigh("one", 1e308);
                call.weigh("two", 1e308);
            }
            _ => return Err("it broke".into()),
        }
        Ok(())
    });
    let cases = [
        ("unknown", "this node has no outcome 'three'"),
        ("negative", "the weight of 'one' must be 0 or more, not -1"),
        ("nan", "the weight of 'two' must be 0 or more, not NaN"),
        ("infinite", "the weight of 'two' must be 0 or more, not inf"),
        ("zero", "the weights are all zero"),
        ("large", "the weights are too large to add up"),
        ("err", "it broke"),
    ];
    for (what, message) in cases {
        let nodes = node(&format!("m\n    with: {{ what: \"'{what}'\" }}"));
        let model = small(&nodes).build_with(&registry);
        let error = fail(&model);
        assert_eq!(error.message, format!("module 'm': {message}"));
        assert_eq!(error.path, "nodes.a.module");
        assert!(error.line.is_some());
        assert_eq!(solve(&model), Err(Unsolved::Failed(error)));
    }
}

#[test]
fn a_module_must_write_what_it_says_it_does() {
    struct Empty;
    impl Module for Empty {
        fn inputs(&self) -> Vec<Input> {
            Vec::new()
        }
        fn uses(&self) -> Vec<Use> {
            vec![Use::Chance]
        }
    }
    let mut registry = Registry::default();
    registry.register_module("empty", Empty);
    let error = fail(&small(&node("empty")).build_with(&registry));
    assert_eq!(error.message, "module 'empty': 'chance' is not written");
}

#[test]
fn a_module_that_rolls_is_simulated_but_not_solved() {
    let registry = with(Vec::new(), |call| {
        let outcome = if call.random() < 0.25 { "one" } else { "two" };
        call.weigh(outcome, 1.0);
        Ok(())
    });
    let model = small(&node("m")).build_with(&registry);
    let ones = (0..20_000)
        .filter(|&run| number(&model, finish(&model, 5, run).state(), "x") == 1.0)
        .count();
    near(ones as u64, 20_000, 0.25);
    let Err(Unsolved::Random(error)) = solve(&model) else {
        panic!("it was solved");
    };
    assert_eq!(
        error.message,
        "module 'm' uses randomness, so the project can only be simulated"
    );
    assert_eq!(error.path, "nodes.a.module");

    // Also if the module then fails, since the number was made up.
    let failing = with(Vec::new(), |call| Err(call.random().to_string()));
    let model = small(&node("m")).build_with(&failing);
    assert!(matches!(solve(&model), Err(Unsolved::Random(_))));
}

/// Records the rolls of a `do` list in `log`.
struct Record(Arc<Mutex<Vec<f64>>>);

impl Module for Record {
    fn inputs(&self) -> Vec<Input> {
        Vec::new()
    }

    fn uses(&self) -> Vec<Use> {
        vec![Use::Effects]
    }

    fn effects(&self, call: &mut EffectCall) -> Result<(), String> {
        let roll = call.random();
        self.0.lock().unwrap().push(roll);
        Ok(())
    }
}

#[test]
fn the_engine_and_later_modules_carry_on_from_a_chance_modules_rolls() {
    let rolls = Arc::new(Mutex::new(Vec::new()));
    let chance_rolls = rolls.clone();
    let mut registry = with(Vec::new(), move |call| {
        let roll = call.random();
        chance_rolls.lock().unwrap().push(roll);
        call.weigh("one", 1.0);
        call.weigh("two", 1.0);
        Ok(())
    });
    registry.register_module("record", Record(rolls.clone()));
    // The same visit of a node with the same name, rolling three times.
    let plain = "  a: { type: end, do: [{ module: record }, { module: record }, \
                 { module: record }] }\n";
    let plain = small(plain).build_with(&registry);
    let nodes = node("m").replace("do: [", "do: [{ module: record }, ");
    let model = small(&nodes).build_with(&registry);
    for run in 0..50 {
        finish(&plain, 3, run);
        let expected: Vec<f64> = rolls.lock().unwrap().drain(..).collect();
        let end = finish(&model, 3, run);
        let found: Vec<f64> = rolls.lock().unwrap().drain(..).collect();
        // The module's, then the engine picks with the second.
        assert_eq!(found, [expected[0], expected[2]]);
        let picked = if expected[1] < 0.5 { 1.0 } else { 2.0 };
        assert_eq!(number(&model, end.state(), "x"), picked);
    }
}

/// Every shape, each optional so that one can be tried at a time.
fn shapes() -> Vec<Input> {
    let number = || Box::new(Shape::Value(Parameter::Number));
    let optional = |name, shape: Shape| Input::optional(name, shape);
    vec![
        optional("num", Parameter::Number.into()),
        optional("flag", Parameter::Boolean.into()),
        optional("word", Parameter::Text.into()),
        optional("out", Shape::Outcome),
        optional("list", Shape::List(number())),
        optional("map", Shape::Map(number())),
        optional("per", Shape::Outcomes(number())),
        optional(
            "fields",
            Shape::Fields(vec![
                Input::required("x", Parameter::Number),
                Input::optional("y", Parameter::Number),
            ]),
        ),
        optional(
            "one",
            Shape::OneOf(vec![
                Input::optional("a", Parameter::Number),
                Input::optional("b", Parameter::Number),
            ]),
        ),
        optional(
            "deep",
            Shape::List(Box::new(Shape::Fields(vec![Input::required(
                "c",
                Parameter::Number,
            )]))),
        ),
    ]
}

#[test]
fn a_module_sees_every_shape() {
    let registry = with(shapes(), |call| {
        assert_eq!(call.number("num"), Some(11.0));
        assert_eq!(call.boolean("flag"), Some(true));
        assert_eq!(call.text("word"), Some("pair"));
        assert_eq!(call.text("out"), Some("two"));
        let get = |name| call.get(name).unwrap();
        let list: Vec<_> = get("list").list().map(|v| v.number().unwrap()).collect();
        assert_eq!(list, [1.0, 10.0]);
        // Keys in file order, numbers among them as text.
        let map: Vec<_> = get("map").entries().map(|(k, v)| (k, v.number())).collect();
        assert_eq!(map, [("z", Some(1.0)), ("7", Some(2.0))]);
        let per: Vec<_> = get("per").entries().map(|(k, _)| k).collect();
        assert_eq!(per, ["two", "one"]);
        assert_eq!(get("fields").get("x").and_then(|v| v.number()), Some(1.0));
        assert!(get("fields").get("y").is_none());
        assert_eq!(get("one").get("b").and_then(|v| v.number()), Some(10.0));
        let deep: Vec<_> = get("deep")
            .list()
            .map(|d| d.get("c").unwrap().number().unwrap())
            .collect();
        assert_eq!(deep, [10.0, 20.0]);
        // The wrong view of a value gives nothing.
        assert!(get("list").value().is_none());
        assert_eq!(get("list").entries().count(), 0);
        assert_eq!(get("num").list().count(), 0);
        assert!(get("num").get("x").is_none());
        call.weigh("one", 1.0);
        Ok(())
    });
    let with = "m
    with:
      num: \"luck + 1\"
      flag: \"luck > 0\"
      word: plan
      out: two
      list: [1, luck]
      map: { z: 1, 7: 2 }
      per: { two: 1, one: 2 }
      fields: { x: 1 }
      one: { b: \"luck\" }
      deep: [{ c: luck }, { c: \"2 * luck\" }]";
    let model = small(&node(with)).build_with(&registry);
    finish(&model, 0, 0);
}

fn errors(registry: &Registry, nodes: &str) -> Vec<String> {
    let loaded = small(nodes).load(registry);
    loaded.errors().iter().map(ToString::to_string).collect()
}

#[test]
fn every_wrong_entry_is_reported_where_it_is() {
    let registry = with(shapes(), |_| Ok(()));
    #[rustfmt::skip]
    let cases = [
        ("num: [1]", "num", "expected a number or a formula, found a list"),
        ("flag: {}", "flag", "expected true, false or a formula, found a mapping"),
        ("word: [a]", "word", "expected text, found a list"),
        ("word: 3", "word", "this needs text"),
        ("out: tow", "out", "this node has no outcome 'tow' (did you mean 'two'?)"),
        ("out: 3", "out", "expected the name of an outcome, found a number"),
        ("list: 3", "list", "expected a list, found a number"),
        ("list: [1, true]", "list[1]", "this needs a number"),
        ("map: [1]", "map", "expected a mapping, found a list"),
        ("map: { k: 1, k: 2 }", "map.k", "'k' is defined twice"),
        ("per: { onne: 1 }", "per.onne", "this node has no outcome 'onne' (did you mean 'one'?)"),
        ("fields: {}", "fields", "missing field 'x'"),
        ("fields: { x: 1, yy: 2 }", "fields.yy", "unknown field 'yy'"),
        ("fields: text", "fields", "expected a mapping, found text"),
        ("one: {}", "one", "needs exactly one of 'a' or 'b'"),
        ("one: { a: 1, b: 2 }", "one", "needs exactly one of 'a' or 'b'"),
        ("one: { c: 1 }", "one.c", "unknown field 'c'"),
        ("deep: [{ c: 1 }, { c: nope }]", "deep[1].c", "no variable called 'nope'"),
    ];
    for (entry, path, message) in cases {
        let found = errors(&registry, &node(&format!("m\n    with: {{ {entry} }}")));
        assert_eq!(found.len(), 1, "{entry}: {found:#?}");
        let start = format!("main.yaml: nodes.a.with.{path}: ");
        assert!(found[0].starts_with(&start), "{entry}: {found:#?}");
        assert!(found[0].contains(message), "{entry}: {found:#?}");
        assert!(found[0].contains("(line "), "{entry}: {found:#?}");
    }

    // Without the module, a name of an outcome is not taken for a formula.
    let found = errors(&registry, &node("mm\n    with: { out: two, per: [one] }"));
    assert_eq!(found.len(), 1, "{found:#?}");
    assert!(found[0].contains("no module called 'mm'"), "{found:#?}");

    let found = errors(&registry, &node("together"));
    assert_eq!(
        found,
        ["main.yaml: nodes.a.module: module 'together' cannot be used at a chance node (line 6)"]
    );
}

#[test]
fn a_formula_that_fails_is_reported_at_its_own_place() {
    let registry = with(shapes(), |_| Ok(()));
    let nodes = node("m\n    with: { deep: [{ c: 1 }, { c: \"1 / x\" }] }");
    let error = fail(&small(&nodes).build_with(&registry));
    assert_eq!(error.message, "division by zero");
    assert_eq!(error.path, "nodes.a.with.deep[1].c");
}

#[test]
fn a_model_built_without_the_chance_module_reports_it() {
    let loaded = small(&node("m")).load(&with(Vec::new(), |_| Ok(())));
    let project = loaded.into_project().unwrap();
    let errors = Model::new(&project, &Registry::default()).unwrap_err();
    assert_eq!(errors.len(), 1, "{errors:#?}");
    assert_eq!(errors[0].message, "no module called 'm'");
}

#[test]
fn a_registry_refuses_shapes_that_cannot_work() {
    struct Takes(Vec<Input>, Vec<Use>);
    impl Module for Takes {
        fn inputs(&self) -> Vec<Input> {
            self.0.clone()
        }
        fn uses(&self) -> Vec<Use> {
            self.1.clone()
        }
        fn stack(&self, _: &Call, _: Cause, _: &mut [StackView]) -> Result<(), String> {
            Ok(())
        }
    }
    let refused = |shape: Shape, uses: Vec<Use>| {
        let module = Takes(vec![Input::optional("a", shape)], uses);
        let added = panic::catch_unwind(AssertUnwindSafe(|| {
            Registry::default().register_module("new", module);
        }));
        added.is_err()
    };
    let list = |shape| Shape::List(Box::new(shape));
    let outcomes = Shape::Outcomes(Box::new(Parameter::Number.into()));
    for shape in [Shape::Outcome, list(Shape::Outcome), list(outcomes)] {
        assert!(!refused(shape.clone(), vec![Use::Chance]));
        assert!(refused(shape, vec![Use::Chance, Use::Stacking]));
    }
    let field = |name| Input::optional(name, Parameter::Number);
    for fields in [vec![field("B")], vec![field("b"), field("b")]] {
        assert!(refused(Shape::Fields(fields.clone()), vec![Use::Chance]));
        assert!(refused(list(Shape::OneOf(fields)), vec![Use::Chance]));
    }
}

/// The odds of `table`, choosing by `target`.
fn table(target: &str, odds: &str) -> String {
    node(&format!(
        "table\n    with: {{ target: \"{target}\", odds: {odds} }}"
    ))
}

const ODDS: &str =
    "{ flush: { one: 7, two: 93 }, pair: { one: \"50 + luck\", two: 40 }, high: { two: 1 } }";

#[test]
fn a_table_weighs_the_outcomes_of_its_target() {
    // `plan` is `pair`: 60 to 40. A flush is 7 to 93, and `one` is left out of
    // `high`, so it never happens.
    for (target, one) in [("plan", 0.6), ("'flush'", 0.07), ("'high'", 0.0)] {
        let model = small(&table(target, ODDS)).build();
        let solution = solve(&model).unwrap();
        close(chance(&model, &solution, 1.0), one);
        close(chance(&model, &solution, 2.0), 1.0 - one);
        agrees(&model, None, &solution);
    }
    let error = fail(&small(&table("'full'", ODDS)).build());
    assert_eq!(error.message, "module 'table': no odds for 'full'");
    let error = fail(&small(&table("plan", "{ pair: { one: \"x - 1\" } }")).build());
    assert_eq!(
        error.message,
        "module 'table': the weight of 'one' must be 0 or more, not -1"
    );
    let found = errors(&Registry::default(), &table("plan", "{ pair: { uno: 1 } }"));
    assert_eq!(found.len(), 1, "{found:#?}");
    let place = "main.yaml: nodes.a.with.odds.pair.uno: ";
    assert!(found[0].starts_with(place), "{found:#?}");

    let start = Scalar::Text("pair".to_string());
    let model = small(&table("plan", ODDS)).build();
    assert_eq!(
        model.variable(finish(&model, 0, 0).state(), "plan"),
        Some(start)
    );
}
