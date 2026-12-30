//! Compiling and evaluating formulas against a small project.

use super::*;
use crate::load;

const FILES: [(&str, &str); 4] = [
    (
        "project.yaml",
        "version: 1\nstart: g\ninclude: { state: state.yaml, items: items.yaml, graphs: g.yaml }\n",
    ),
    (
        "state.yaml",
        "variables:
  n: { type: number, start: 3 }
  zero: { type: number, start: 0 }
  big: { type: number, start: 1.0e308 }
  flag: { type: boolean, start: true }
  color: { type: text, values: [red, green, blue], start: green }
  floor: { type: number, start: 7 }
collections:
  bag: {}
  shelf: {}
tables:
  square: { -1: 5, 0: 9, 1: 1, 2: 4 }
  price: { red: 10, green: 20 }
  mixed: { 1: 100, '1': 200 }
  empty: {}
",
    ),
    (
        "items.yaml",
        "a: { tags: [x], attrs: { cost: 4, kind: red, rare: true } }
b: { tags: [x, y], attrs: { cost: 6, kind: green, only: 1 } }
c: {}
",
    ),
    ("g.yaml", "id: g\nentry: e\nnodes: { e: { type: end } }\n"),
];

fn project() -> Project {
    load(&Registry::default(), |file| {
        let found = FILES.iter().find(|(name, _)| *name == file);
        found
            .map(|(_, text)| text.to_string())
            .ok_or_else(|| "no such file".to_string())
    })
    .into_project()
    .expect("a valid project")
}

const A: ItemId = ItemId(0);
const B: ItemId = ItemId(1);
const C: ItemId = ItemId(2);

/// Evaluates with `bag` holding a, b and b.
fn run(
    registry: &Registry,
    source: &str,
    scope: Scope,
    item: Option<ItemId>,
) -> Result<Scalar, String> {
    let project = project();
    let mut compiler = Compiler::new(&project, registry);
    let compiled = compiler
        .compile(source, scope, &Expected::Any)
        .unwrap_or_else(|errors| panic!("{source}: {errors:?}"));
    let mut state = compiler.start_state();
    state.collections[0] = vec![A, B, B];
    let env = Env {
        state: &state,
        item,
        counters: &[],
    };
    match compiled.eval(&env) {
        Ok(value) => Ok(compiled.scalar(value)),
        Err(fault) => Err(fault.to_string()),
    }
}

fn value(source: &str) -> Scalar {
    run(&Registry::default(), source, Scope::NoItem, None).expect(source)
}

fn of_item(source: &str, item: ItemId) -> Result<Scalar, String> {
    run(&Registry::default(), source, Scope::AnyItem, Some(item))
}

fn fault(source: &str) -> String {
    run(&Registry::default(), source, Scope::NoItem, None).expect_err(source)
}

fn number(n: f64) -> Scalar {
    Scalar::Number(n)
}

fn text(t: &str) -> Scalar {
    Scalar::Text(t.to_string())
}

#[test]
fn operators_and_functions() {
    for (source, expected) in [
        ("1 + 2 * 3 - 4 / 8", 6.5),
        ("-n", -3.0),
        ("-n * -2", 6.0),
        ("min(n, 1) + max(n, 10)", 11.0),
        ("floor(2.7) + floor(-2.5)", -1.0),
        // A variable may share a function's name.
        ("floor(floor / 2) + floor", 10.0),
        ("square[2] + square[-1] + square[n - 3]", 18.0),
        ("square[-0] + square[zero * -1]", 18.0),
        ("price[color] + price['red']", 30.0),
        ("mixed[1] + mixed['1']", 300.0),
        ("count(bag)", 3.0),
        ("count(shelf)", 0.0),
        ("count(bag, 'x')", 3.0),
        ("count(bag, 'y')", 2.0),
        ("sum(bag, 'cost')", 16.0),
        // The item without it counts as 0.
        ("sum(bag, 'only')", 2.0),
        ("sum(shelf, 'cost')", 0.0),
        ("if(flag, 1, 2) + if(not flag, 10, 20)", 21.0),
    ] {
        assert_eq!(value(source), number(expected), "{source}");
    }
    for (source, expected) in [
        ("n == 3", true),
        ("n != 3", false),
        ("n < 3", false),
        ("n <= 3", true),
        ("n > 3", false),
        ("n >= 3", true),
        ("zero == -zero", true),
        ("flag == true", true),
        ("flag != false", true),
        ("color == 'green'", true),
        ("color != 'green'", false),
        ("'red' == color", false),
        ("not flag", false),
        ("flag and n == 3", true),
        ("flag and false", false),
        ("false or flag", true),
        ("false or not flag", false),
        ("not n == 4", true),
    ] {
        assert_eq!(value(source), Scalar::Boolean(expected), "{source}");
    }
    assert_eq!(value("color"), text("green"));
    assert_eq!(value("if(flag, 'new', color)"), text("new"));
    assert_eq!(value("if(not flag, 'new', color)"), text("green"));
}

#[test]
fn items() {
    assert_eq!(of_item("item.cost * 2", B), Ok(number(12.0)));
    assert_eq!(of_item("item.kind", B), Ok(text("green")));
    assert_eq!(of_item("item.rare", A), Ok(Scalar::Boolean(true)));
    assert_eq!(of_item("price[item.kind]", A), Ok(number(10.0)));
    assert_eq!(of_item("tagged(item, 'y')", A), Ok(Scalar::Boolean(false)));
    assert_eq!(of_item("tagged(item, 'y')", B), Ok(Scalar::Boolean(true)));
    assert_eq!(
        of_item("item.cost", C),
        Err("item 'c' has no attribute 'cost'".to_string())
    );
    assert_eq!(
        of_item("item.cost", ItemId(99)),
        Err("item '?' has no attribute 'cost'".to_string())
    );
    let none = run(&Registry::default(), "item.cost", Scope::AnyItem, None);
    assert_eq!(none, Err("there is no item here".to_string()));
    // In an item's own modifier, the owner's texts are the only ones.
    let owned = run(
        &Registry::default(),
        "item.kind == 'red'",
        Scope::Owner(A),
        Some(A),
    );
    assert_eq!(owned, Ok(Scalar::Boolean(true)));
}

#[test]
fn highest_and_lowest() {
    // The bag holds a, b and b. Only b has `only`.
    for (source, expected) in [
        ("highest(bag, 'cost')", 6.0),
        ("lowest(bag, 'cost')", 4.0),
        ("highest(bag, 'only')", 1.0),
        ("lowest(bag, 'only')", 1.0),
        ("highest(shelf, 'cost')", 0.0),
        ("lowest(shelf, 'cost')", 0.0),
        // Copies are counted.
        ("sum(bag, 'cost')", 16.0),
    ] {
        assert_eq!(value(source), number(expected), "{source}");
    }
}

#[test]
fn highest_and_lowest_of_nothing_that_has_it_are_0() {
    let project = project();
    let registry = Registry::default();
    let mut compiler = Compiler::new(&project, &registry);
    for source in ["highest(bag, 'only')", "lowest(bag, 'only')"] {
        let compiled = compiler
            .compile(source, Scope::NoItem, &Expected::Number)
            .unwrap();
        let mut state = compiler.start_state();
        state.collections[0] = vec![A, C];
        let env = Env {
            state: &state,
            item: None,
            counters: &[],
        };
        assert_eq!(compiled.eval(&env), Ok(0.0), "{source}");
    }
}

#[test]
fn only_the_needed_parts_are_worked_out() {
    for source in [
        "false and 1 / zero > 0",
        "true or 1 / zero > 0",
        "if(true, true, 1 / zero > 0)",
        "if(false, 1 / zero > 0, true)",
        "zero != 0 and n / zero > 2 or true",
    ] {
        assert!(matches!(value(source), Scalar::Boolean(_)), "{source}");
    }
}

#[test]
fn faults() {
    assert_eq!(fault("1 / zero"), "division by zero");
    assert_eq!(fault("1 / -zero"), "division by zero");
    assert_eq!(fault("0 / 0 + 1"), "division by zero");
    for source in ["big + big", "-big - big", "big * 2", "big / 0.5"] {
        assert_eq!(fault(source), "the result is too large to represent");
    }
    assert_eq!(fault("square[n]"), "table 'square' has no key 3");
    assert_eq!(fault("square[2.5 * 1]"), "table 'square' has no key 2.5");
    assert_eq!(
        fault("price[if(flag, 'blue', 'red')]"),
        "table 'price' has no key 'blue'"
    );
    assert_eq!(fault("true and 1 / zero > 0"), "division by zero");

    let project = project();
    let origin = crate::project::Origin {
        file: "g.yaml".into(),
        path: "nodes.e".to_string(),
        line: 3,
    };
    let registry = Registry::default();
    let mut compiler = Compiler::new(&project, &registry);
    let compiled = compiler
        .compile("1 / zero", Scope::NoItem, &Expected::Number)
        .unwrap();
    let state = compiler.start_state();
    let env = Env {
        state: &state,
        item: None,
        counters: &[],
    };
    let error = compiled.eval(&env).unwrap_err().at(&origin);
    assert_eq!(
        error.to_string(),
        "g.yaml: nodes.e: division by zero (line 3)"
    );
}

/// Asserts the start of each error of a formula.
#[track_caller]
fn rejects(source: &str, scope: Scope, expected: &Expected, errors: &[&str]) {
    let project = project();
    let registry = Registry::default();
    let found = Compiler::new(&project, &registry)
        .compile(source, scope, expected)
        .expect_err(source);
    assert_eq!(found.len(), errors.len(), "{source}: {found:#?}");
    for (found, start) in found.iter().zip(errors) {
        assert!(found.starts_with(start), "{source}: {found}");
    }
}

#[test]
fn names_and_types_are_checked() {
    for (source, error) in [
        ("zer", "no variable called 'zer' (did you mean 'zero'?)"),
        ("bag + 1", "'bag' is a collection, not a value: count"),
        ("square + 1", "'square' is a table: look up a key"),
        ("min + 1", "'min' is a function: write min(...)"),
        (
            "sqare[1]",
            "no table called 'sqare' (did you mean 'square'?)",
        ),
        ("n[1]", "'n' is not a table"),
        ("bag[1]", "'bag' is not a table"),
        ("square[1][2]", "only a table can be followed by '['"),
        ("(1 + 1)[2]", "only a table"),
        ("item", "there is no item here"),
        ("item.cost", "there is no item here, so 'item.cost'"),
        ("tagged(item, 'x')", "there is no item here"),
        ("n.cost", "'.cost' can only follow 'item'"),
        (
            "flor(1)",
            "no function called 'flor' (did you mean 'floor'?)",
        ),
        ("item(1)", "no function called 'item'"),
        (
            "count(bags)",
            "no collection called 'bags' (did you mean 'bag'?)",
        ),
        ("count(n)", "'n' is not a collection"),
        ("count(1)", "the first value of 'count' must be the name"),
        ("count()", "'count' needs 1 or 2 values, not 0"),
        ("count(bag, 'x', 1)", "'count' needs 1 or 2 values, not 3"),
        (
            "count(bag, color)",
            "the second value of 'count' must be a name",
        ),
        ("count(bag, 'z')", "no item has the tag 'z'"),
        ("sum(bag)", "'sum' needs 2 values, not 1"),
        (
            "sum(bag, 'cots')",
            "no item has an attribute 'cots' (did you mean 'cost'?)",
        ),
        (
            "sum(bag, 'kind')",
            "'kind' is text, so 'sum' cannot add it up",
        ),
        ("sum(bag, 'rare')", "'rare' is a boolean"),
        ("highest(bag)", "'highest' needs 2 values, not 1"),
        ("lowest(bag, 'cost', 1)", "'lowest' needs 2 values, not 3"),
        ("highest(n, 'cost')", "'n' is not a collection"),
        (
            "lowest(1, 'cost')",
            "the first value of 'lowest' must be the name",
        ),
        (
            "highest(bag, color)",
            "the second value of 'highest' must be a name",
        ),
        (
            "lowest(bag, 'cots')",
            "no item has an attribute 'cots' (did you mean 'cost'?)",
        ),
        (
            "highest(bag, 'kind')",
            "'kind' is text, so 'highest' cannot compare it",
        ),
        ("lowest(bag, 'rare')", "'rare' is a boolean, so 'lowest'"),
        ("min(1)", "'min' needs 2 values, not 1"),
        ("max(1, 2, 3)", "'max' needs 2 values, not 3"),
        ("floor()", "'floor' needs 1 value, not 0"),
        ("if(flag, 1)", "'if' needs 3 values, not 2"),
        (
            "if(1, 2, 3)",
            "the condition of 'if' needs true or false, not a number",
        ),
        (
            "if(flag, 2, color)",
            "both results of 'if' need the same type, not a number and text",
        ),
        ("min(flag, 1)", "'min' needs a number, not a boolean"),
        ("floor(color)", "'floor' needs a number, not text"),
        ("-flag", "'-' needs a number"),
        ("not n", "'not' needs true or false, not a number"),
        ("n and flag", "'and' needs true or false"),
        ("flag or color", "'or' needs true or false, not text"),
        ("flag + 1", "'+' needs a number, not a boolean"),
        ("color < 'red'", "'<' needs a number, not text"),
        ("n == flag", "cannot compare a number with a boolean"),
        ("color != 1", "cannot compare text with a number"),
        (
            "color == 'gren'",
            "these can never be equal: the other side is never 'gren' (did you mean 'green'?)",
        ),
        (
            "'gren' != color",
            "these can never be equal: the other side is never 'gren'",
        ),
        ("'a' == 'b'", "these can never be equal"),
        (
            "color == if(flag, 'a', 'b')",
            "these can never be equal: they have no text",
        ),
        ("square[flag]", "a table key must be a number or text"),
        ("square[3]", "table 'square' has no key 3"),
        ("square[-2]", "table 'square' has no key -2"),
        ("square['1']", "table 'square' has no key '1'"),
        (
            "price['gren']",
            "table 'price' has no key 'gren' (did you mean 'green'?)",
        ),
        (
            "price[if(flag, 'x', 'y')]",
            "table 'price' has none of the keys 'x', 'y'",
        ),
        ("price[1]", "table 'price' has no number keys"),
        ("empty[n]", "table 'empty' has no number keys"),
    ] {
        rejects(source, Scope::NoItem, &Expected::Any, &[error]);
    }
    rejects(
        "item",
        Scope::AnyItem,
        &Expected::Any,
        &["'item' cannot be used on its own"],
    );
    rejects(
        "tagged(n, 'x')",
        Scope::AnyItem,
        &Expected::Any,
        &["the first value of 'tagged' must be 'item'"],
    );
    rejects(
        "item.nope",
        Scope::AnyItem,
        &Expected::Any,
        &["no item has an attribute 'nope'"],
    );
    rejects(
        "item.only",
        Scope::Owner(A),
        &Expected::Any,
        &["'a' has no attribute 'only'"],
    );
    rejects(
        "item.kind == 'green'",
        Scope::Owner(A),
        &Expected::Any,
        &["these can never be equal"],
    );
}

#[test]
fn independent_mistakes_are_all_reported() {
    rejects(
        "golt + flag * 2 > count(bags) and sum(bag, 'no') == zzz(yyy)",
        Scope::NoItem,
        &Expected::Boolean,
        &[
            "no variable called 'golt'",
            "'*' needs a number",
            "no collection called 'bags'",
            "no item has an attribute 'no'",
            "no function called 'zzz'",
            "no variable called 'yyy'",
        ],
    );
}

#[test]
fn expected_types() {
    let colors = Expected::Text(vec!["red".to_string(), "green".to_string()]);
    for (source, expected, error) in [
        (
            "n",
            &Expected::Boolean,
            "this needs true or false, but the formula gives a number",
        ),
        (
            "flag",
            &Expected::Number,
            "this needs a number, but the formula gives a boolean",
        ),
        (
            "color",
            &Expected::NumberOrBoolean,
            "this needs a number or a boolean",
        ),
        (
            "n",
            &colors,
            "this needs one of 'red', 'green', but the formula gives a number",
        ),
        (
            "color",
            &colors,
            "this needs one of 'red', 'green', but can be 'blue'",
        ),
        (
            "'gren'",
            &colors,
            "this needs one of 'red', 'green', but can be 'gren' (did you mean 'green'?)",
        ),
    ] {
        rejects(source, Scope::NoItem, expected, &[error]);
    }
    let project = project();
    let registry = Registry::default();
    let mut compiler = Compiler::new(&project, &registry);
    let compiled = compiler
        .compile("if(flag, 'red', 'green')", Scope::NoItem, &colors)
        .unwrap();
    assert_eq!(
        compiled.ty(),
        &Type::Text(vec!["green".to_string(), "red".to_string()])
    );
    let state = compiler.start_state();
    let env = Env {
        state: &state,
        item: None,
        counters: &[],
    };
    let mut plain =
        |value: Value, expected| compiler.compile_value(&value, Scope::NoItem, &expected);
    let two = plain(Value::Number(2.0), Expected::Number).unwrap();
    assert_eq!(two.eval(&env), Ok(2.0));
    let yes = plain(Value::Boolean(true), Expected::Boolean).unwrap();
    assert_eq!(yes.scalar(yes.eval(&env).unwrap()), Scalar::Boolean(true));
    assert!(plain(Value::Boolean(true), Expected::Number).is_err());
    assert!(plain(Value::Number(1.0), Expected::Boolean).is_err());
    assert!(plain(Value::Number(f64::NAN), Expected::Number).is_err());
}

#[test]
fn compiled_formulas_can_be_shared_between_threads() {
    fn shared<T: Send + Sync>() {}
    shared::<Compiled>();
    shared::<Registry>();
    assert!(size_of::<Result<f64, Fault>>() <= 16);
}

fn registry() -> Registry {
    let mut registry = Registry::default();
    registry.register(
        "mix",
        &[Parameter::Number, Parameter::Boolean, Parameter::Text],
        Returns::Number,
        |arguments| match arguments {
            [Argument::Number(n), Argument::Boolean(b), Argument::Text(t)] => Ok(Scalar::Number(
                n * 100.0 + f64::from(u8::from(*b)) * 10.0 + t.len() as f64,
            )),
            other => Err(format!("{other:?}")),
        },
    );
    registry.register("lucky", &[], Returns::Boolean, |_| {
        Ok(Scalar::Boolean(true))
    });
    let shades = ["red", "teal"].map(String::from).to_vec();
    registry.register("shade", &[Parameter::Number], Returns::Text(shades), |a| {
        Ok(match a {
            [Argument::Number(1.0)] => Scalar::Text("red".into()),
            [Argument::Number(2.0)] => Scalar::Text("teal".into()),
            [Argument::Number(3.0)] => Scalar::Text("pink".into()),
            [Argument::Number(4.0)] => Scalar::Number(1.0),
            _ => return Err("too many shades".to_string()),
        })
    });
    registry.register("broken", &[Parameter::Number], Returns::Number, |a| {
        Ok(match a {
            [Argument::Number(1.0)] => Scalar::Number(f64::INFINITY),
            [Argument::Number(2.0)] => Scalar::Number(f64::NAN),
            [Argument::Number(3.0)] => Scalar::Boolean(true),
            _ => Scalar::Text("x".into()),
        })
    });
    registry
}

#[test]
fn registered_functions_are_called() {
    let call = |source| run(&registry(), source, Scope::NoItem, None);
    assert_eq!(call("mix(n, flag, color)"), Ok(number(315.0)));
    assert_eq!(call("mix(1, false, 'é')"), Ok(number(102.0)));
    assert_eq!(call("lucky() and flag"), Ok(Scalar::Boolean(true)));
    assert_eq!(call("shade(2)"), Ok(text("teal")));
    assert_eq!(call("shade(1) == color"), Ok(Scalar::Boolean(false)));
    assert_eq!(call("price[shade(1)]"), Ok(number(10.0)));
    for (source, message) in [
        (
            "shade(3)",
            "'shade' returned 'pink', which is not one of its texts",
        ),
        ("shade(4)", "'shade' returned a number"),
        ("shade(5)", "'shade' failed: too many shades"),
        ("broken(1)", "'broken' returned inf"),
        ("broken(2)", "'broken' returned NaN"),
        ("broken(3)", "'broken' returned a boolean"),
        ("broken(4)", "'broken' returned text"),
        // A fault in an argument comes first.
        ("broken(1 / zero)", "division by zero"),
    ] {
        assert_eq!(call(source), Err(message.to_string()), "{source}");
    }
}

#[test]
fn registered_functions_are_checked() {
    let project = project();
    let registry = registry();
    for (source, error) in [
        ("mix(1, true)", "'mix' needs 3 values, not 2"),
        (
            "mix(flag, true, 'a')",
            "value 1 of 'mix' needs a number, not a boolean",
        ),
        ("mix(1, 1, 'a')", "value 2 of 'mix' needs true or false"),
        ("mix(1, true, 1)", "value 3 of 'mix' needs text"),
        ("shade(1) == 'blue'", "these can never be equal"),
        ("lucky", "'lucky' is a function"),
        (
            "lucy()",
            "no function called 'lucy' (did you mean 'lucky'?)",
        ),
    ] {
        let errors = Compiler::new(&project, &registry)
            .compile(source, Scope::NoItem, &Expected::Any)
            .expect_err(source);
        assert!(errors[0].starts_with(error), "{source}: {errors:?}");
    }
}

#[test]
fn bad_registrations_panic() {
    let register = |name: &str, returns: Returns| {
        let name = name.to_string();
        let result = std::panic::catch_unwind(move || {
            let mut registry = registry();
            registry.register(&name, &[], returns, |_| Ok(Scalar::Number(0.0)));
        });
        result.is_err()
    };
    for name in ["", "Bad", "a-b", "count", "if", "item", "not", "mix"] {
        assert!(register(name, Returns::Number), "{name}");
    }
    assert!(register("new", Returns::Text(Vec::new())));
    assert!(!register("new", Returns::Number));
}

/// The deepest formulas allowed, in every shape that nests.
fn deepest() -> Vec<String> {
    let n = parse::MAX_DEPTH as usize;
    let nest = |open: &str, middle: &str, close: &str, times: usize| {
        format!("{}{middle}{}", open.repeat(times), close.repeat(times))
    };
    vec![
        vec!["1"; n].join(" + "),
        vec!["flag"; n].join(" and "),
        nest("(", "1", ")", n - 1),
        nest("(1 + ", "1", ")", n - 1),
        nest("-", "1", "", n - 1),
        nest("not ", "flag", "", n - 1),
        nest("floor(", "1", ")", n - 1),
        nest("min(1, ", "1", ")", n - 1),
        nest("if(flag, ", "1", ", 2)", n - 1),
        nest("if(flag, ", "'a'", ", 'b')", n - 1),
        nest("square[", "1", "]", n - 1),
        nest("broken(", "1", ")", n - 1),
        nest("zzz(", "1", ")", n - 1),
        nest("(", "1", ").x", n - 1),
        nest("sum(", "1", ")", n - 1),
    ]
}

#[test]
fn the_deepest_formulas_fit_in_a_small_stack() {
    let work = || {
        let project = project();
        let registry = registry();
        let mut compiler = Compiler::new(&project, &registry);
        let state = compiler.start_state();
        let env = Env {
            state: &state,
            item: None,
            counters: &[],
        };
        for source in deepest() {
            if let Ok(compiled) = compiler.compile(&source, Scope::NoItem, &Expected::Any) {
                let _ = compiled.eval(&env);
            }
            let deeper = format!("-({source})");
            assert!(
                compiler
                    .compile(&deeper, Scope::NoItem, &Expected::Any)
                    .is_err()
            );
        }
        // Far beyond the limit.
        for source in ["(", "-", "not ", "t[", "f(", "1+", "a.b", "1<"] {
            let source = source.repeat(100_000);
            let result = compiler.compile(&source, Scope::NoItem, &Expected::Any);
            assert!(result.is_err());
        }
    };
    // Less than the 2 MB a thread gets by default, to leave the caller room.
    let thread = std::thread::Builder::new().stack_size(7 << 18);
    thread.spawn(work).unwrap().join().unwrap();
}

#[test]
fn mangled_formulas_do_not_panic() {
    let valid = [
        "1.5 + n * -2 / floor(floor)",
        "not flag and color == 'green' or n >= 3",
        "if(count(bag, 'x') > 0, sum(bag, 'cost'), square[n - 2])",
        "price[item.kind] <= min(max(item.cost, 1), 9) != tagged(item, 'y')",
        "mix(n, lucky(), shade(1)) < mixed['1']",
    ];
    let replacements = [
        "", " ", "(", ")", "[", "]", ",", ".", "'", "\"", "=", "!", "<", "-", "+", "/", "0", "9",
        "a", "A", "_", "é", "💥", "\0", "\n", "\u{301}", "item", " not ",
    ];
    let project = project();
    let registry = registry();
    let mut compiler = Compiler::new(&project, &registry);
    let mut state = compiler.start_state();
    state.collections[0] = vec![A, C];
    let env = Env {
        state: &state,
        item: Some(C),
        counters: &[],
    };
    let mut attempt = |source: &str| {
        if let Ok(compiled) = compiler.compile(source, Scope::AnyItem, &Expected::Any) {
            let _ = compiled.eval(&env).map(|value| compiled.scalar(value));
        }
    };
    for source in valid {
        attempt(source);
        for (index, c) in source.char_indices() {
            let (before, after) = (&source[..index], &source[index + c.len_utf8()..]);
            attempt(before);
            attempt(after);
            for replacement in replacements {
                attempt(&format!("{before}{replacement}{after}"));
                attempt(&format!("{before}{replacement}{c}{after}"));
            }
        }
    }
}
