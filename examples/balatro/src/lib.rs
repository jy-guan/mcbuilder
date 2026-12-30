//! The poker that the project cannot express in formulas, as four modules of a
//! `do` list. They share the variables `deck`, the cards still in the deck, and
//! `held`, each a set of cards kept as one number (see [`cards`]). `main.rs`
//! runs `mcb` with them.

pub mod cards;

use mcbuilder_engine::Registry;
use mcbuilder_engine::formula::Parameter;
use mcbuilder_engine::module::{Call, EffectCall, Input, Module, Use};
use mcbuilder_engine::project::Scalar;

use crate::cards::{Aim, DECK};

/// A variable that holds a set of cards.
fn set_of_cards(call: &Call, name: &str) -> Result<u64, String> {
    match call.variable(name) {
        Some(Scalar::Number(n)) if n >= 0.0 && n <= DECK as f64 && n.fract() == 0.0 => Ok(n as u64),
        Some(Scalar::Number(n)) => Err(format!(
            "'{name}' must be a set of cards, a whole number from 0 below 2^52, not {n}"
        )),
        Some(_) => Err(format!("'{name}' must be a number variable")),
        None => Err(format!("no variable called '{name}'")),
    }
}

fn set_number(call: &mut EffectCall, name: &str, value: u64) {
    call.set(name, Scalar::Number(value as f64));
}

/// Puts all 52 cards in the deck and none in the hand.
struct Shuffle;

impl Module for Shuffle {
    fn inputs(&self) -> Vec<Input> {
        Vec::new()
    }

    fn uses(&self) -> Vec<Use> {
        vec![Use::Effects]
    }

    fn effects(&self, call: &mut EffectCall) -> Result<(), String> {
        set_number(call, "deck", DECK);
        set_number(call, "held", 0);
        Ok(())
    }
}

/// Deals from the deck until `size` cards are held or the deck is empty, and
/// says what is held.
struct Deal;

impl Module for Deal {
    fn inputs(&self) -> Vec<Input> {
        vec![Input::required("size", Parameter::Number)]
    }

    fn uses(&self) -> Vec<Use> {
        vec![Use::Effects]
    }

    fn effects(&self, call: &mut EffectCall) -> Result<(), String> {
        let size = call.number("size").ok_or("needs 'size'")?;
        if !(1.0..=52.0).contains(&size) || size.fract() != 0.0 {
            return Err(format!(
                "'size' must be a whole number from 1 to 52, not {size}"
            ));
        }
        let mut deck = set_of_cards(call, "deck")?;
        let mut held = set_of_cards(call, "held")?;
        // The cards dealt, in order.
        let mut dealt = [0u8; 52];
        let mut count = 0;
        while held.count_ones() < size as u32 && deck != 0 {
            let k = (call.random() * f64::from(deck.count_ones())) as u32;
            let card = cards::nth(deck, k);
            deck ^= card;
            held |= card;
            dealt[count] = card.trailing_zeros() as u8;
            count += 1;
        }
        let hand = cards::best(held).ok_or("there are no cards to hold")?;
        call.note(|| {
            let names: Vec<String> = dealt[..count]
                .iter()
                .map(|&bit| cards::name(u32::from(bit)))
                .collect();
            let names = match names.is_empty() {
                true => "nothing".to_string(),
                false => names.join(" "),
            };
            format!("dealt {names}; holding {}", cards::high_to_low(held))
        });
        set_number(call, "deck", deck);
        set_number(call, "held", held);
        call.set("hand", Scalar::Text(hand.kind.name().to_string()));
        set_number(call, "suited", cards::suited(held).into());
        set_number(call, "in_a_row", cards::in_a_row(held).into());
        Ok(())
    }
}

/// Discards up to five cards, and keeps those that serve its `aim`.
struct Discard;

impl Module for Discard {
    fn inputs(&self) -> Vec<Input> {
        vec![Input::required("aim", Parameter::Text)]
    }

    fn uses(&self) -> Vec<Use> {
        vec![Use::Effects]
    }

    fn effects(&self, call: &mut EffectCall) -> Result<(), String> {
        let aim = match call.text("aim").ok_or("needs 'aim'")? {
            "kind" => Aim::Kind,
            "flush" => Aim::Flush,
            "straight" => Aim::Straight,
            other => {
                return Err(format!(
                    "'aim' must be 'kind', 'flush' or 'straight', not '{other}'"
                ));
            }
        };
        let held = set_of_cards(call, "held")?;
        let gone = cards::discards(held, aim);
        call.note(|| {
            format!(
                "discarded {}; kept {}",
                cards::high_to_low(gone),
                cards::high_to_low(cards::kept(held, aim))
            )
        });
        set_number(call, "held", held & !gone);
        Ok(())
    }
}

/// Plays the best hand held, and says what was played.
struct Play;

impl Module for Play {
    fn inputs(&self) -> Vec<Input> {
        Vec::new()
    }

    fn uses(&self) -> Vec<Use> {
        vec![Use::Effects]
    }

    fn effects(&self, call: &mut EffectCall) -> Result<(), String> {
        let held = set_of_cards(call, "held")?;
        let (hand, filler) = cards::play(held).ok_or("there are no cards to play")?;
        call.note(|| {
            let mut text = format!(
                "played {} {}",
                hand.kind.name().replace('_', " "),
                cards::high_to_low(hand.scoring)
            );
            if filler != 0 {
                text = format!("{text}, with {}", cards::low_to_high(filler));
            }
            text
        });
        set_number(call, "held", held & !(hand.scoring | filler));
        call.set("hand", Scalar::Text(hand.kind.name().to_string()));
        call.set("has_pair", Scalar::Boolean(hand.has_pair));
        call.set("has_straight", Scalar::Boolean(hand.has_straight));
        call.set("has_flush", Scalar::Boolean(hand.has_flush));
        set_number(call, "card_chips", cards::chips(hand.scoring).into());
        set_number(call, "aces", cards::aces(hand.scoring).into());
        Ok(())
    }
}

/// The built-in modules and the poker ones.
pub fn registry() -> Registry {
    let mut registry = Registry::default();
    registry.register_module("poker_shuffle", Shuffle);
    registry.register_module("poker_deal", Deal);
    registry.register_module("poker_discard", Discard);
    registry.register_module("poker_play", Play);
    registry
}
