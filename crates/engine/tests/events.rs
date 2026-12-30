//! Events, the items that react to them, and the stacks of statuses.

mod common;

use mcbuilder_engine::module::{Call, Cause, Input, Module, StackView, Use};
use mcbuilder_engine::runtime::Model;
use mcbuilder_engine::{Error, Registry};

use crate::common::{Small, Tower, chain, finish, left, number};

/// Variables `x`, `n`, `log` and `k`, and an active collection `held`.
const STATE: &str = "variables:
  x: { type: number, start: 1 }
  n: { type: number, start: 0 }
  log: { type: number, start: 0 }
  k: { type: number, start: 3 }
  keep: { type: boolean, start: true }
collections:
  held: { active: true }
";

/// Draws every item into `held`, the heaviest `w` first.
const DRAW: &str = "  a: { type: chance, draw: { from: items, count: 9, into: held, weight: \"item.w\" }, next: b }\n";

/// A modifier on `event` that writes `digit` after those in `log`.
fn writes(event: &str, digit: u32) -> String {
    format!("{{ event: {event}, do: [{{ set: log, to: \"log * 10 + {digit}\" }}] }}")
}

/// A status that counts `event` and lasts `after`, with these modifiers.
fn status(name: &str, after: &str, event: &str, modifiers: &str) -> String {
    format!(
        "{name}:\n  expires: {{ after: {after}, event: {event} }}\n  modifiers: [{modifiers}]\n"
    )
}

fn value(model: &Model, name: &str) -> f64 {
    number(model, finish(model, 0, 0).state(), name)
}

fn stacks(model: &Model, status: &str) -> Vec<u32> {
    left(model, finish(model, 0, 0).state(), status)
}

fn fail(model: &Model) -> Error {
    model.start(None, 0, 0).finish().unwrap_err()
}

/// Nodes that run these `do` lists after the items are drawn.
fn after_draw(effects: &[&str]) -> String {
    let rest = chain(effects).replacen("  a:", "  b:", 1);
    format!("{DRAW}{rest}")
}

#[test]
fn reactions_run_in_the_documented_order() {
    // Collections go in declared order, for any order of their fill. Items go in draw order, not
    // that of the file, and stacks go oldest first.
    let state = "variables:
  log: { type: number, start: 0 }
collections:
  early: { active: true }
  unused: {}
  late: { active: true }
";
    let items = format!(
        "one: {{ tags: [late], modifiers: [{}] }}\n\
         two: {{ tags: [early], attrs: {{ w: 1 }}, modifiers: [{}] }}\n\
         three: {{ tags: [early], attrs: {{ w: 1e300 }}, modifiers: [{}, {}] }}\n\
         four: {{ tags: [unused], modifiers: [{}] }}\n",
        writes("tick", 4),
        writes("tick", 3),
        writes("tick", 1),
        writes("tick", 2),
        writes("tick", 9),
    );
    let statuses = status("s", "1", "tick", &writes("tick", 6))
        + &status("t", "1", "tick", &writes("tick", 5));
    let draw = |into: &str, tag: &str, weight: &str, next: &str| {
        format!(
            "type: chance, draw: {{ from: items, count: 2, into: {into}, \
             weight: \"if(tagged(item, '{tag}'), {weight}, 0)\" }}, next: {next}"
        )
    };
    let nodes = format!(
        "  a: {{ {} }}\n  b: {{ {} }}\n  c: {{ {} }}\n  d: {{ type: end, do: [{{ gain: t }}, \
         {{ gain: s }}, {{ gain: t }}, {{ emit: tick }}] }}\n",
        draw("late", "late", "1", "b"),
        draw("early", "early", "item.w", "c"),
        draw("unused", "unused", "1", "d"),
    );
    let model = Small {
        state,
        items: &items,
        statuses: &statuses,
        nodes: &nodes,
        ..Small::default()
    }
    .build();
    assert_eq!(value(&model, "log"), 1234565.0);
}

#[test]
fn a_condition_sees_the_changes_made_before_it() {
    let items = "a:
  attrs: { w: 1 }
  modifiers:
    - { event: tick, do: [{ add: n, by: 1 }] }
    - { event: tick, if: \"n == 1\", do: [{ add: n, by: 10 }] }
    - { event: tick, if: \"n == 1\", do: [{ add: n, by: 100 }] }
";
    let model = Small {
        state: STATE,
        items,
        nodes: &after_draw(&["{ emit: tick }"]),
        ..Small::default()
    }
    .build();
    assert_eq!(value(&model, "n"), 11.0);
}

#[test]
fn an_item_reads_itself_and_a_conditions_item() {
    let items = "a: { attrs: { w: 1, worth: 7 }, modifiers: [{ event: tick, if: \"item.worth > 5\", \
                 do: [{ add: n, by: \"item.worth\" }] }] }\n";
    let model = Small {
        state: STATE,
        items,
        nodes: &after_draw(&["{ emit: tick }"]),
        ..Small::default()
    }
    .build();
    assert_eq!(value(&model, "n"), 7.0);
}

#[test]
fn gains_overlap_as_the_format_says() {
    // It lasts 3 rounds, with gains in rounds 1 and 2: 1, 2, 2, 1, then none.
    let statuses = status(
        "s",
        "3",
        "round_end",
        "{ event: tick, do: [{ add: n, by: 1 }] }",
    );
    let record = "{ set: n, to: 0 }, { emit: tick }, { set: log, to: \"log * 10 + n\" }, \
                  { emit: round_end }";
    let gained = format!("{{ gain: s }}, {record}");
    let model = Small {
        events: "tick, round_end",
        state: STATE,
        statuses: &statuses,
        nodes: &chain(&[&gained, &gained, record, record, record]),
        ..Small::default()
    }
    .build();
    assert_eq!(value(&model, "log"), 12210.0);
    assert_eq!(stacks(&model, "s"), Vec::<u32>::new());
}

#[test]
fn each_stack_runs_the_modifiers_once() {
    let statuses = status(
        "s",
        "2",
        "tick",
        "{ event: tick, do: [{ set: x, to: \"x * 2\" }] }",
    );
    let model = Small {
        state: STATE,
        statuses: &statuses,
        nodes: &chain(&["{ gain: s }, { gain: s }, { emit: tick }"]),
        ..Small::default()
    }
    .build();
    assert_eq!(value(&model, "x"), 4.0);
    assert_eq!(stacks(&model, "s"), [1, 1]);
}

#[test]
fn a_stack_gained_during_an_event_neither_reacts_nor_counts() {
    let items = "a: { attrs: { w: 1 }, modifiers: [{ event: tick, do: [{ gain: s }] }] }\n";
    let statuses = status("s", "1", "tick", "{ event: tick, do: [{ add: n, by: 1 }] }");
    let build = |effects: &[&str]| {
        Small {
            state: STATE,
            items,
            statuses: &statuses,
            nodes: &after_draw(effects),
            ..Small::default()
        }
        .build()
    };
    let once = build(&["{ emit: tick }"]);
    assert_eq!((value(&once, "n"), stacks(&once, "s")), (0.0, vec![1]));
    // The first stack reacts to the next event, its last, and ends.
    let twice = build(&["{ emit: tick }, { emit: tick }"]);
    assert_eq!((value(&twice, "n"), stacks(&twice, "s")), (1.0, vec![1]));
}

#[test]
fn a_stack_ended_by_a_nested_event_no_longer_reacts() {
    // The first modifier raises `inner`, which ends the stack, so its second
    // modifier does not run for `tick`.
    let statuses = status(
        "s",
        "1",
        "inner",
        "{ event: tick, do: [{ emit: inner }] }, { event: tick, do: [{ add: n, by: 1 }] }",
    );
    let model = Small {
        events: "tick, inner",
        state: STATE,
        statuses: &statuses,
        nodes: &chain(&["{ gain: s }, { gain: s }, { emit: tick }"]),
        ..Small::default()
    }
    .build();
    assert_eq!(value(&model, "n"), 0.0);
    assert_eq!(stacks(&model, "s"), Vec::<u32>::new());

    // Items react first, so here it ends before any status reacts.
    let items = "a: { attrs: { w: 1 }, modifiers: [{ event: tick, do: [{ emit: inner }] }] }\n";
    let statuses = status(
        "s",
        "1",
        "inner",
        "{ event: tick, do: [{ add: n, by: 1 }] }",
    );
    let model = Small {
        events: "tick, inner",
        state: STATE,
        items,
        statuses: &statuses,
        nodes: &after_draw(&["{ gain: s }, { emit: tick }"]),
        ..Small::default()
    }
    .build();
    assert_eq!(value(&model, "n"), 0.0);
}

/// `tick` raises itself until `n` is `times`, with this depth limit.
fn echo(times: u32, limit: u32) -> Model {
    let items = format!(
        "a:\n  attrs: {{ w: 1 }}\n  modifiers:\n    - event: tick\n      if: \"n < {times}\"\n      \
         do: [{{ add: n, by: 1 }}, {{ emit: tick }}]\n"
    );
    Small {
        limits: &format!("event_depth: {limit}"),
        state: STATE,
        items: &items,
        nodes: &after_draw(&["{ emit: tick }"]),
        ..Small::default()
    }
    .build()
}

#[test]
fn events_nest_only_to_the_limit() {
    // The node's event is 1 deep, so 4 more reach 5.
    assert_eq!(value(&echo(4, 5), "n"), 4.0);
    let error = fail(&echo(5, 5));
    assert_eq!(error.message, "events are nested more than 5 deep");
    assert_eq!(
        (error.file.as_str(), error.path.as_str()),
        ("items.yaml", "a.modifiers[0].do[1].emit")
    );
    assert!(error.line.is_some());
    // The deepest a project may ask for fits on a thread's stack.
    assert_eq!(value(&echo(99, 100), "n"), 99.0);
    Tower::new()
        .edit("project.yaml", "event_depth: 10", "event_depth: 101")
        .fails(&[(
            "project.yaml: limits.event_depth: ",
            "cannot be more than 100",
        )]);
}

#[test]
fn the_length_of_a_stack_is_fixed_when_it_is_gained() {
    let statuses = status("s", "\"k\"", "tick", "");
    let model = Small {
        state: STATE,
        statuses: &statuses,
        nodes: &chain(&["{ gain: s }, { set: k, to: 1 }, { gain: s }, { set: k, to: 9 }"]),
        ..Small::default()
    }
    .build();
    assert_eq!(stacks(&model, "s"), [3, 1]);

    for after in ["0", "2.5", "-1", "5000000000"] {
        let statuses = status("s", &format!("\"{after}\""), "tick", "");
        let model = Small {
            statuses: &statuses,
            nodes: &chain(&["{ gain: s }"]),
            ..Small::default()
        }
        .build();
        let error = fail(&model);
        assert!(
            error
                .message
                .starts_with("a stack must last a whole number"),
            "{after}: {error}"
        );
        assert!(error.message.ends_with(after), "{error}");
        assert_eq!(error.path, "s.expires.after");
    }
}

/// Stacks that last `k`, with the stacking module `module`, and these `do` lists.
fn stacking(registry: &Registry, module: &str, effects: &[&str]) -> Model {
    let statuses = format!(
        "s:\n  expires: {{ after: \"k\", event: tick }}\n  stacking: {module}\n  modifiers:\n    \
         - {{ event: tick, do: [{{ add: n, by: 1 }}] }}\n"
    );
    Small {
        state: STATE,
        statuses: &statuses,
        nodes: &chain(effects),
        ..Small::default()
    }
    .build_with(registry)
}

/// Stacks of 1 and 2 events, then `ticks` events: what is left.
fn together(when: &str, ticks: usize) -> Vec<u32> {
    let module = format!("{{ module: together{when} }}");
    let mut effects = vec!["{ set: k, to: 1 }, { gain: s }, { set: k, to: 2 }, { gain: s }"];
    effects.extend(vec!["{ emit: tick }"; ticks]);
    stacks(&stacking(&Registry::default(), &module, &effects), "s")
}

#[test]
fn together_keeps_run_out_stacks_until_all_have_run_out() {
    for when in ["", ", with: { when: true }", ", with: { when: \"keep\" }"] {
        assert_eq!(together(when, 1), [0, 1], "{when}");
        assert_eq!(together(when, 2), Vec::<u32>::new(), "{when}");
    }
    assert_eq!(together(", with: { when: false }", 1), [1]);

    // Once `when` is false, run-out stacks end at the next count or gain.
    let module = "{ module: together, with: { when: \"keep\" } }";
    let start = "{ set: k, to: 1 }, { gain: s }, { set: k, to: 5 }, { gain: s }, { emit: tick }";
    let held = |effects: &[&str]| {
        let model = stacking(&Registry::default(), module, effects);
        (value(&model, "n"), stacks(&model, "s"))
    };
    // A run-out stack stays active.
    assert_eq!(held(&[start, "{ emit: tick }"]), (4.0, vec![0, 3]));
    let off = "{ set: keep, to: false }";
    assert_eq!(held(&[start, off]), (2.0, vec![0, 4]));
    assert_eq!(held(&[start, off, "{ emit: tick }"]), (4.0, vec![3]));
    assert_eq!(held(&[start, off, "{ gain: s }"]), (2.0, vec![4, 5]));
}

/// A gain gives every stack the length of the new one.
struct Refresh;

impl Module for Refresh {
    fn inputs(&self) -> Vec<Input> {
        Vec::new()
    }

    fn uses(&self) -> Vec<Use> {
        vec![Use::Stacking]
    }

    fn stack(&self, _: &Call, cause: Cause, stacks: &mut [StackView]) -> Result<(), String> {
        if cause == Cause::Gain {
            let new = stacks.last().ok_or("no stack")?.left;
            stacks.iter_mut().for_each(|stack| stack.left = new);
        }
        stacks.iter_mut().for_each(|s| s.ended = s.left == 0);
        Ok(())
    }
}

/// At most three stacks: the oldest ends.
struct Three;

impl Module for Three {
    fn inputs(&self) -> Vec<Input> {
        Vec::new()
    }

    fn uses(&self) -> Vec<Use> {
        vec![Use::Stacking]
    }

    fn stack(&self, _: &Call, _: Cause, stacks: &mut [StackView]) -> Result<(), String> {
        let extra = stacks.len().saturating_sub(3);
        for (index, stack) in stacks.iter_mut().enumerate() {
            stack.ended = index < extra || stack.left == 0;
        }
        Ok(())
    }
}

#[test]
fn a_project_can_decide_how_stacks_end() {
    let mut registry = Registry::default();
    registry.register_module("refresh", Refresh);
    registry.register_module("three", Three);

    let effects = ["{ gain: s }, { emit: tick }, { gain: s }, { emit: tick }"];
    let model = stacking(&registry, "{ module: refresh }", &effects);
    assert_eq!(stacks(&model, "s"), [2, 2]);

    let four = "{ set: k, to: 4 }, { gain: s }, { set: k, to: 5 }, { gain: s }, \
                { set: k, to: 6 }, { gain: s }, { set: k, to: 7 }, { gain: s }, { emit: tick }";
    let model = stacking(&registry, "{ module: three }", &[four]);
    assert_eq!(
        (value(&model, "n"), stacks(&model, "s")),
        (3.0, vec![4, 5, 6])
    );
}

#[test]
fn items_change_how_a_status_stacks() {
    // The example in the format.
    let statuses = "focused:
  expires: { after: \"2 + count(owned, 'lasting')\", event: fight_end }
  stacking: { module: together, with: { when: \"count(owned, 'steady') > 0\" } }
  modifiers: []
";
    let items = "anchor: { tags: [steady] }\nhourglass: { tags: [lasting] }\n";
    let held = |tag: &str| {
        // Draws the items with the tag, then gains in two fights in a row and waits for the first
        // stack to run out.
        let gain = "{ gain: focused }, { emit: fight_end }";
        let rest = if tag == "lasting" {
            chain(&[gain, gain, "{ emit: fight_end }"])
        } else {
            chain(&[gain, gain])
        };
        let weight = match tag {
            "none" => "1 - 1".to_string(),
            tag => format!("if(tagged(item, '{tag}'), 1, 0)"),
        };
        let nodes = format!(
            "  a: {{ type: chance, draw: {{ from: items, count: 2, into: owned, \
             weight: \"{weight}\" }}, next: b }}\n{}",
            rest.replacen("  a:", "  b:", 1)
        );
        let model = Small {
            events: "fight_end",
            state: "variables: {}\ncollections:\n  owned: { active: true }\n",
            items,
            statuses,
            nodes: &nodes,
            ..Small::default()
        }
        .build();
        stacks(&model, "focused")
    };
    assert_eq!(held("none"), [1]);
    assert_eq!(held("steady"), [0, 1]);
    // Each `lasting` item adds a fight.
    assert_eq!(held("lasting"), [1]);
}
