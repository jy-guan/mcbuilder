//! The poker of `cards`, against counts, a simpler evaluator and hands written
//! by hand.

use std::num::NonZeroUsize;
use std::thread;

use mcbuilder_example_balatro::cards::{
    Aim, DECK, Kind, best, chips, discards, in_a_row, kept, lowest, nth, play, suited,
};

/// A set of cards written such as `AS 10H 2C KD`.
fn cards(text: &str) -> u64 {
    text.split_whitespace().fold(0, |set, card| {
        let (rank, suit) = card.split_at(card.len() - 1);
        let ranks = [
            "2", "3", "4", "5", "6", "7", "8", "9", "10", "J", "Q", "K", "A",
        ];
        let rank = ranks.iter().position(|&r| r == rank).expect("a rank");
        let suit = "SHCD".find(suit).expect("a suit");
        let card = 1 << (suit * 13 + rank);
        assert_eq!(set & card, 0, "{text}");
        set | card
    })
}

#[test]
fn every_five_card_hand_has_its_kind() {
    let threads = thread::available_parallelism().map_or(1, NonZeroUsize::get);
    let counts = thread::scope(|scope| {
        let parts: Vec<_> = (0..threads)
            .map(|part| {
                scope.spawn(move || {
                    let mut counts = [0u32; 9];
                    for a in (part..52).step_by(threads) {
                        for b in a + 1..52 {
                            for c in b + 1..52 {
                                for d in c + 1..52 {
                                    for e in d + 1..52 {
                                        let held = 1 << a | 1 << b | 1 << c | 1 << d | 1u64 << e;
                                        counts[best(held).unwrap().kind as usize] += 1;
                                    }
                                }
                            }
                        }
                    }
                    counts
                })
            })
            .collect();
        parts.into_iter().fold([0u32; 9], |mut total, part| {
            for (total, count) in total.iter_mut().zip(part.join().unwrap()) {
                *total += count;
            }
            total
        })
    });
    // From high card to straight flush.
    let known = [
        1_302_540, 1_098_240, 123_552, 54_912, 10_200, 5108, 3744, 624, 40,
    ];
    assert_eq!(counts, known);
}

/// Five cards judged the simple way: the kind, the ranks that settle it among
/// hands of its kind, and the chips of the cards that make it.
fn judge(five: &[u32]) -> (Kind, Vec<u32>, u32) {
    let value = |rank: u32| match rank {
        12 => 11,
        9..=11 => 10,
        _ => rank + 2,
    };
    // The ranks as (how many, rank), the largest first.
    let mut groups: Vec<(usize, u32)> = (0..13)
        .filter_map(|rank| {
            let n = five.iter().filter(|&&c| c % 13 == rank).count();
            (n > 0).then_some((n, rank))
        })
        .collect();
    groups.sort_unstable_by(|a, b| b.cmp(a));
    let flush = five.iter().all(|c| c / 13 == five[0] / 13);
    let mut ranks: Vec<u32> = five.iter().map(|c| c % 13).collect();
    ranks.sort_unstable();
    let ace_low = ranks == [0, 1, 2, 3, 12];
    let straight = groups.len() == 5 && (ranks[4] - ranks[0] == 4 || ace_low);
    let top = if ace_low { 3 } else { ranks[4] };
    let kind = match (groups[0].0, groups.get(1).map_or(0, |g| g.0)) {
        _ if straight && flush => Kind::StraightFlush,
        (4, _) => Kind::Four,
        (3, 2) => Kind::FullHouse,
        _ if flush => Kind::Flush,
        _ if straight => Kind::Straight,
        (3, _) => Kind::Three,
        (2, 2) => Kind::TwoPair,
        (2, _) => Kind::Pair,
        _ => Kind::HighCard,
    };
    let used = match kind {
        Kind::HighCard | Kind::Pair | Kind::Three | Kind::Four => 1,
        Kind::TwoPair => 2,
        _ => groups.len(),
    };
    let scoring = &groups[..used];
    let total = scoring.iter().map(|&(n, r)| n as u32 * value(r)).sum();
    let settles = match kind {
        Kind::Straight | Kind::StraightFlush => vec![top],
        _ => scoring.iter().map(|g| g.1).collect(),
    };
    (kind, settles, total)
}

/// Random sets of cards, the same every time.
struct Sets(u64);

impl Sets {
    fn draw(&mut self, size: u32) -> u64 {
        let mut set = 0u64;
        while set.count_ones() < size {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            set |= 1 << (self.0 % 52);
        }
        set
    }
}

#[test]
fn the_best_of_eight_cards_is_the_best_of_their_fives() {
    let mut sets = Sets(0x9E37_79B9_7F4A_7C15);
    let mut seen = [false; 9];
    // Few cards of few suits, so that the rare kinds come up too.
    let narrow = [
        cards("2S 3S 4S 5S 6S 7S AS AH AC AD KS KH KC KD"),
        cards("9H 10H JH QH KH AH 9S 9C 9D"),
    ];
    for n in 0..30_000u64 {
        let held = match n % 10 {
            0 => sets.draw(20) & narrow[(n / 10 % 2) as usize],
            _ => sets.draw(8),
        };
        if held.count_ones() < 5 || held.count_ones() > 10 {
            continue;
        }
        let each: Vec<u32> = (0..52).filter(|&bit| held >> bit & 1 != 0).collect();
        let mut wanted: Option<(Kind, Vec<u32>, u32)> = None;
        for picks in 0u32..1 << each.len() {
            if picks.count_ones() != 5 {
                continue;
            }
            let five: Vec<u32> = (0..each.len())
                .filter(|&i| picks >> i & 1 != 0)
                .map(|i| each[i])
                .collect();
            let found = judge(&five);
            if wanted.as_ref().is_none_or(|best| found > *best) {
                wanted = Some(found);
            }
        }
        let (kind, _, total) = wanted.unwrap();
        let hand = best(held).unwrap();
        assert_eq!((hand.kind, chips(hand.scoring)), (kind, total), "{held:#x}");
        assert_eq!(hand.scoring & !held, 0);
        seen[kind as usize] = true;
    }
    assert_eq!(seen, [true; 9]);
}

#[test]
fn any_number_of_cards_can_be_judged() {
    let mut sets = Sets(1);
    assert_eq!(best(0), None);
    assert_eq!(play(0), None);
    for size in 0..=52 {
        for _ in 0..200 {
            let held = sets.draw(size);
            for aim in [Aim::Kind, Aim::Flush, Aim::Straight] {
                let gone = discards(held, aim);
                assert_eq!(kept(held, aim) & !held, 0);
                assert_eq!(gone & (!held | kept(held, aim)), 0);
                assert!(gone.count_ones() <= 5);
            }
            let Some((hand, filler)) = play(held) else {
                assert_eq!(held, 0);
                continue;
            };
            let played = hand.scoring | filler;
            assert_eq!((hand.scoring & filler, played & !held), (0, 0));
            assert_eq!(played.count_ones(), size.min(5));
            assert!(suited(held) <= 13 && in_a_row(held) <= 5);
        }
    }
    assert_eq!(best(DECK).unwrap().scoring, cards("10S JS QS KS AS"));
}

#[test]
fn the_nth_card_is_counted_from_the_lowest_bit() {
    let mut sets = Sets(7);
    for size in 1..=52 {
        let set = sets.draw(size);
        let found: Vec<u64> = (0..size).map(|k| nth(set, k)).collect();
        assert!(found.windows(2).all(|w| w[0] < w[1]));
        assert_eq!(found.iter().sum::<u64>(), set);
    }
}

#[test]
fn hands_are_played_with_the_lowest_other_cards() {
    use Kind::*;
    // Held, the kind, the cards that score and those played along.
    let cases = [
        ("AS AH KD 9C 7H 4S 3D 2C", Pair, "AS AH", "2C 3D 4S"),
        // The other cards of a high card are filler.
        ("AS 4S 3D", HighCard, "AS", "3D 4S"),
        ("KS 9H 2S 2H 2C 2D", Four, "2S 2H 2C 2D", "9H"),
        ("KS KH 9S 9H 5S 5H 2S 2H", TwoPair, "KS KH 9S 9H", "2H"),
        // Two fours: the higher one, and one card of the other.
        ("9S 9H 9C 9D 3S 3H 3C 3D", Four, "9S 9H 9C 9D", "3D"),
        ("7S 7H 7C 4S 4H 4C KD 2D", FullHouse, "7S 7H 7C 4S 4H", ""),
        // The ace is low, and the earlier of two fives is used.
        ("AS 2H 3C 4D 5H 5S KD KC", Straight, "AS 2H 3C 4D 5S", ""),
        ("AS 2H 3C 4D 5S 6H", Straight, "2H 3C 4D 5S 6H", ""),
        ("JS QS KS AS 2H 3D", HighCard, "AS", "2H 3D JS QS"),
        ("AS KS QS 9S 7S 5S 3S 2S", Flush, "AS KS QS 9S 7S", ""),
        ("2S 3S 4S 5S 7S AH KH QH JH 9H", Flush, "AH KH QH JH 9H", ""),
        (
            "9S 10S JS QS KS AS 2H 3D",
            StraightFlush,
            "10S JS QS KS AS",
            "",
        ),
        (
            "AD 2D 3D 4D 5D KD 9S 9H",
            StraightFlush,
            "AD 2D 3D 4D 5D",
            "",
        ),
        ("5H", HighCard, "5H", ""),
    ];
    for (held, kind, scoring, filler) in cases {
        let (hand, others) = play(cards(held)).unwrap();
        assert_eq!(hand.kind, kind, "{held}");
        assert_eq!(hand.scoring, cards(scoring), "{held}");
        assert_eq!(others, cards(filler), "{held}");
    }
    let flags = |held| {
        let hand = best(cards(held)).unwrap();
        (hand.has_pair, hand.has_straight, hand.has_flush)
    };
    assert_eq!(flags("7S 7H 7C 4S 4H"), (true, false, false));
    assert_eq!(flags("2S 3S 4S 5S 6S"), (false, true, true));
    assert_eq!(flags("2S 4S 6S 8S 10S"), (false, false, true));
    assert_eq!(lowest(cards("2S 2D 3S"), 1), cards("2D"));
}

#[test]
fn each_aim_keeps_what_serves_it() {
    use Aim::{Flush, Straight};
    // Held, the aim and the cards discarded.
    let cases = [
        // The five lowest that are not kept.
        ("AS AH 2C 3D 5S 7H 9C JD", Aim::Kind, "2C 3D 5S 7H 9C"),
        // Without a group, only the highest card stays.
        ("KD 9S 7H 3C", Aim::Kind, "9S 7H 3C"),
        ("KS KH 9S 9H 5S 5H 2S 2H", Aim::Kind, "5S 5H 2S 2H"),
        // A four is kept alone.
        ("9S 9H 9C 9D 3S 3H 3C 3D", Aim::Kind, "3S 3H 3C 3D"),
        ("2S 2H 2C 2D AS AH", Aim::Kind, "AS AH"),
        ("8S 8H 8C 4S 4H 4C AS AH", Aim::Kind, "AS AH"),
        // The three, then the higher pair.
        ("2S 2H 5S 5H 5C KS KH 3D", Aim::Kind, "2S 2H 3D"),
        ("AS KS QS 9S 7S 5S 3S 2S", Flush, "5S 3S 2S"),
        // Equal counts: more chips, then the earlier suit.
        ("2S 3S 4S 5S AH KH QH JH", Flush, "2S 3S 4S 5S"),
        ("AS 5S AH 5H", Flush, "AH 5H"),
        // The ace is low.
        ("AS 2H 3C 4D KH KD 9S 9C", Straight, "9S 9C KH KD"),
        // Equal windows: the highest.
        ("2S 3S 9H 10H", Straight, "2S 3S"),
        // One card of each rank, in the earliest suit.
        ("5D 5S 6H", Straight, "5D"),
    ];
    for (held, aim, gone) in cases {
        assert_eq!(discards(cards(held), aim), cards(gone), "{held} {aim:?}");
    }
    assert_eq!(suited(cards("2S 3S 4S 5H")), 3);
    assert_eq!(in_a_row(cards("AS 2H 2S 3C 9D")), 3);
    assert_eq!(in_a_row(0), 0);
}
