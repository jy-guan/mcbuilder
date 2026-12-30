//! Formulas as part of the load of a project.

mod common;

use common::Tower;
use mcbuilder_engine::Registry;
use mcbuilder_engine::formula::{Compiler, Env, Expected, ItemId, Parameter, Returns, Scope};
use mcbuilder_engine::project::{Effect, NodeKind, Policy, Project, Scalar, Value};

/// The Tower, with one formula changed or added, must give this one error.
#[track_caller]
fn one_error(tower: Tower, file: &str, from: &str, to: &str, path: &str, what: &str) {
    let place = format!("{file}: {path}: ");
    tower.edit(file, from, to).fails(&[(&place, what)]);
}

/// Adds the use of a module `m`, given a bad formula, at `path`.
#[track_caller]
fn unknown_module(file: &str, from: &str, to: &str, path: &str) {
    Tower::new().edit(file, from, to).fails(&[
        (&format!("{file}: {path}.module: "), "no module called 'm'"),
        (
            &format!("{file}: {path}.with.k: "),
            "no variable called 'golt' (did you mean 'gold'?)",
        ),
    ]);
}

#[test]
fn tower_stays_valid() {
    assert_eq!(Tower::new().errors(), Vec::<String>::new());
    assert_eq!(Tower::with_modules().errors(), Vec::<String>::new());
}

#[test]
fn a_bad_formula_is_reported_wherever_it_is() {
    let golt = "no variable called 'golt' (did you mean 'gold'?)";
    let check = |file, from, to, path, what| one_error(Tower::new(), file, from, to, path, what);
    let items = "items.yaml";
    check(
        items,
        "\"damage > 0\"",
        "\"golt > 0\"",
        "whetstone.modifiers[0].if",
        golt,
    );
    check(
        items,
        "\"mult * 2\"",
        "\"golt\"",
        "glass_blade.modifiers[0].do[0].to",
        golt,
    );
    check(
        items,
        "by: 2 }",
        "by: \"golt\" }",
        "lucky_coin.modifiers[0].do[0].by",
        golt,
    );
    // A formula given to a module is checked even if the module is unknown.
    unknown_module(
        items,
        "by: 2 }",
        "by: 2 }, { module: m, with: { k: \"golt\" } }",
        "lucky_coin.modifiers[0].do[1]",
    );
    let statuses = "statuses.yaml";
    check(
        statuses,
        "\"damage > 0\"",
        "\"damage\"",
        "focused.modifiers[0].if",
        "this needs true or false, but the formula gives a number",
    );
    check(
        statuses,
        "by: 1 }",
        "by: \"golt\" }",
        "focused.modifiers[0].do[0].by",
        golt,
    );
    check(
        statuses,
        "by: 1 }",
        "by: 1 }, { set: crit, to: \"1\" }",
        "focused.modifiers[0].do[1].to",
        "this needs true or false",
    );
    unknown_module(
        statuses,
        "by: 1 }",
        "by: 1 }, { module: m, with: { k: \"golt\" } }",
        "focused.modifiers[0].do[1]",
    );
    check(
        statuses,
        "after: 2",
        "after: \"golt\"",
        "focused.expires.after",
        golt,
    );
    check(
        statuses,
        "  modifiers:",
        "  stacking: { module: together, with: { when: \"golt\" } }\n  modifiers:",
        "focused.stacking.with.when",
        golt,
    );
    let climb = "graphs/climb.yaml";
    check(
        climb,
        "\"2 + floor\"",
        "\"2 +\"",
        "nodes.reward.do[0].by",
        "at character 4: the formula ends",
    );
    check(
        climb,
        "\"floor == 5\"",
        "\"floor = 5\"",
        "nodes.at_top.cases[0].if",
        "at character 7: use '=='",
    );
    check(
        climb,
        "shop: { next: shop }",
        "shop: { if: \"golt > 1\", next: shop }",
        "nodes.between.options.shop.if",
        golt,
    );
    check(
        climb,
        "[{ gain: focused }]",
        "[{ gain: focused }, { add: gold, by: \"golt\" }]",
        "nodes.between.options.train.do[1].by",
        golt,
    );
    check(
        climb,
        "[{ add: climbs, by: 1 }]",
        "[{ add: climbs, by: \"golt\" }]",
        "nodes.win.do[0].by",
        golt,
    );
    let fight = "graphs/fight.yaml";
    check(
        fight,
        "\"crit_weight\"",
        "\"crit\"",
        "nodes.swing.outcomes.crit.weight",
        "this needs a number",
    );
    check(
        fight,
        "to: 2 }",
        "to: \"golt\" }",
        "nodes.swing.outcomes.hit.do[0].to",
        golt,
    );
    let shop = "graphs/shop.yaml";
    check(
        shop,
        "item.rarity]",
        "item.rarty]",
        "nodes.stock.draw.weight",
        "no item has an attribute 'rarty' (did you mean 'rarity'?)",
    );
    check(
        shop,
        "count(owned) < 3",
        "count(owed) < 3",
        "nodes.buy.pick.if",
        "no collection called 'owed' (did you mean 'owned'?)",
    );
    check(
        shop,
        "\"-item.cost\"",
        "\"-item.cots\"",
        "nodes.buy.do[0].by",
        "no item has an attribute 'cots'",
    );
    unknown_module(
        shop,
        "{ move: item, to: owned }",
        "{ move: item, to: owned }, { module: m, with: { k: \"golt\" } }",
        "nodes.buy.do[2]",
    );
    let policies = "policies.yaml";
    check(
        policies,
        "train: \"4\"",
        "train: \"golt\"",
        "big_spender.scores.climb.between.train",
        golt,
    );
    check(
        policies,
        "pick: \"item.cost\"",
        "pick: \"item.rarity\"",
        "big_spender.scores.shop.buy.pick",
        "this needs a number, but the formula gives text",
    );
    check(
        policies,
        "'crit'), 10",
        "'crt'), 10",
        "combo_seeker.scores.shop.buy.pick",
        "no item has the tag 'crt' (did you mean 'crit'?)",
    );
    let metrics = "metrics.yaml";
    check(
        metrics,
        "value: \"floor\"",
        "value: \"flor(1)\"",
        "floor_reached.value",
        "no function called 'flor' (did you mean 'floor'?)",
    );
    check(
        metrics,
        "floor_target[floor]",
        "floor_targt[floor]",
        "fight_margin.value",
        "no table called 'floor_targt'",
    );
    check(
        metrics,
        "by: \"floor\"",
        "by: \"golt\"",
        "fight_margin.by",
        golt,
    );
    one_error(
        Tower::with_modules(),
        fight,
        "odds: \"crit_weight\"",
        "odds: \"golt\"",
        "nodes.swing.with.odds",
        golt,
    );
}

#[test]
fn errors_give_the_line() {
    let errors = Tower::new()
        .edit("graphs/climb.yaml", "\"floor == 5\"", "\"flor == 5\"")
        .errors();
    assert_eq!(
        errors,
        ["graphs/climb.yaml: nodes.at_top.cases[0].if: \
             no variable called 'flor' (did you mean 'floor'?) (line 14)"]
    );
}

#[test]
fn item_is_only_known_in_some_places() {
    for (file, from, to, path) in [
        (
            "statuses.yaml",
            "\"damage > 0\"",
            "\"item.cost > 0\"",
            "focused.modifiers[0].if",
        ),
        (
            "statuses.yaml",
            "after: 2",
            "after: \"item.cost\"",
            "focused.expires.after",
        ),
        (
            "graphs/climb.yaml",
            "\"floor == 5\"",
            "\"tagged(item, 'crit')\"",
            "nodes.at_top.cases[0].if",
        ),
        (
            "graphs/climb.yaml",
            "\"2 + floor\"",
            "\"item.cost\"",
            "nodes.reward.do[0].by",
        ),
        (
            "graphs/fight.yaml",
            "\"crit_weight\"",
            "\"item.cost\"",
            "nodes.swing.outcomes.crit.weight",
        ),
        (
            "policies.yaml",
            "pass: \"0\"",
            "pass: \"item.cost\"",
            "big_spender.scores.shop.buy.pass",
        ),
        (
            "policies.yaml",
            "train: \"4\"",
            "train: \"item.cost\"",
            "big_spender.scores.climb.between.train",
        ),
        (
            "metrics.yaml",
            "\"gold\"",
            "\"item.cost\"",
            "gold_left.value",
        ),
    ] {
        one_error(Tower::new(), file, from, to, path, "there is no item here");
    }
    // In a modifier, `item` is its owner.
    let tower = Tower::new().edit("items.yaml", "\"damage > 0\"", "\"item.cost > 0\"");
    assert_eq!(tower.errors(), Vec::<String>::new());
    one_error(
        tower,
        "items.yaml",
        "attrs: { cost: 4, ",
        "attrs: { price: 4, ",
        "whetstone.modifiers[0].if",
        "'whetstone' has no attribute 'cost'",
    );
    // Elsewhere it is enough that some item has the attribute.
    let tower = Tower::new().edit("items.yaml", "cost: 4, rarity: common", "rarity: common");
    assert_eq!(tower.errors(), Vec::<String>::new());
}

#[test]
fn a_note_beside_scores_is_not_a_formula() {
    let tower = Tower::new().edit(
        "policies.yaml",
        "train: \"4\" }",
        "train: \"4\", note: \"not a formula!\" }",
    );
    assert_eq!(tower.errors(), Vec::<String>::new());
    // An option of that name is scored like any other.
    Tower::new()
        .edit("graphs/climb.yaml", "train: {", "note: {")
        .edit("policies.yaml", "train: \"4\"", "note: \"golt\"")
        .edit("policies.yaml", "train: \"4\"", "note: \"4\"")
        .fails(&[(
            "policies.yaml: big_spender.scores.climb.between.note: ",
            "golt",
        )]);
}

#[test]
fn a_misspelt_option_is_reported_once() {
    Tower::new()
        .edit("policies.yaml", "pick: \"item.cost\"", "pik: \"item.cost\"")
        .fails(&[
            (
                "policies.yaml: big_spender.scores.shop.buy.pik: ",
                "no option 'pik'",
            ),
            (
                "policies.yaml: big_spender.scores.shop.buy: ",
                "no score for option 'pick'",
            ),
        ]);
}

#[test]
fn text_variables_take_only_their_values() {
    let color = "  color: { type: text, values: [red, blue], start: red }\ncollections:";
    let tower = Tower::new().edit("state.yaml", "collections:", color);
    let set = |to: &str| {
        let effect = format!("{{ set: color, to: \"{to}\" }}");
        tower.clone().edit(
            "graphs/climb.yaml",
            "{ add: gold, by: \"2 + floor\" }",
            &effect,
        )
    };
    assert_eq!(
        set("if(floor > 1, 'blue', color)").errors(),
        Vec::<String>::new()
    );
    set("'bleu'").fails(&[(
        "graphs/climb.yaml: nodes.reward.do[0].to: ",
        "but can be 'bleu' (did you mean 'blue'?)",
    )]);
}

#[test]
fn unreadable_files_do_not_cause_false_errors() {
    for (file, from, to) in [
        ("state.yaml", "start: 4 }", "start: 4"),
        ("items.yaml", "tags: [blade]", "tags: [blade"),
    ] {
        let tower = Tower::new().edit(file, from, to);
        tower.fails(&[(&format!("{file}: "), "invalid YAML")]);
    }
    let mut tower = Tower::new();
    tower.0.remove("state.yaml");
    tower.fails(&[("state.yaml: ", "cannot read")]);
    // Other mistakes are still found, but not names that may be in the file.
    tower
        .edit("graphs/climb.yaml", "\"floor == 5\"", "\"golt = 5\"")
        .edit(
            "graphs/climb.yaml",
            "\"2 + floor\"",
            "\"golt + count(x) + t[1]\"",
        )
        .fails(&[
            ("state.yaml: ", "cannot read"),
            ("graphs/climb.yaml: nodes.at_top.cases[0].if: ", "use '=='"),
        ]);
    // Items in a second file that cannot be read may have any tag, attribute
    // or text.
    let tower = Tower::new()
        .edit(
            "project.yaml",
            "items: items.yaml",
            "items: [items.yaml, more.yaml]",
        )
        .edit(
            "graphs/shop.yaml",
            "count(owned) < 3",
            "count(owned, 'new') < sum(owned, 'size') and item.rarity == 'epic' and item.new",
        );
    tower.fails(&[("more.yaml: ", "cannot read")]);
}

fn luck() -> Registry {
    let mut registry = Registry::default();
    registry.register("luck", &[Parameter::Number], Returns::Number, |_| {
        Ok(Scalar::Number(7.0))
    });
    registry
}

#[test]
fn a_registered_function_is_known_at_load() {
    let tower = Tower::new().edit("graphs/fight.yaml", "\"crit_weight\"", "\"luck(floor)\"");
    tower.fails(&[(
        "graphs/fight.yaml: nodes.swing.outcomes.crit.weight: ",
        "no function called 'luck'",
    )]);
    let project = tower
        .load_with(&luck())
        .into_project()
        .expect("a valid project");

    let NodeKind::Chance { outcomes, .. } = &project.graphs["fight"].nodes["swing"].kind else {
        panic!("not a chance node");
    };
    let weight = outcomes["crit"].weight.as_ref().unwrap();
    let registry = luck();
    let mut compiler = Compiler::new(&project, &registry);
    let compiled = compiler
        .compile_value(weight, Scope::NoItem, &Expected::Number)
        .unwrap();
    let state = compiler.start_state();
    let env = Env {
        state: &state,
        item: None,
        counters: &[],
    };
    assert_eq!(compiled.eval(&env), Ok(7.0));
}

/// Every formula in a project, with where it is and whether it can use `item`.
fn formulas(project: &Project) -> Vec<(String, &Value, Scope)> {
    let mut found = Vec::new();
    let mut add = |place: String, value, scope| {
        if matches!(value, &Value::Formula(_)) {
            found.push((place, value, scope));
        }
    };
    let effects = |effects: &'_ [Effect]| -> Vec<(usize, Value)> {
        let values = effects.iter().enumerate().filter_map(|(i, e)| match e {
            Effect::Set { to, .. } => Some((i, to.clone())),
            Effect::Add { by, .. } => Some((i, by.clone())),
            _ => None,
        });
        values.collect()
    };
    for (index, (name, item)) in project.items.iter().enumerate() {
        for modifier in &item.modifiers {
            let scope = Scope::Owner(ItemId(index));
            if let Some(condition) = &modifier.condition {
                add(format!("{name}.if"), condition, scope);
            }
            for effect in &modifier.effects {
                if let Effect::Set { to, .. } = effect {
                    add(format!("{name}.to"), to, scope);
                }
            }
        }
    }
    for (name, status) in &project.statuses {
        for condition in status.modifiers.iter().filter_map(|m| m.condition.as_ref()) {
            add(format!("{name}.if"), condition, Scope::NoItem);
        }
    }
    for (id, graph) in &project.graphs {
        for (name, node) in &graph.nodes {
            let place = format!("{id}.{name}");
            match &node.kind {
                NodeKind::Effect { effects: list, .. } => {
                    for effect in list {
                        if let Effect::Add { by, .. } = effect {
                            add(format!("{place}.by"), by, Scope::NoItem);
                        }
                    }
                }
                NodeKind::Check { cases, .. } => {
                    for (i, case) in cases.iter().enumerate() {
                        let condition = case.condition.as_ref().unwrap();
                        add(format!("{place}.if{i}"), condition, Scope::NoItem);
                    }
                }
                NodeKind::Chance { outcomes, .. } => {
                    for (outcome, branch) in outcomes {
                        let weight = branch.weight.as_ref().unwrap();
                        add(format!("{place}.{outcome}"), weight, Scope::NoItem);
                        assert!(
                            effects(&branch.effects)
                                .iter()
                                .all(|(_, v)| !matches!(v, Value::Formula(_)))
                        );
                    }
                }
                NodeKind::Draw { weight, .. } => {
                    let weight = weight.as_ref().unwrap();
                    add(format!("{place}.weight"), weight, Scope::AnyItem);
                }
                NodeKind::Pick {
                    condition,
                    effects: list,
                    ..
                } => {
                    let condition = condition.as_ref().unwrap();
                    add(format!("{place}.if"), condition, Scope::AnyItem);
                    for effect in list {
                        if let Effect::Add { by, .. } = effect {
                            add(format!("{place}.by"), by, Scope::AnyItem);
                        }
                    }
                }
                _ => {}
            }
        }
    }
    for (name, policy) in &project.policies {
        if let Policy::Weighted { scores, .. } = policy {
            for (node, scores) in scores {
                for (option, value) in &scores.options {
                    let scope = if option == "pick" {
                        Scope::AnyItem
                    } else {
                        Scope::NoItem
                    };
                    add(format!("{name}.{node}.{option}"), value, scope);
                }
            }
        }
    }
    for (name, metric) in &project.metrics {
        add(
            format!("{name}.value"),
            metric.value.as_ref().unwrap(),
            Scope::NoItem,
        );
        if let Some(by) = &metric.by {
            add(format!("{name}.by"), by, Scope::NoItem);
        }
    }
    found
}

#[test]
fn every_tower_formula_has_its_value() {
    let project = Tower::new().load().into_project().unwrap();
    let registry = Registry::default();
    let mut compiler = Compiler::new(&project, &registry);
    let mut state = compiler.start_state();
    let variable = |name| project.variables.get_index_of(name).unwrap();
    for (name, value) in [
        ("floor", 3.0),
        ("gold", 7.0),
        ("score", 15.0),
        ("swings", 2.0),
        ("damage", 5.0),
        ("mult", 2.0),
        ("crit", 1.0),
        ("crit_weight", 80.0),
    ] {
        state.variables[variable(name)] = value;
    }
    let item = |name| ItemId(project.items.get_index_of(name).unwrap());
    let owned = project.collections.get_index_of("owned").unwrap();
    state.collections[owned] = vec![item("whetstone"), item("glass_blade")];
    // Costs 5, is uncommon and has the tag `crit`.
    let offered = item("loaded_dice");

    let number = Scalar::Number;
    let yes = Scalar::Boolean(true);
    let no = Scalar::Boolean(false);
    let expected = [
        ("whetstone.if", yes.clone()),
        ("glass_blade.if", yes.clone()),
        ("glass_blade.to", number(4.0)),
        ("focused.if", yes.clone()),
        ("climb.reward.by", number(5.0)),
        ("climb.at_top.if0", no.clone()),
        ("fight.swing.crit", number(80.0)),
        ("fight.land.by", number(10.0)),
        ("fight.result.if0", yes.clone()),
        ("fight.result.if1", no),
        ("shop.stock.weight", number(25.0)),
        ("shop.buy.if", yes),
        ("shop.buy.by", number(-5.0)),
        ("big_spender.climb.between.shop", number(7.0)),
        ("big_spender.climb.between.train", number(4.0)),
        ("big_spender.shop.buy.pick", number(5.0)),
        ("big_spender.shop.buy.pass", number(0.0)),
        ("combo_seeker.climb.between.shop", number(7.0)),
        ("combo_seeker.climb.between.train", number(4.0)),
        ("combo_seeker.shop.buy.pick", number(10.0)),
        ("combo_seeker.shop.buy.pass", number(0.0)),
        ("floor_reached.value", number(3.0)),
        ("gold_left.value", number(7.0)),
        ("fight_margin.value", number(3.0)),
        ("fight_margin.by", number(3.0)),
        ("final_margin.value", number(3.0)),
    ];

    let found = formulas(&project);
    let places: Vec<&str> = found.iter().map(|(place, ..)| place.as_str()).collect();
    assert_eq!(places, expected.each_ref().map(|(place, _)| *place));
    for ((place, value, scope), (_, expected)) in found.iter().zip(&expected) {
        let compiled = compiler
            .compile_value(value, *scope, &Expected::Any)
            .unwrap_or_else(|errors| panic!("{place}: {errors:?}"));
        let env = Env {
            state: &state,
            item: match scope {
                Scope::NoItem => None,
                Scope::AnyItem => Some(offered),
                Scope::Owner(owner) => Some(*owner),
            },
            counters: &[],
        };
        let result = compiled.eval(&env).expect(place);
        assert_eq!(compiled.scalar(result), *expected, "{place}");
    }
}
