//! The poker modules, run by the engine.

use std::num::{NonZeroU64, NonZeroUsize};

use mcbuilder_engine::project::Scalar;
use mcbuilder_engine::runtime::{Model, Snapshot, What};
use mcbuilder_engine::{Loaded, load};
use mcbuilder_example_balatro::cards::DECK;

#[path = "../../../crates/engine/tests/common/mod.rs"]
mod common;

use crate::common::{number, simulate};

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

fn build(loaded: Loaded) -> Model {
    let registry = mcbuilder_example_balatro::registry();
    Model::new(&loaded.into_project().unwrap(), &registry).unwrap()
}

fn project(edit: impl Fn(&str, String) -> String) -> Model {
    build(load(&mcbuilder_example_balatro::registry(), |file| {
        Ok(edit(file, read(file)))
    }))
}

/// The project with one `run` node that does `effects`, and nothing else.
/// `state` is put over the variables of the same names; an empty line removes
/// one.
fn doing(effects: &str, state: &[(&str, &str)]) -> Model {
    project(|file, text| match file {
        "project.yaml" => without_signals(&text).replace(
            "[graphs/run.yaml, graphs/round.yaml, graphs/shop.yaml]",
            "[graphs/run.yaml]",
        ),
        "graphs/run.yaml" => format!(
            "id: run\nentry: a\nnodes:\n  a: {{ type: effect, do: [{effects}], next: z }}\n  \
             z: {{ type: end }}\n"
        ),
        "policies.yaml" => "random: { type: random }\n".to_string(),
        "state.yaml" => state.iter().fold(text, |text, (name, line)| {
            let start = format!("  {name}: ");
            let old = text.lines().find(|l| l.starts_with(&start)).unwrap();
            text.replacen(&format!("{old}\n"), line, 1)
        }),
        _ => text,
    })
}

const SHUFFLE: &str = "{ module: poker_shuffle }";
const DEAL: &str = "{ module: poker_deal, with: { size: hand_size } }";
const PLAY: &str = "{ module: poker_play }";

fn ways(n: u64, k: u64) -> f64 {
    (0..k).fold(1.0, |ways, i| ways * (n - i) as f64 / (i + 1) as f64)
}

#[test]
fn a_first_deal_has_a_flush_as_often_as_counted() {
    // Only one suit can have 5 of 8 cards.
    let chance: f64 = (5..=8)
        .map(|k| 4.0 * ways(13, k) * ways(39, 8 - k))
        .sum::<f64>()
        / ways(52, 8);
    assert!((chance - 0.0696).abs() < 0.00005, "{chance}");

    let model = doing(&format!("{SHUFFLE}, {DEAL}"), &[]);
    let runs = 200_000;
    let flushes = simulate(
        &model,
        None,
        1,
        runs,
        NonZeroUsize::new(8).unwrap(),
        || 0u64,
        |count, snapshot| {
            *count += u64::from(number(&model, snapshot.state(), "suited") >= 5.0);
        },
        |count, part| *count += part,
    )
    .unwrap();
    let error = (chance * (1.0 - chance) / runs as f64).sqrt();
    assert!((flushes as f64 / runs as f64 - chance).abs() <= 4.0 * error);
}

fn set(model: &Model, snapshot: &Snapshot, name: &str) -> u64 {
    number(model, snapshot.state(), name) as u64
}

#[test]
fn a_round_never_shows_a_card_twice() {
    let model = project(|_, text| text);
    let (mut rounds, mut plays, mut digs) = (0, 0, 0);
    for policy in model.policies() {
        for n in 0..200 {
            let mut run = model.start(model.policy(policy), 1, n);
            // The cards that have left the hand this round.
            let (mut used, mut held, mut deck) = (0, 0, 0);
            let (mut shuffled, mut discards) = (false, 0.0);
            while run.step().unwrap() {
                let now = set(&model, run.snapshot(), "held");
                let left = set(&model, run.snapshot(), "deck");
                if left == DECK && now == 0 {
                    (used, held, deck, shuffled) = (0, 0, DECK, true);
                    discards = number(&model, run.snapshot().state(), "discards_left");
                    rounds += 1;
                    continue;
                }
                if !shuffled {
                    continue;
                }
                let (gone, new) = (held & !now, now & !held);
                assert_eq!(new & !deck, 0, "a card from outside the deck");
                assert_eq!(left, deck & !new);
                assert!(gone == 0 || new == 0);
                assert!(gone.count_ones() <= 5);
                used |= gone;
                assert_eq!((now & left, used & (now | left)), (0, 0));
                assert_eq!(used | now | left, DECK);
                if new != 0 {
                    assert_eq!(now.count_ones(), 8.min((now | deck).count_ones()));
                }
                let discards_left = number(&model, run.snapshot().state(), "discards_left");
                match gone {
                    0 => {}
                    _ if discards_left < discards => digs += 1,
                    _ => plays += 1,
                }
                discards = discards_left;
                (held, deck) = (now, left);
            }
        }
    }
    assert!(rounds > 1000 && plays > 1000 && digs > 100);
}

#[test]
fn a_pair_of_aces_scores_64() {
    // A♠ A♥ 9♥ 7♠ 4♦ 2♣.
    let held: u64 = [12, 25, 20, 5, 41, 26].iter().map(|bit| 1u64 << bit).sum();
    let model = project(|file, text| match file {
        // The round from the node that plays the hand.
        "graphs/round.yaml" => {
            let from = text.find("  shuffle:\n").unwrap();
            let to = text.find("  play_hand:\n").unwrap();
            format!("{}{}", &text[..from], &text[to..])
                .replace("entry: shuffle", "entry: play_hand")
                .replace("else: deal", "else: lost")
        }
        "graphs/run.yaml" => format!(
            "id: run\nentry: a\nnodes:\n  a: {{ type: effect, do: [{{ set: held, to: {held} }}, \
             {{ set: hands_left, to: 1 }}, {{ set: target, to: 1000 }}], next: b }}\n  \
             b: {{ type: call, graph: round, next: {{ beaten: z, lost: z }} }}\n  \
             z: {{ type: end }}\n"
        ),
        "project.yaml" => without_signals(&text).replace(", graphs/shop.yaml", ""),
        "policies.yaml" => "random: { type: random }\n".to_string(),
        _ => text,
    });
    let trace = model.trace(None, 1, 0, NonZeroU64::MIN);
    assert_eq!(trace.error, None);
    let entries = || trace.steps.iter().flat_map(|step| &step.events);
    let notes: Vec<&str> = entries()
        .filter_map(|entry| match &entry.what {
            What::Note { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(notes, ["played pair A♠ A♥, with 2♣ 4♦ 7♠"]);
    let mut run = model.start(None, 1, 0);
    run.finish().unwrap();
    let state = run.snapshot().state();
    assert_eq!(number(&model, state, "score"), 64.0);
    assert_eq!(number(&model, state, "held"), f64::from(1u32 << 20));
}

#[test]
fn deals_and_discards_say_what_they_did() {
    let discard = "{ module: poker_discard, with: { aim: \"'kind'\" } }";
    let model = doing(
        &format!("{SHUFFLE}, {DEAL}, {discard}, {DEAL}, {DEAL}"),
        &[],
    );
    let trace = model.trace(None, 1, 0, NonZeroU64::MIN);
    let notes: Vec<String> = trace.steps[0]
        .events
        .iter()
        .filter_map(|entry| match &entry.what {
            What::Note { module, text } => Some(format!("{module}: {text}")),
            _ => None,
        })
        .collect();
    let starts = [
        "poker_deal: dealt ",
        "poker_discard: discarded ",
        "poker_deal: dealt ",
        "poker_deal: dealt nothing; holding ",
    ];
    assert_eq!(notes.len(), starts.len(), "{notes:#?}");
    for (note, start) in notes.iter().zip(starts) {
        assert!(note.starts_with(start), "{note}");
    }
    assert!(notes[1].contains("; kept "));
}

#[track_caller]
fn fails(effects: &str, state: &[(&str, &str)], expected: &str) {
    let model = doing(effects, state);
    let mut run = model.start(None, 1, 0);
    let error = run.finish().expect_err(expected).to_string();
    assert!(error.contains(expected), "{error}");
}

#[test]
fn what_is_wrong_is_reported() {
    let discard = |aim: &str| format!("{{ module: poker_discard, with: {{ aim: \"{aim}\" }} }}");
    let dig = discard("'kind'");
    fails(
        &discard("'pairs'"),
        &[],
        "module 'poker_discard': 'aim' must be",
    );
    for size in ["0", "53", "2.5", "-1"] {
        let deal = format!("{{ module: poker_deal, with: {{ size: {size} }} }}");
        let expected = format!("'size' must be a whole number from 1 to 52, not {size}");
        fails(&format!("{SHUFFLE}, {deal}"), &[], &expected);
    }
    fails(PLAY, &[], "module 'poker_play': there are no cards to play");
    fails(DEAL, &[], "module 'poker_deal': there are no cards to hold");
    for name in ["deck", "held"] {
        for start in ["-1", "0.5", "4503599627370496"] {
            let line = format!("  {name}: {{ type: number, start: {start} }}\n");
            let expected = format!("'{name}' must be a set of cards");
            fails(DEAL, &[(name, &line)], &expected);
        }
        let line = format!("  {name}: {{ type: boolean, start: false }}\n");
        fails(
            DEAL,
            &[(name, &line)],
            &format!("'{name}' must be a number"),
        );
        let expected = format!("no variable called '{name}'");
        fails(DEAL, &[(name, "")], &expected);
    }
    for effect in [PLAY, &dig] {
        let line = "  held: { type: number, start: -3 }\n";
        fails(effect, &[("held", line)], "'held' must be a set of cards");
    }
    // A variable that a module sets.
    fails(&format!("{SHUFFLE}, {DEAL}"), &[("suited", "")], "'suited'");
    // All 52 cards are a set.
    let line = "  held: { type: number, start: 4503599627370495 }\n";
    let model = doing(PLAY, &[("held", line)]);
    let mut run = model.start(None, 1, 0);
    run.finish().unwrap();
    let state = run.snapshot().state();
    assert_eq!(
        model.variable(state, "hand"),
        Some(Scalar::Text("straight_flush".to_string()))
    );
}
