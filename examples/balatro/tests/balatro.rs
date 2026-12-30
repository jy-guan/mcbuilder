//! `examples/balatro`: its numbers, against hand calculations.
//!
//! Most tests swap the `run` graph for a short one that hands out chosen items,
//! sets the state and then calls the real graphs.

#[path = "../../../crates/engine/tests/common/mod.rs"]
mod common;

use std::num::{NonZeroU64, NonZeroUsize};

use mcbuilder_engine::runtime::{Model, PolicyId, Snapshot, Value, What};
use mcbuilder_engine::{Loaded, Registry, load};

use crate::common::{held, number, simulate};

const PLANETS: [&str; 9] = [
    "pluto", "mercury", "uranus", "venus", "saturn", "jupiter", "earth", "mars", "neptune",
];
const COMMON: [&str; 9] = [
    "joker",
    "jolly_joker",
    "sly_joker",
    "droll_joker",
    "crafty_joker",
    "scholar",
    "banner",
    "abstract_joker",
    "golden_joker",
];
const UNCOMMON: [&str; 4] = ["to_the_moon", "rocket", "bull", "constellation"];
const RARE: [&str; 3] = ["the_duo", "the_tribe", "the_order"];

fn read(file: &str) -> String {
    let root = env!("CARGO_MANIFEST_DIR");
    std::fs::read_to_string(format!("{root}/{file}"))
        .unwrap()
        .replace("\r\n", "\n")
}

/// `project.yaml` without its metrics and the `signals` that name them, for
/// projects that drop the outcome and state these need.
fn without_signals(text: &str) -> String {
    let text = &text[..text.find("signals:").unwrap()];
    let metrics = "  metrics: metrics.yaml\n";
    assert!(text.contains(metrics));
    text.replace(metrics, "")
}

/// The project with each file passed through `edit`.
fn edited(edit: impl Fn(&str, String) -> String) -> Model {
    build(load(&mcbuilder_example_balatro::registry(), |file| {
        Ok(edit(file, read(file)))
    }))
}

/// The model of a project that uses the example's modules.
fn build(loaded: Loaded) -> Model {
    let registry = mcbuilder_example_balatro::registry();
    Model::new(&loaded.into_project().unwrap(), &registry).unwrap()
}

#[track_caller]
fn replace(text: &str, from: &str, to: &str) -> String {
    assert!(text.contains(from), "no {from:?}");
    text.replacen(from, to, 1)
}

/// Gives each item a tag `is_<name>`, so that a draw can ask for it.
fn named(items: &str) -> String {
    let mut name = "";
    let mut out = String::new();
    for line in items.lines() {
        if !line.starts_with(' ') && line.ends_with(':') {
            name = line.trim_end_matches(':');
        }
        match line.strip_prefix("  tags: [") {
            Some(rest) => out.push_str(&format!("  tags: [is_{name}, {rest}\n")),
            None => out.push_str(&format!("{line}\n")),
        }
    }
    out
}

/// One node of a test's `run` graph.
enum Step<'a> {
    /// Adds an item to a collection.
    Give(&'a str, &'a str),
    Do(&'a str),
    Call(&'a str),
    /// The `cash_out` node of the real `run` graph.
    CashOut,
}

/// The policies without their scores for the round's choice, which the short
/// runs leave out.
fn without_round(policies: &str) -> String {
    let mut inside = false;
    let lines = policies.lines().filter(|line| {
        inside = *line == "    round.act:" || inside && line.starts_with("      ");
        !inside
    });
    lines.map(|line| format!("{line}\n")).collect()
}

/// The policy named `tester` of a [`scripted`] project, and what to change in
/// its items.
struct Tester<'a> {
    /// The score of each item on sale. A pass scores 0.
    buy: &'a str,
    reroll: &'a str,
    /// The score of each joker that the player can sell. A pass scores 0.
    sell: &'a str,
    multipliers_last: bool,
    items: fn(String) -> String,
}

/// Buys whatever it can, and never rerolls, sells or rearranges.
const PLAIN: Tester = Tester {
    buy: "1",
    reroll: "-1",
    sell: "-1",
    multipliers_last: false,
    items: |items| items,
};

/// The project that runs these steps. The shop starts at `room` if `stocked` is false, so that the
/// offers are the ones from the steps. `tester` is the pick score and the reroll score of a policy
/// of that name.
fn scripted(steps: &[Step], stocked: bool, tester: (&str, &str)) -> Model {
    let tester = Tester {
        buy: tester.0,
        reroll: tester.1,
        ..PLAIN
    };
    scripted_as(steps, stocked, &tester)
}

fn scripted_as(steps: &[Step], stocked: bool, tester: &Tester) -> Model {
    let real = read("graphs/run.yaml");
    let from = real.find("  cash_out:\n").unwrap();
    let to = real.find("  visit_shop:\n").unwrap();
    let cash_out = &real[from + "  cash_out:\n".len()..to];

    // The round without the nodes that deal and play cards.
    let round = read("graphs/round.yaml");
    let from = round.find("  shuffle:\n").unwrap();
    let to = round.find("  score_hand:\n").unwrap();
    let round = format!("{}{}", &round[..from], &round[to..]);
    let round = replace(
        &round,
        "id: round\nentry: shuffle",
        "id: score_only\nentry: score_hand",
    );
    let score_only = replace(&round, "else: deal", "else: lost");

    let mut run = "id: run\nentry: n0\nnodes:\n".to_string();
    for (i, step) in steps.iter().enumerate() {
        let next = format!("n{}", i + 1);
        run += &match step {
            Step::Give(name, into) => format!(
                "  n{i}: {{ type: chance, draw: {{ from: items, count: 1, into: {into}, \
                 keep: true, weight: \"if(tagged(item, 'is_{name}'), 1, 0)\" }}, next: {next} }}\n"
            ),
            Step::Do(effects) => {
                format!("  n{i}: {{ type: effect, do: [{effects}], next: {next} }}\n")
            }
            Step::Call(graph) => {
                format!("  n{i}: {{ type: call, graph: {graph}, next: {next} }}\n")
            }
            Step::CashOut => {
                let body = replace(cash_out, "next: visit_shop", &format!("next: {next}"));
                format!("  n{i}:\n{body}")
            }
        };
    }
    run += &format!("  n{}: {{ type: end }}\n", steps.len());

    // Only the graphs that are called are wanted.
    let mut graphs = vec!["graphs/run.yaml", "graphs/shop.yaml"];
    if steps.iter().any(|s| matches!(s, Step::Call("score_only"))) {
        graphs.push("graphs/score_only.yaml");
    }
    let calls_shop = steps.iter().any(|s| matches!(s, Step::Call("shop")));
    let loaded = load(&mcbuilder_example_balatro::registry(), |file| {
        Ok(match file {
            "project.yaml" => replace(
                &without_signals(&read(file)),
                "[graphs/run.yaml, graphs/round.yaml, graphs/shop.yaml]",
                &format!("[{}]", graphs.join(", ")),
            ),
            "items.yaml" => named(&(tester.items)(read(file))),
            "graphs/run.yaml" => run.clone(),
            "graphs/score_only.yaml" => score_only.clone(),
            "graphs/shop.yaml" if calls_shop && !stocked => {
                let text = read(file);
                let from = text.find("  open:\n").unwrap();
                let to = text.find("  kind:\n").unwrap();
                let text = format!("{}{}", &text[..from], &text[to..]);
                replace(&text, "entry: open", "entry: room")
            }
            "policies.yaml" => format!(
                "{}\ntester:\n  type: weighted\n  scores:\n    \
                 shop.buy: {{ pick: \"{}\", pass: \"0\" }}\n    \
                 shop.sell: {{ pick: \"{}\", pass: \"0\" }}\n    \
                 shop.arrange: {{ as_bought: \"{}\", multipliers_last: \"{}\" }}\n    \
                 shop.reroll_or_leave: {{ reroll: \"{}\", leave: \"0\" }}\n",
                without_round(&read(file)),
                tester.buy,
                tester.sell,
                u8::from(!tester.multipliers_last),
                u8::from(tester.multipliers_last),
                tester.reroll
            ),
            _ => read(file),
        })
    });
    build(loaded)
}

#[track_caller]
fn end(model: &Model, policy: Option<PolicyId>, seed: u64, run: u64) -> Snapshot {
    let mut run = model.start(policy, seed, run);
    run.finish().unwrap();
    run.into_snapshot()
}

/// Buys whatever it can and never rerolls.
const BUYER: (&str, &str) = ("1", "-1");

/// The effects that set up one hand of this kind for `score_only`, followed by
/// `setup`.
fn hand_setup(hand: &str, setup: &str) -> String {
    // Chips and aces of cards that make such a hand. There are none for the last three.
    let (card_chips, aces) = match hand {
        "high_card" => (11, 1),
        "pair" => (22, 2),
        "two_pair" => (34, 0),
        "three" => (24, 0),
        "straight" => (51, 1),
        "flush" => (39, 1),
        _ => (0, 0),
    };
    let has_pair = ["pair", "two_pair", "three"].contains(&hand);
    let mut effects = format!(
        "{{ set: hand, to: \"'{hand}'\" }}, {{ set: card_chips, to: {card_chips} }}, \
         {{ set: aces, to: {aces} }}, {{ set: has_pair, to: {has_pair} }}, \
         {{ set: has_straight, to: {} }}, {{ set: has_flush, to: {} }}, \
         {{ set: hands_left, to: 1 }}",
        hand == "straight",
        hand == "flush",
    );
    if !setup.is_empty() {
        effects += &format!(", {setup}");
    }
    effects
}

/// The score of one hand with these items, held in this order. `setup` comes
/// after the hand's cards.
fn score(owned: &[&str], hand: &str, setup: &str) -> f64 {
    let effects = hand_setup(hand, setup);
    let mut steps: Vec<Step> = owned.iter().map(|n| Step::Give(n, "owned")).collect();
    steps.push(Step::Do(&effects));
    steps.push(Step::Call("score_only"));
    let model = scripted(&steps, true, BUYER);
    number(&model, end(&model, None, 1, 0).state(), "score")
}

#[test]
fn every_blind_has_its_target() {
    // Every hand beats every blind.
    let model = edited(|file, text| match file {
        "graphs/round.yaml" => replace(&text, "by: \"floor(chips * mult)\"", "by: 1000000000"),
        _ => text,
    });
    let trace = model.trace(model.policy("random"), 1, 0, NonZeroU64::MIN);
    assert_eq!((trace.error, trace.outcome.as_deref()), (None, Some("win")));
    let targets: Vec<Value> = trace
        .steps
        .iter()
        .flat_map(|step| &step.events)
        .filter_map(|entry| match &entry.what {
            What::Change { variable, to, .. } if variable == "target" => Some(to.clone()),
            _ => None,
        })
        .collect();
    // Small, big (x1.5) and boss (x2) for antes 1 to 8.
    let expected = [
        [300, 450, 600],
        [800, 1200, 1600],
        [2000, 3000, 4000],
        [5000, 7500, 10000],
        [11000, 16500, 22000],
        [20000, 30000, 40000],
        [35000, 52500, 70000],
        [50000, 75000, 100_000],
    ];
    let expected: Vec<Value> = expected
        .as_flattened()
        .iter()
        .map(|&n| Value::Number(f64::from(n)))
        .collect();
    assert_eq!(targets, expected);
}

#[test]
fn each_joker_changes_the_score_of_a_fitting_hand_only() {
    assert_eq!(score(&[], "pair", ""), 64.0); // (10 + 22) x 2
    let cases: [(&str, &str, &str, f64); 24] = [
        ("joker", "pair", "", 192.0),       // 32 x (2 + 4)
        ("jolly_joker", "pair", "", 320.0), // 32 x (2 + 8)
        ("jolly_joker", "flush", "", 296.0),
        ("sly_joker", "pair", "", 164.0), // (32 + 50) x 2
        ("sly_joker", "flush", "", 296.0),
        ("droll_joker", "flush", "", 1036.0), // 74 x (4 + 10)
        ("droll_joker", "pair", "", 64.0),
        ("crafty_joker", "flush", "", 616.0), // (74 + 80) x 4
        ("crafty_joker", "pair", "", 64.0),
        ("scholar", "pair", "", 720.0), // (32 + 2 x 20) x (2 + 2 x 4)
        ("scholar", "two_pair", "", 108.0),
        // (32 + 4 x 30) x 2, with four discards left.
        ("banner", "pair", "{ set: discards_left, to: 4 }", 304.0),
        ("banner", "pair", "{ set: discards_left, to: 0 }", 64.0),
        ("abstract_joker", "pair", "", 160.0), // 32 x (2 + 3)
        ("golden_joker", "pair", "", 64.0),
        ("to_the_moon", "pair", "", 64.0),
        ("rocket", "pair", "", 64.0),
        ("bull", "pair", "{ set: gold, to: 10 }", 104.0), // (32 + 20) x 2
        // floor(32 x 2 x 1.2)
        (
            "constellation",
            "pair",
            // Two planets bought after it.
            "{ set: bought, to: \"'planet'\" }, { emit: bought }, { emit: bought }",
            76.0,
        ),
        ("the_duo", "pair", "", 128.0), // 32 x 4
        ("the_duo", "flush", "", 296.0),
        ("the_tribe", "flush", "", 592.0),    // 74 x 8
        ("the_order", "straight", "", 972.0), // 81 x 12
        ("the_order", "pair", "", 64.0),
    ];
    for (joker, hand, setup, expected) in cases {
        assert_eq!(score(&[joker], hand, setup), expected, "{joker} on {hand}");
    }
    assert_eq!(score(&["the_tribe"], "pair", ""), 64.0);
    // 32 x (2 + 4 + 2 x 3)
    assert_eq!(score(&["joker", "abstract_joker"], "pair", ""), 384.0);
}

#[test]
fn planets_add_a_level_each() {
    for (planet, hand, expected) in [
        ("pluto", "high_card", 52.0),          // (15 + 11) x 2
        ("mercury", "pair", 141.0),            // (25 + 22) x 3
        ("uranus", "two_pair", 222.0),         // (40 + 34) x 3
        ("venus", "three", 370.0),             // (50 + 24) x 5
        ("saturn", "straight", 777.0),         // (60 + 51) x 7
        ("jupiter", "flush", 534.0),           // (50 + 39) x 6
        ("earth", "full_house", 390.0),        // 65 x 6
        ("mars", "four", 900.0),               // 90 x 10
        ("neptune", "straight_flush", 1680.0), // 140 x 12
        ("mercury", "flush", 296.0),
    ] {
        assert_eq!(score(&[planet], hand, ""), expected, "{planet} on {hand}");
    }
    // (10 + 2 x 15 + 22) x (2 + 2)
    assert_eq!(score(&["mercury", "mercury"], "pair", ""), 248.0);
}

#[test]
fn jokers_score_in_the_order_held() {
    // (2 + 4) x 2 = 12 against 2 x 2 + 4 = 8, times 32 chips.
    assert_eq!(score(&["joker", "the_duo"], "pair", ""), 384.0);
    assert_eq!(score(&["the_duo", "joker"], "pair", ""), 256.0);
}

#[test]
fn constellation_grows_with_each_planet_bought_after_it() {
    let model = scripted(
        &[
            Step::Give("mercury", "offers"),
            Step::Do("{ set: gold, to: 3 }"),
            // Bought before Constellation, so it does not count.
            Step::Call("shop"),
            Step::Give("constellation", "offers"),
            Step::Do("{ set: gold, to: 6 }"),
            Step::Call("shop"),
            Step::Give("pluto", "offers"),
            Step::Give("mercury", "offers"),
            Step::Do("{ set: gold, to: 6 }"),
            Step::Call("shop"),
        ],
        false,
        BUYER,
    );
    let end = end(&model, model.policy("tester"), 1, 0);
    let owned = model.counters(end.state(), "owned").unwrap();
    let owned: Vec<Vec<(&str, f64)>> = owned.collect();
    let [("x_mult", mult)] = owned[1][..] else {
        panic!("{owned:?}");
    };
    assert!((mult - 1.2).abs() < 1e-12, "{mult}");
    assert_eq!(
        held(&model, end.state(), "owned"),
        ["mercury", "constellation", "pluto", "mercury"]
    );
}

/// Gold after one cash-out of a small blind, with no hands left.
fn cashed(owned: &[&str], gold: u32) -> f64 {
    let gold = format!("{{ set: gold, to: {gold} }}");
    let mut steps: Vec<Step> = owned.iter().map(|n| Step::Give(n, "owned")).collect();
    steps.extend([Step::Do(&gold), Step::CashOut]);
    let model = scripted(&steps, true, BUYER);
    number(&model, end(&model, None, 1, 0).state(), "gold")
}

#[test]
fn interest_is_on_the_money_held_before_the_cash_out() {
    // $3 for the small blind, and $1 for each $5 held up to $5.
    for (gold, interest) in [(4, 0), (5, 1), (24, 4), (25, 5), (100, 5)] {
        let plain = f64::from(gold + 3 + interest);
        assert_eq!(cashed(&[], gold), plain, "${gold}");
        // To the Moon pays the interest again, and Golden Joker $4 that does
        // not itself earn interest.
        let moon = plain + f64::from(interest);
        assert_eq!(cashed(&["to_the_moon"], gold), moon, "${gold}");
        assert_eq!(cashed(&["golden_joker"], gold), plain + 4.0, "${gold}");
    }
}

#[test]
fn rocket_pays_more_after_each_boss() {
    let small = "{ set: gold, to: 0 }, { set: blind, to: \"'small'\" }";
    let boss = "{ set: gold, to: 0 }, { set: blind, to: \"'boss'\" }";
    // $3 + $1, then $5 + $3, then $5 + $5.
    for (blinds, expected) in [
        (&[small][..], 4.0),
        (&[small, boss], 8.0),
        (&[small, boss, boss], 10.0),
    ] {
        let mut steps = vec![Step::Give("rocket", "owned")];
        for &blind in blinds {
            steps.extend([Step::Do(blind), Step::CashOut]);
        }
        let model = scripted(&steps, true, BUYER);
        let end = end(&model, None, 1, 0);
        assert_eq!(number(&model, end.state(), "gold"), expected, "{blinds:?}");
    }
}

/// `count` of `trials` is within 4 standard errors of `chance`.
#[track_caller]
fn within(count: u64, trials: u64, chance: f64) {
    let share = count as f64 / trials as f64;
    let error = (chance * (1.0 - chance) / trials as f64).sqrt();
    assert!(
        (share - chance).abs() <= 4.0 * error,
        "{share} not {chance}"
    );
}

#[test]
fn shop_slots_have_the_documented_odds() {
    let model = scripted(
        &[Step::Do("{ set: gold, to: 0 }"), Step::Call("shop")],
        true,
        BUYER,
    );
    // Per slot: common, uncommon, rare, tarot, planet.
    let runs = 120_000;
    let counts = simulate(
        &model,
        model.policy("tester"),
        1,
        runs,
        NonZeroUsize::new(8).unwrap(),
        || [[0u64; 5]; 2],
        |counts, snapshot| {
            let offers = held(&model, snapshot.state(), "offers");
            assert_eq!(offers.len(), 2);
            for (slot, name) in counts.iter_mut().zip(offers) {
                let kind = match name {
                    _ if COMMON.contains(&name) => 0,
                    _ if UNCOMMON.contains(&name) => 1,
                    _ if RARE.contains(&name) => 2,
                    "tarot" => 3,
                    _ if PLANETS.contains(&name) => 4,
                    _ => panic!("{name}"),
                };
                slot[kind] += 1;
            }
        },
        |counts, part| {
            for (count, part) in counts.iter_mut().flatten().zip(part.as_flattened()) {
                *count += part;
            }
        },
    )
    .unwrap();
    for slot in counts {
        let jokers = slot[0] + slot[1] + slot[2];
        within(jokers, runs, 20.0 / 28.0);
        within(slot[3], runs, 4.0 / 28.0);
        within(slot[4], runs, 4.0 / 28.0);
        within(slot[0], jokers, 0.70);
        within(slot[1], jokers, 0.25);
        within(slot[2], jokers, 0.05);
    }
}

#[test]
fn a_shop_offers_nothing_owned_and_nothing_twice() {
    // All but one rare and one uncommon, so that slots often run out.
    let owned = ["the_duo", "the_tribe", "rocket", "bull", "to_the_moon"];
    let mut steps: Vec<Step> = owned.iter().map(|n| Step::Give(n, "owned")).collect();
    steps.extend([Step::Do("{ set: gold, to: 0 }"), Step::Call("shop")]);
    let model = scripted(&steps, true, BUYER);
    let mut short = 0;
    for run in 0..3000 {
        let end = end(&model, model.policy("tester"), 1, run);
        let offers = held(&model, end.state(), "offers");
        assert!(offers.iter().all(|o| !owned.contains(o)), "{offers:?}");
        assert!(
            offers.len() < 2 || offers[0] != offers[1] || offers[0] == "tarot",
            "{offers:?}"
        );
        short += usize::from(offers.len() < 2);
    }
    assert!(short > 0);
}

#[test]
fn rerolls_cost_a_dollar_more_each_time_and_reset() {
    // Never buys, and rerolls while it can.
    let model = scripted(
        &[
            Step::Do("{ set: gold, to: 18 }"),
            Step::Call("shop"),
            Step::Do("{ set: gold, to: 5 }"),
            Step::Call("shop"),
        ],
        true,
        ("-1", "1"),
    );
    let trace = model.trace(model.policy("tester"), 1, 0, NonZeroU64::MIN);
    assert_eq!(trace.error, None);
    let gold: Vec<Value> = trace
        .steps
        .iter()
        .flat_map(|step| &step.events)
        .filter_map(|entry| match &entry.what {
            What::Change { variable, to, .. } if variable == "gold" => Some(to.clone()),
            _ => None,
        })
        .collect();
    // 18 - 5 - 6 - 7, then 5 - 5 in the next shop.
    assert_eq!(gold, [18.0, 13.0, 7.0, 0.0, 5.0, 0.0].map(Value::Number));
}

#[test]
fn planets_can_be_bought_with_every_joker_slot_full() {
    let mut steps: Vec<Step> = COMMON[..5].iter().map(|n| Step::Give(n, "owned")).collect();
    steps.extend([
        Step::Give("the_duo", "offers"),
        Step::Give("pluto", "offers"),
        Step::Do("{ set: gold, to: 100 }"),
        Step::Call("shop"),
    ]);
    let model = scripted(&steps, false, BUYER);
    let end = end(&model, model.policy("tester"), 1, 0);
    assert_eq!(held(&model, end.state(), "offers"), ["the_duo"]);
    assert_eq!(held(&model, end.state(), "owned").len(), 6);
}

/// Five jokers that add nothing to a pair, but for `first`.
fn five(first: &'static str) -> [&'static str; 5] {
    let fillers = [
        "golden_joker",
        "to_the_moon",
        "rocket",
        "droll_joker",
        "crafty_joker",
    ];
    let mut owned = [first; 5];
    let others = fillers.iter().filter(|&&name| name != first);
    for (slot, name) in owned[1..].iter_mut().zip(others) {
        *slot = name;
    }
    owned
}

/// Gives these jokers, offers The Tribe, which no sale pays for, takes all the
/// money, and visits the shop once.
fn visit<'a>(owned: &[&'a str]) -> Vec<Step<'a>> {
    let mut steps: Vec<Step> = owned.iter().map(|n| Step::Give(n, "owned")).collect();
    steps.extend([
        Step::Give("the_tribe", "offers"),
        Step::Do("{ set: gold, to: 0 }"),
        Step::Call("shop"),
    ]);
    steps
}

/// Sells the joker named, if it can.
fn seller(sell: &str) -> Tester<'_> {
    Tester { sell, ..PLAIN }
}

#[test]
fn selling_pays_half_the_cost_rounded_down_and_at_least_one_dollar() {
    for (joker, sell, price) in [
        ("joker", "if(tagged(item, 'is_joker'), 1, -1)", 1.0), // $2
        (
            "jolly_joker",
            "if(tagged(item, 'is_jolly_joker'), 1, -1)",
            1.0,
        ), // $3
        ("banner", "if(tagged(item, 'is_banner'), 1, -1)", 2.0), // $5
        ("the_duo", "if(tagged(item, 'is_the_duo'), 1, -1)", 4.0), // $8
    ] {
        let model = scripted_as(&visit(&five(joker)), false, &seller(sell));
        let end = end(&model, model.policy("tester"), 1, 0);
        assert_eq!(number(&model, end.state(), "gold"), price, "{joker}");
        assert_eq!(held(&model, end.state(), "sold"), [joker]);
        let owned = held(&model, end.state(), "owned");
        assert!(owned.len() == 4 && !owned.contains(&joker), "{owned:?}");
    }
    // A joker that costs $1 would fetch half of it, rounded down to nothing.
    let tester = Tester {
        items: |items| replace(&items, "cost: 5, rarity: common", "cost: 1, rarity: common"),
        ..seller("if(tagged(item, 'is_banner'), 1, -1)")
    };
    let model = scripted_as(&visit(&five("banner")), false, &tester);
    let end = end(&model, model.policy("tester"), 1, 0);
    assert_eq!(number(&model, end.state(), "gold"), 1.0);
}

#[test]
fn a_sold_joker_no_longer_counts() {
    let owned = five("abstract_joker");
    let effects = hand_setup("pair", "");
    let mut steps = visit(&owned);
    steps.extend([Step::Do(&effects), Step::Call("score_only")]);
    let sell = "if(tagged(item, 'is_golden_joker'), 1, -1)";
    let model = scripted_as(&steps, false, &seller(sell));
    let end = end(&model, model.policy("tester"), 1, 0);
    // 32 x (2 + 3 x 4), where five jokers would give 32 x (2 + 3 x 5).
    assert_eq!(number(&model, end.state(), "score"), 448.0);
}

#[test]
fn jokers_are_sold_only_with_every_slot_full_and_a_joker_on_offer() {
    for held_at_start in [4, 5] {
        let owned = &five("joker")[..held_at_start];
        let model = scripted_as(&visit(owned), false, &seller("1"));
        let end = end(&model, model.policy("tester"), 1, 0);
        let sold = held(&model, end.state(), "sold").len();
        assert_eq!(sold, held_at_start - 4, "{held_at_start}");
    }
    // With only a planet on offer there is nothing to make room for.
    let mut steps: Vec<Step> = five("joker")
        .iter()
        .map(|n| Step::Give(n, "owned"))
        .collect();
    steps.extend([
        Step::Give("jupiter", "offers"),
        Step::Do("{ set: gold, to: 0 }"),
        Step::Call("shop"),
    ]);
    let model = scripted_as(&steps, false, &seller("1"));
    let end = end(&model, model.policy("tester"), 1, 0);
    assert_eq!(held(&model, end.state(), "sold").len(), 0);
}

#[test]
fn a_sold_joker_can_be_offered_and_bought_afresh() {
    let owned = five("constellation");
    let mut steps: Vec<Step> = owned.iter().map(|n| Step::Give(n, "owned")).collect();
    steps.extend([
        Step::Do(
            "{ set: bought, to: \"'planet'\" }, { emit: bought }, { emit: bought }, \
             { set: gold, to: 0 }",
        ),
        Step::Give("the_tribe", "offers"),
        Step::Call("shop"),
        Step::Give("constellation", "offers"),
        Step::Do("{ set: gold, to: 6 }"),
        Step::Call("shop"),
    ]);
    // Sells only a Constellation that has grown.
    let sell = "if(tagged(item, 'is_constellation') and item.x_mult > 1.1, 1, -1)";
    let model = scripted_as(&steps, false, &seller(sell));
    let end = end(&model, model.policy("tester"), 1, 0);
    let counter = |collection: &str, name: &str| {
        let items = held(&model, end.state(), collection);
        let mut counters = model.counters(end.state(), collection).unwrap();
        let at = items.iter().position(|&item| item == name).unwrap();
        counters.nth(at).unwrap()[0].1
    };
    assert!((counter("sold", "constellation") - 1.2).abs() < 1e-12);
    assert_eq!(counter("owned", "constellation"), 1.0);

    // The shop can roll what has been sold.
    let model = scripted(
        &[
            Step::Give("banner", "sold"),
            Step::Do("{ set: gold, to: 0 }"),
            Step::Call("shop"),
        ],
        true,
        BUYER,
    );
    let offered = (0..500).any(|run| {
        let end = self::end(&model, model.policy("tester"), 1, run);
        held(&model, end.state(), "offers").contains(&"banner")
    });
    assert!(offered);
}

/// The held jokers after a purchase of `buy` with `owned` in hand, and whether the player got the
/// request to arrange the jokers.
fn bought(owned: &[&str], buy: &str, multipliers_last: bool) -> (Vec<String>, bool) {
    let mut steps: Vec<Step> = owned.iter().map(|n| Step::Give(n, "owned")).collect();
    steps.extend([
        Step::Give(buy, "offers"),
        Step::Do("{ set: gold, to: 8 }"),
        Step::Call("shop"),
    ]);
    let tester = Tester {
        multipliers_last,
        ..PLAIN
    };
    let model = scripted_as(&steps, false, &tester);
    let trace = model.trace(model.policy("tester"), 1, 0, NonZeroU64::MIN);
    assert_eq!(trace.error, None);
    let asked = trace.steps.iter().any(|step| step.node == "shop.arrange");
    let end = end(&model, model.policy("tester"), 1, 0);
    let owned = held(&model, end.state(), "owned");
    (owned.into_iter().map(String::from).collect(), asked)
}

#[test]
fn multipliers_can_be_moved_to_the_end_in_their_order() {
    let owned = ["the_duo", "mercury", "constellation", "scholar"];
    let (held, asked) = bought(&owned, "joker", true);
    assert!(asked);
    assert_eq!(
        held,
        ["mercury", "scholar", "joker", "the_duo", "constellation"]
    );
    let (held, asked) = bought(&owned, "joker", false);
    assert!(asked);
    assert_eq!(
        held,
        ["the_duo", "mercury", "constellation", "scholar", "joker"]
    );
    // The order that the player chooses changes what a pair scores.
    for (multipliers_last, expected) in [(false, 256.0), (true, 384.0)] {
        let effects = hand_setup("pair", "");
        let steps = [
            Step::Give("the_duo", "owned"),
            Step::Give("joker", "offers"),
            Step::Do("{ set: gold, to: 2 }"),
            Step::Call("shop"),
            Step::Do(&effects),
            Step::Call("score_only"),
        ];
        let tester = Tester {
            multipliers_last,
            ..PLAIN
        };
        let model = scripted_as(&steps, false, &tester);
        let end = end(&model, model.policy("tester"), 1, 0);
        assert_eq!(number(&model, end.state(), "score"), expected);
    }
}

#[test]
fn arranging_is_offered_only_after_a_joker_that_is_not_a_multiplier() {
    for (owned, buy, expected) in [
        (&["the_duo"][..], "joker", true),
        (&["constellation"], "scholar", true),
        (&["the_duo"], "the_tribe", false),
        (&["the_duo"], "pluto", false),
        (&["joker"], "scholar", false),
        (&[], "joker", false),
    ] {
        let (_, asked) = bought(owned, buy, true);
        assert_eq!(asked, expected, "{buy} with {owned:?}");
    }
}

#[test]
fn every_policy_plays_and_never_holds_more_than_five_jokers() {
    let model = edited(|_, text| text);
    let policies: Vec<&str> = model.policies().collect();
    let all = [
        "random",
        "spender",
        "saver",
        "pair_builder",
        "flush_builder",
        "informed",
    ];
    assert_eq!(policies, all);
    for policy in policies {
        let most = simulate(
            &model,
            model.policy(policy),
            1,
            20_000,
            NonZeroUsize::new(8).unwrap(),
            || 0,
            |most, snapshot| {
                let owned = held(&model, snapshot.state(), "owned");
                let jokers = owned.iter().filter(|n| !PLANETS.contains(n)).count();
                *most = jokers.max(*most);
            },
            |most, part| *most = part.max(*most),
        )
        .unwrap();
        assert_eq!(most, 5, "{policy}");
    }
}

#[test]
fn the_built_in_modules_are_not_enough() {
    let loaded = load(&Registry::default(), |file| Ok(read(file)));
    let errors = loaded.into_project().unwrap_err();
    assert!(errors[0].message.starts_with("no module called 'poker_"));
}

#[test]
fn the_project_passes_its_own_schemas() {
    let registry = mcbuilder_example_balatro::registry();
    let loaded = load(&registry, |file| Ok(read(file)));
    for schema in loaded.schemas().unwrap() {
        let parsed: serde_json::Value = serde_json::from_str(&schema.content).unwrap();
        let validator = jsonschema::draft7::new(&parsed).unwrap();
        for file in &schema.applies_to {
            let options = serde_saphyr::options! { strict_booleans: true };
            let instance: serde_json::Value =
                serde_saphyr::from_str_with_options(&read(file), options).unwrap();
            assert!(validator.is_valid(&instance), "{file}");
        }
    }
}
