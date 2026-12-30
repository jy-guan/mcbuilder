//! Loading and validating projects.

mod common;

use common::Tower;
use mcbuilder_engine::project::{
    CallNext, Effect, NodeKind, Policy, Project, Scalar, SettingKind, TableKey, Value,
};

fn project(tower: &Tower) -> Project {
    tower.load().into_project().expect("a valid project")
}

#[test]
fn tower_loads_in_file_order() {
    let tower = project(&Tower::new());

    let items: Vec<_> = tower.items.keys().collect();
    assert_eq!(
        items,
        [
            "whetstone",
            "lucky_coin",
            "light_boots",
            "loaded_dice",
            "glass_blade"
        ]
    );
    let graphs: Vec<_> = tower.graphs.keys().collect();
    assert_eq!(graphs, ["climb", "fight", "shop"]);
    assert_eq!(tower.events, ["fight_start", "strike", "fight_end"]);
    assert_eq!(tower.limits.steps, 1000);
    assert_eq!(
        tower.tables["floor_target"].entries[1],
        (TableKey::Number(2.0), 8.0)
    );
    assert_eq!(
        tower.items["whetstone"].attrs["rarity"].0,
        Scalar::Text("common".into())
    );
    assert!(matches!(
        tower.graphs["climb"].nodes["fight"].kind,
        NodeKind::Call {
            next: CallNext::ByOutcome { .. },
            ..
        }
    ));
}

#[test]
fn quoted_numbers_are_formulas_and_plain_ones_are_not() {
    let tower = project(&Tower::new());
    let Policy::Weighted { scores, .. } = &tower.policies["big_spender"] else {
        panic!("not weighted");
    };
    let Value::Formula(train) = &scores["climb.between"].options["train"] else {
        panic!("\"4\" should be a formula");
    };
    assert_eq!(train.source, "4");
    assert_eq!(&*train.origin.file, "policies.yaml");
    assert_eq!(train.origin.path, "big_spender.scores.climb.between.train");
    assert_eq!(train.origin.line, 5);

    let NodeKind::Chance { outcomes, .. } = &tower.graphs["fight"].nodes["swing"].kind else {
        panic!("not a chance node");
    };
    assert_eq!(outcomes["miss"].weight, Some(Value::Number(30.0)));
    assert!(matches!(outcomes["crit"].weight, Some(Value::Formula(_))));
    assert!(matches!(
        outcomes["miss"].effects[1],
        Effect::Set {
            to: Value::Boolean(false),
            ..
        }
    ));
}

#[test]
fn missing_include() {
    let mut tower = Tower::new();
    tower.0.remove("items.yaml");
    // Uses of items are not all reported as well.
    tower.fails(&[("items.yaml: ", "cannot read the file")]);
}

#[test]
fn unknown_name_with_suggestion() {
    Tower::new()
        .edit("graphs/climb.yaml", "gain: focused", "gain: focussed")
        .fails(&[(
            "graphs/climb.yaml: nodes.between.options.train.do[0].gain: ",
            "no status called 'focussed' (did you mean 'focused'?) (line 20)",
        )]);
}

#[test]
fn dangling_edge() {
    Tower::new()
        .edit("graphs/climb.yaml", "next: at_top", "next: at_topp")
        .fails(&[(
            "graphs/climb.yaml: nodes.reward.next: ",
            "no node called 'at_topp' (did you mean 'at_top'?)",
        )]);
}

#[test]
fn bad_types() {
    Tower::new()
        .edit("state.yaml", "start: 4", "start: \"4\"")
        .edit("graphs/fight.yaml", "to: false", "to: 1")
        .edit("items.yaml", "cost: 3", "cost: cheap")
        .fails(&[
            (
                "state.yaml: variables.gold.start: ",
                "expected a number, found text",
            ),
            (
                "graphs/fight.yaml: nodes.swing.outcomes.miss.do[1].to: ",
                "'crit' needs true, false or a formula",
            ),
            (
                "items.yaml: lucky_coin.attrs.cost: ",
                "'cost' is text here but a number on 'whetstone'",
            ),
        ]);
}

#[test]
fn text_variables() {
    let color = "  color: { type: text, values: [red, blue], start: red }\ncollections:";
    let tower = Tower::new().edit("state.yaml", "collections:", color);
    project(&tower);

    tower
        .clone()
        .edit("state.yaml", "start: red", "start: green")
        .fails(&[(
            "state.yaml: variables.color.start: ",
            "not one of the values",
        )]);
    tower
        .edit(
            "graphs/climb.yaml",
            "{ add: gold, by: \"2 + floor\" }",
            "{ set: color, to: 3 }",
        )
        .fails(&[(
            "graphs/climb.yaml: nodes.reward.do[0].to: ",
            "'color' needs a formula",
        )]);
    Tower::new()
        .edit("state.yaml", "start: 4", "values: [a], start: 4")
        .edit(
            "state.yaml",
            "type: number, start: 1",
            "type: text, start: a",
        )
        .fails(&[
            ("state.yaml: variables.floor: ", "missing field 'values'"),
            (
                "state.yaml: variables.gold.values: ",
                "only a text variable",
            ),
            (
                "graphs/climb.yaml: nodes.ascend.do[0].add: ",
                "needs a number",
            ),
        ]);
}

#[test]
fn add_needs_a_number() {
    Tower::new()
        .edit("graphs/climb.yaml", "add: floor", "add: crit")
        .fails(&[(
            "graphs/climb.yaml: nodes.ascend.do[0].add: ",
            "'add' needs a number variable",
        )]);
}

#[test]
fn duplicates_within_a_file() {
    Tower::new()
        .append("items.yaml", "\nwhetstone: {}\n")
        .edit("graphs/climb.yaml", "  lose:", "  win:")
        .edit("state.yaml", "1: 5, 2: 8", "1: 5, 1: 8")
        .fails(&[
            ("items.yaml: whetstone: ", "'whetstone' is defined twice"),
            ("graphs/climb.yaml: nodes.win: ", "'win' is defined twice"),
            ("state.yaml: tables.floor_target.1: ", "defined twice"),
            (
                "graphs/climb.yaml: nodes.fight.next.failed: ",
                "no node called 'lose'",
            ),
        ]);
}

#[test]
fn the_old_main_file_is_named_in_one_error() {
    let mut tower = Tower::new();
    let text = tower.0.remove("project.yaml").unwrap();
    let old = tower.set("game.yaml", &text);
    assert_eq!(
        old.errors(),
        ["game.yaml: the main file is now called project.yaml: rename game.yaml to project.yaml"]
    );
    assert!(old.load().schemas().is_none());

    // Beside the new file the old one is not read.
    Tower::new().set("game.yaml", "version: [").fails(&[]);
    // A new file that is wrong is reported as it is.
    old.set("project.yaml", "version: [")
        .fails(&[("project.yaml: ", "invalid YAML")]);
}

#[test]
fn duplicates_across_files_and_kinds() {
    Tower::new()
        .edit(
            "project.yaml",
            "items: items.yaml",
            "items: [items.yaml, more.yaml]",
        )
        .set("more.yaml", "whetstone: {}\n")
        .edit("state.yaml", "offers: {}", "offers: {}\n  gold: {}")
        .edit(
            "project.yaml",
            "graphs/shop.yaml]",
            "graphs/shop.yaml, graphs/again.yaml]",
        )
        .set(
            "graphs/again.yaml",
            "id: shop\nentry: a\nnodes: { a: { type: end } }\n",
        )
        .fails(&[
            ("more.yaml: whetstone: ", "already defined in items.yaml"),
            (
                "state.yaml: collections.gold: ",
                "already a variable in state.yaml",
            ),
            (
                "graphs/again.yaml: id: ",
                "already defined in graphs/shop.yaml",
            ),
        ]);
}

#[test]
fn unknown_fields_are_all_reported() {
    Tower::new()
        .edit("project.yaml", "limits:", "limit:")
        .edit("items.yaml", "tags: [blade]", "tag: [blade]")
        .edit(
            "graphs/shop.yaml",
            "pass: leave",
            "pass: leave\n    else: leave",
        )
        .fails(&[
            (
                "project.yaml: limit: ",
                "unknown field 'limit' (did you mean 'limits'?)",
            ),
            ("items.yaml: whetstone.tag: ", "unknown field 'tag'"),
            ("graphs/shop.yaml: nodes.buy.else: ", "unknown field 'else'"),
        ]);
}

#[test]
fn notes_are_allowed_on_definitions() {
    let tower = Tower::new()
        .edit("state.yaml", "offers: {}", "offers: { note: a }")
        .edit("state.yaml", "1: 5,", "note: b, 1: 5,")
        .edit("policies.yaml", "scores:\n", "scores:\n    note: c\n")
        .edit("policies.yaml", "train: \"4\" }", "train: \"4\", note: d }")
        .edit(
            "graphs/climb.yaml",
            "  win: { type: end,",
            "  win: { note: e, type: end,",
        );
    project(&tower);
}

#[test]
fn unreachable_node() {
    Tower::new()
        .append("graphs/shop.yaml", "  orphan: { type: end }\n")
        .fails(&[(
            "graphs/shop.yaml: nodes.orphan: ",
            "cannot be reached from 'stock'",
        )]);
}

#[test]
fn a_node_next_that_every_branch_overrides() {
    Tower::new()
        .edit(
            "graphs/climb.yaml",
            "type: choice\n",
            "type: choice\n    next: nowhere\n",
        )
        .edit("graphs/climb.yaml", "next: ascend }", "next: ascend }\n")
        .fails(&[(
            "graphs/climb.yaml: nodes.between.next: ",
            "no node called 'nowhere'",
        )]);
}

#[test]
fn bad_call_outcome_map() {
    Tower::new()
        .edit("graphs/climb.yaml", "failed: lose }", "faild: lose }")
        .fails(&[
            (
                "graphs/climb.yaml: nodes.fight.next.faild: ",
                "no outcome 'faild' (did you mean 'failed'?)",
            ),
            (
                "graphs/climb.yaml: nodes.fight.next: ",
                "no node for outcome 'failed' of graph 'fight'",
            ),
        ]);
    // A graph that can end without an outcome cannot be mapped.
    Tower::new()
        .edit("graphs/fight.yaml", "outcome: failed, ", "")
        .edit("graphs/climb.yaml", ", failed: lose }", " }")
        .edit(
            "graphs/climb.yaml",
            "[{ if: \"floor == 5\", next: win }]",
            "[{ if: \"floor == 5\", next: win }, { if: false, next: lose }]",
        )
        .fails(&[(
            "graphs/climb.yaml: nodes.fight.next: ",
            "can end without an outcome",
        )]);
}

#[test]
fn move_outside_pick() {
    Tower::new()
        .edit(
            "graphs/climb.yaml",
            "{ add: floor, by: 1 }",
            "{ move: item, to: owned }",
        )
        .fails(&[(
            "graphs/climb.yaml: nodes.ascend.do[0].to: ",
            "only allowed in a pick node",
        )]);
}

#[test]
fn malformed_effects() {
    Tower::new()
        .edit(
            "graphs/climb.yaml",
            "{ add: floor, by: 1 }",
            "{ add: floor, to: 1 }",
        )
        .edit(
            "graphs/climb.yaml",
            "{ add: climbs, by: 1 }",
            "{ add: climbs, emit: strike }",
        )
        .fails(&[
            (
                "graphs/climb.yaml: nodes.ascend.do[0].to: ",
                "'add' takes no 'to'",
            ),
            (
                "graphs/climb.yaml: nodes.ascend.do[0]: ",
                "missing field 'by'",
            ),
            ("graphs/climb.yaml: nodes.win.do[0]: ", "exactly one of"),
        ]);
}

#[test]
fn choice_nodes_must_be_covered() {
    Tower::new()
        .edit(
            "policies.yaml",
            "shop.buy: { pick: \"item.cost\", pass: \"0\" }",
            "shop.by: {}",
        )
        .edit(
            "policies.yaml",
            "train: \"4\" }\n    shop.buy: { pick: \"if",
            "trian: \"4\" }\n    shop.buy: { pick: \"if",
        )
        .fails(&[
            (
                "policies.yaml: big_spender.scores.shop.by: ",
                "not a choice node",
            ),
            (
                "policies.yaml: big_spender.scores: ",
                "no scores for choice node 'shop.buy'",
            ),
            (
                "policies.yaml: combo_seeker.scores.climb.between.trian: ",
                "no option 'trian' (did you mean 'train'?)",
            ),
            (
                "policies.yaml: combo_seeker.scores.climb.between: ",
                "no score for option 'train'",
            ),
        ]);
    Tower::new()
        .set("policies.yaml", "lazy: { type: weighted, scores: {} }\n")
        .fails(&[
            ("policies.yaml: lazy.scores: ", "'climb.between'"),
            ("policies.yaml: lazy.scores: ", "'shop.buy'"),
        ]);
}

#[test]
fn statuses_may_expire_by_formula() {
    let tower = Tower::new()
        .edit("items.yaml", "tags: [speed]", "tags: [speed, lasting]")
        .edit(
            "statuses.yaml",
            "after: 2",
            "after: \"2 + count(owned, 'lasting')\"",
        );
    let loaded = project(&tower);
    let status = &loaded.statuses["focused"];
    let expires = status.expires.as_ref().unwrap();
    assert!(matches!(&expires.after, Value::Formula(f) if f.source.starts_with("2 +")));
    assert!(status.stacking.is_none());
}

#[test]
fn wrong_status_expiry() {
    for after in ["after: 0", "after: 1.5", "after: true"] {
        Tower::new()
            .edit("statuses.yaml", "after: 2", after)
            .fails(&[(
                "statuses.yaml: focused.expires.after: ",
                "whole number of 1 or more",
            )]);
    }
    Tower::new()
        .edit("statuses.yaml", "after: 2", "after: 2, together: true")
        .fails(&[(
            "statuses.yaml: focused.expires.together: ",
            "unknown field 'together'",
        )]);
    Tower::new()
        .edit("statuses.yaml", "event: fight_end", "event: run_end")
        .fails(&[(
            "statuses.yaml: focused.expires.event: ",
            "no event called 'run_end'",
        )]);
}

#[test]
fn modules_are_accepted_in_three_places() {
    let loaded = project(&Tower::with_modules());

    let stacking = loaded.statuses["focused"].stacking.as_ref().unwrap();
    assert_eq!(stacking.module.name, "together");
    let SettingKind::Value(Value::Formula(when)) = &stacking.with["when"].kind else {
        panic!("a string is a formula");
    };
    assert_eq!(when.origin.path, "focused.stacking.with.when");

    let NodeKind::Chance {
        module, outcomes, ..
    } = &loaded.graphs["fight"].nodes["swing"].kind
    else {
        panic!("not a chance node");
    };
    assert_eq!(module.as_ref().unwrap().module.name, "swing_table");
    let size = &module.as_ref().unwrap().with["size"].kind;
    assert!(matches!(size, SettingKind::Value(Value::Number(n)) if *n == 2.0));
    assert!(outcomes.values().all(|outcome| outcome.weight.is_none()));

    let NodeKind::Effect { effects, .. } = &loaded.graphs["climb"].nodes["reward"].kind else {
        panic!("not an effect node");
    };
    assert!(matches!(&effects[1], Effect::Module(call) if call.with.is_empty()));
}

#[test]
fn wrong_modules() {
    Tower::with_modules()
        .edit("graphs/fight.yaml", "miss: { ", "miss: { weight: 1, ")
        .fails(&[(
            "graphs/fight.yaml: nodes.swing.outcomes.miss.weight: ",
            "no 'weight'",
        )]);
    Tower::new()
        .edit(
            "graphs/shop.yaml",
            "    draw:\n",
            "    module: my_draw\n    draw:\n",
        )
        .fails(&[(
            "graphs/shop.yaml: nodes.stock.module: ",
            "cannot be used with 'draw'",
        )]);
    Tower::new()
        .edit(
            "graphs/fight.yaml",
            "    outcomes:\n",
            "    with: {}\n    outcomes:\n",
        )
        .fails(&[(
            "graphs/fight.yaml: nodes.swing.with: ",
            "'with' needs 'module'",
        )]);
    Tower::with_modules()
        .edit(
            "statuses.yaml",
            "module: together,",
            "module: together, when: 1,",
        )
        .edit("graphs/fight.yaml", "module: swing_table", "module: floor")
        .edit(
            "graphs/climb.yaml",
            "{ module: bonus }",
            "{ module: bonus, to: 1 }",
        )
        .fails(&[
            (
                "statuses.yaml: focused.stacking.when: ",
                "unknown field 'when'",
            ),
            (
                "graphs/fight.yaml: nodes.swing.module: ",
                "'floor' is reserved in formulas and cannot name a module",
            ),
            (
                "graphs/climb.yaml: nodes.reward.do[1].to: ",
                "'module' takes no 'to'",
            ),
        ]);
    Tower::with_modules()
        .edit("graphs/fight.yaml", "size: 2", "Size: [2]")
        .fails(&[
            (
                "graphs/fight.yaml: nodes.swing.with.Size: ",
                "not a valid name",
            ),
            (
                "graphs/fight.yaml: nodes.swing.with.Size: ",
                "takes no 'Size' (did you mean 'size'?)",
            ),
            ("graphs/fight.yaml: nodes.swing.module: ", "needs 'size'"),
        ]);
}

#[test]
fn run_end_cannot_be_declared() {
    Tower::new()
        .edit("project.yaml", "fight_end]", "fight_end, run_end]")
        .fails(&[(
            "project.yaml: events[3]: ",
            "built in and cannot be declared",
        )]);
}

#[test]
fn a_badly_named_graph_is_reported_once() {
    Tower::new()
        .edit("graphs/shop.yaml", "id: shop", "id: Shop")
        .edit("graphs/climb.yaml", "graph: shop", "graph: Shop")
        .edit("policies.yaml", "shop.buy", "Shop.buy")
        .edit("policies.yaml", "shop.buy", "Shop.buy")
        .fails(&[("graphs/shop.yaml: id: ", "not a valid name")]);
}

#[test]
fn words_of_formulas_are_reserved() {
    let words = ["item", "and", "or", "not", "true", "false"];
    let functions = ["count", "sum", "tagged", "if", "min", "max", "floor"];
    for word in words {
        let variable = format!("variables:\n  {word}: {{ type: number, start: 0 }}");
        Tower::new()
            .edit("state.yaml", "variables:", &variable)
            .fails(&[(
                &format!("state.yaml: variables.{word}: "),
                "reserved in formulas and cannot name a variable",
            )]);
    }
    // Modules are called like functions, so they cannot share those names either.
    for word in words.into_iter().chain(functions) {
        let module = format!("{{ module: \"{word}\" }}");
        Tower::with_modules()
            .edit("graphs/climb.yaml", "{ module: bonus }", &module)
            .fails(&[(
                "graphs/climb.yaml: nodes.reward.do[1].module: ",
                "cannot name a module",
            )]);
    }
    project(&Tower::new().edit("state.yaml", "offers: {}", "offers: {}\n  count: {}"));
    Tower::new()
        .edit("state.yaml", "offers: {}", "offers: {}\n  item: {}")
        .edit("state.yaml", "tables:", "tables:\n  not: {}")
        .fails(&[
            ("state.yaml: collections.item: ", "cannot name a collection"),
            ("state.yaml: tables.not: ", "cannot name a table"),
        ]);
    // Elsewhere they are ordinary names.
    project(&Tower::new().edit("items.yaml", "whetstone:", "floor:"));
}

#[test]
fn the_tree_words_for_no_item_cannot_name_an_item() {
    for word in ["pass", "nothing"] {
        Tower::new()
            .edit("items.yaml", "whetstone:", &format!("{word}:"))
            .fails(&[(
                &format!("items.yaml: {word}: "),
                &format!("an item cannot be called '{word}'"),
            )]);
    }
    // Other names may use them.
    project(&Tower::new().edit("state.yaml", "offers: {}", "offers: {}\n  pass: {}"));
}

#[test]
fn bad_names_and_numbers() {
    Tower::new()
        .edit("project.yaml", "version: 1", "version: 2")
        .edit("project.yaml", "steps: 1000", "steps: 0")
        .edit("state.yaml", "capacity: 3", "capacity: -1")
        .edit("graphs/shop.yaml", "count: 2", "count: 1.5")
        .edit("graphs/fight.yaml", "weight: 30", "weight: -1")
        .edit("items.yaml", "light_boots:", "Light-Boots:")
        .fails(&[
            ("project.yaml: version: ", "must be 1"),
            ("project.yaml: limits.steps: ", "whole number"),
            ("state.yaml: collections.owned.capacity: ", "whole number"),
            ("graphs/shop.yaml: nodes.stock.draw.count: ", "whole number"),
            (
                "graphs/fight.yaml: nodes.swing.outcomes.miss.weight: ",
                "negative",
            ),
            ("items.yaml: Light-Boots: ", "not a valid name"),
        ]);
    Tower::new()
        .edit("graphs/fight.yaml", "weight: 30", "weight: 0")
        .edit("graphs/fight.yaml", "weight: 50", "weight: 0")
        .edit("graphs/fight.yaml", "weight: \"crit_weight\"", "weight: 0")
        .fails(&[("graphs/fight.yaml: nodes.swing.outcomes: ", "all zero")]);
}

#[test]
fn yaml_1_1_booleans_are_text() {
    Tower::new()
        .edit("state.yaml", "start: false", "start: no")
        .fails(&[(
            "state.yaml: variables.crit.start: ",
            "expected true or false, found text",
        )]);
}

#[test]
fn a_syntax_error_does_not_hide_other_files() {
    let tower = Tower::new()
        .edit("items.yaml", "tags: [blade]", "tags: [blade")
        .edit("graphs/climb.yaml", "next: at_top", "next: at_topp");
    let errors = tower.errors();
    assert_eq!(errors.len(), 2, "{errors:#?}");
    assert!(
        errors[0].starts_with("items.yaml: invalid YAML: "),
        "{errors:#?}"
    );
    assert!(errors[0].contains("(line "), "{errors:#?}");
    assert!(errors[1].starts_with("graphs/climb.yaml: "), "{errors:#?}");
    assert!(tower.load().schemas().is_none());
}

#[test]
fn included_paths_stay_in_the_project() {
    for (path, what) in [
        ("../items.yaml", "leaves the project folder"),
        ("graphs/../../items.yaml", "leaves the project folder"),
        ("/etc/passwd", "must be relative"),
        ("\"C:/items.yaml\"", "must be relative"),
        ("state.yaml", "already part of the project"),
        ("project.yaml", "already part of the project"),
    ] {
        let tower = Tower::new().edit(
            "project.yaml",
            "items: items.yaml",
            &format!("items: {path}"),
        );
        tower.fails(&[("project.yaml: include.items: ", what)]);
    }
    let tower = Tower::new().edit(
        "project.yaml",
        "items: items.yaml",
        "items: ./graphs/../items.yaml",
    );
    assert_eq!(project(&tower).files.items, ["items.yaml"]);
}

#[test]
fn empty_and_odd_files_do_not_panic() {
    // Kinds of file that may be empty.
    project(&Tower::new().set("policies.yaml", ""));
    // Without metrics, those that the signals name are missing.
    Tower::new().set("metrics.yaml", "").fails(&[
        ("project.yaml: signals.progress: ", "no metric called"),
        ("project.yaml: signals.margin: ", "no metric called"),
        ("project.yaml: signals.power: ", "no metric called"),
    ]);
    // Without items, the formulas that read their attributes and tags are wrong.
    Tower::new().set("items.yaml", "").fails(&[
        ("project.yaml: combos: ", "at least two items"),
        ("graphs/shop.yaml: nodes.stock.draw.weight: ", "'rarity'"),
        ("graphs/shop.yaml: nodes.buy.pick.if: ", "'cost'"),
        ("graphs/shop.yaml: nodes.buy.do[0].by: ", "'cost'"),
        (
            "policies.yaml: big_spender.scores.shop.buy.pick: ",
            "'cost'",
        ),
        (
            "policies.yaml: combo_seeker.scores.shop.buy.pick: ",
            "'crit'",
        ),
    ]);
    Tower::new()
        .set("statuses.yaml", "# nothing yet\n")
        .fails(&[(
            "graphs/climb.yaml: nodes.between.options.train.do[0].gain: ",
            "no status called 'focused'",
        )]);
    assert!(!Tower::new().set("state.yaml", "").errors().is_empty());

    let hostile = [
        "",
        "- a\n",
        "just text",
        "[[[[[[[[",
        "a: 1\n---\nb: 2\n",
        "a: .nan\n",
        "a: 999999999999999999999999999999\n",
        "? [1]\n: 2\n",
        "a: &a [*a]\n",
        "id: [1]\nentry: {}\nnodes: { a: 1, b: { type: 2 }, c: { type: chance } }\n",
    ];
    let deep = "[".repeat(100_000);
    let nested = format!("{}{}", "{a: ".repeat(60), "}".repeat(60));
    for text in hostile.into_iter().chain([deep.as_str(), nested.as_str()]) {
        for file in common::FILES {
            assert!(
                !Tower::new().set(file, text).errors().is_empty()
                    || ["items.yaml", "policies.yaml", "metrics.yaml"].contains(&file),
                "{file} accepted {text:.40}"
            );
        }
    }
}

#[test]
fn every_single_line_deletion_is_handled() {
    let tower = Tower::new();
    for (file, text) in &tower.0 {
        for skip in 0..text.lines().count() {
            let kept: Vec<&str> = text
                .lines()
                .enumerate()
                .filter_map(|(i, line)| (i != skip).then_some(line))
                .collect();
            let loaded = tower.clone().set(file, &kept.join("\n")).load();
            loaded.schemas();
        }
    }
}
