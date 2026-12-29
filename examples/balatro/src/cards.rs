//! Poker with a set of cards as a mask: bit `suit * 13 + rank`, with ranks
//! from 0 for a 2 to 12 for an ace, and suits in the order spades, hearts,
//! clubs, diamonds. Nothing here allocates, except to show cards.

/// All 52 cards.
pub const DECK: u64 = (1 << 52) - 1;

/// The four cards of rank 0.
const RANK0: u64 = 1 | 1 << 13 | 1 << 26 | 1 << 39;
/// The cards of suit 0.
const SUIT0: u64 = 0x1FFF;
const ACE: u32 = 12;

/// The ranks of each straight, from the lowest: A 2 3 4 5 up to 10 J Q K A.
const WINDOWS: [u64; 10] = {
    let mut windows = [0x100F; 10];
    let mut low = 1;
    while low < 10 {
        windows[low] = 0x1F << (low - 1);
        low += 1;
    }
    windows
};

/// The kinds of hand, from the lowest.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    HighCard,
    Pair,
    TwoPair,
    Three,
    Straight,
    Flush,
    FullHouse,
    Four,
    StraightFlush,
}

impl Kind {
    /// Its name in the project.
    pub fn name(self) -> &'static str {
        match self {
            Self::HighCard => "high_card",
            Self::Pair => "pair",
            Self::TwoPair => "two_pair",
            Self::Three => "three",
            Self::Straight => "straight",
            Self::Flush => "flush",
            Self::FullHouse => "full_house",
            Self::Four => "four",
            Self::StraightFlush => "straight_flush",
        }
    }
}

/// A hand as played.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Hand {
    pub kind: Kind,
    /// The cards that make the kind.
    pub scoring: u64,
    pub has_pair: bool,
    pub has_straight: bool,
    pub has_flush: bool,
}

impl Hand {
    fn new(kind: Kind, scoring: u64) -> Self {
        use Kind::*;
        Self {
            kind,
            scoring,
            has_pair: matches!(kind, Pair | TwoPair | Three | FullHouse | Four),
            has_straight: matches!(kind, Straight | StraightFlush),
            has_flush: matches!(kind, Flush | StraightFlush),
        }
    }
}

/// What a discard tries for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Aim {
    Kind,
    Flush,
    Straight,
}

/// The ranks held in a suit, as 13 bits.
fn suit(set: u64, suit: u32) -> u64 {
    set >> (13 * suit) & SUIT0
}

/// The ranks held in any suit.
fn ranks(set: u64) -> u64 {
    suit(set, 0) | suit(set, 1) | suit(set, 2) | suit(set, 3)
}

/// The highest bit of a set that is not empty.
fn top(set: u64) -> u32 {
    63 - set.leading_zeros()
}

/// The `n` cards of a rank in the earliest suits, or all if there are fewer.
fn take(set: u64, rank: u32, n: u32) -> u64 {
    let mut of = set & (RANK0 << rank);
    let mut taken = 0;
    for _ in 0..n {
        let first = of & of.wrapping_neg();
        taken |= first;
        of ^= first;
    }
    taken
}

/// One card of each of these ranks, each in the earliest suit.
fn one_of_each(set: u64, mut ranks: u64) -> u64 {
    let mut taken = 0;
    while ranks != 0 {
        taken |= take(set, ranks.trailing_zeros(), 1);
        ranks &= ranks - 1;
    }
    taken
}

/// The `n` highest of the ranks of one suit.
fn highest(mut ranks: u64, n: u32) -> u64 {
    while ranks.count_ones() > n {
        ranks &= ranks - 1;
    }
    ranks
}

/// The `n` lowest cards: by rank, and among equal ranks the later suit first.
pub fn lowest(set: u64, n: u32) -> u64 {
    let mut left = n;
    let mut present = ranks(set);
    let mut taken = 0;
    while present != 0 && left > 0 {
        let mut of = set & (RANK0 << present.trailing_zeros());
        while of != 0 && left > 0 {
            let last = 1 << top(of);
            taken |= last;
            of ^= last;
            left -= 1;
        }
        present &= present - 1;
    }
    taken
}

/// The highest straight among these ranks, by its place in [`WINDOWS`].
fn straight(ranks: u64) -> Option<usize> {
    // The ace also goes below the 2.
    let low = ranks << 1 | ranks >> ACE & 1;
    let runs = low & low >> 1 & low >> 2 & low >> 3 & low >> 4;
    (runs != 0).then(|| top(runs) as usize)
}

/// The chips of the cards: their number, 10 for J Q K and 11 for an ace.
pub fn chips(mut set: u64) -> u32 {
    const CHIPS: [u8; 13] = [2, 3, 4, 5, 6, 7, 8, 9, 10, 10, 10, 10, 11];
    let mut total = 0;
    while set != 0 {
        total += u32::from(CHIPS[set.trailing_zeros() as usize % 13]);
        set &= set - 1;
    }
    total
}

pub fn aces(set: u64) -> u32 {
    (set & (RANK0 << ACE)).count_ones()
}

/// The highest hand that 1 to 5 of these cards make; `None` without any.
pub fn best(held: u64) -> Option<Hand> {
    if held == 0 {
        return None;
    }
    let [a, b, c, d] = [0, 1, 2, 3].map(|s| suit(held, s));
    // The ranks held at least once, twice, three and four times.
    let any = a | b | c | d;
    let two = a & b | c & d | (a | b) & (c | d);
    let three = a & b & (c | d) | c & d & (a | b);
    let four = a & b & c & d;

    // The highest straight flush, and the flush worth most; the earliest suit
    // wins a tie.
    let mut run: Option<(usize, u64)> = None;
    let mut flush: Option<(u32, u64)> = None;
    for (s, held) in [a, b, c, d].into_iter().enumerate() {
        if held.count_ones() < 5 {
            continue;
        }
        if let Some(window) = straight(held)
            && run.is_none_or(|(best, _)| window > best)
        {
            run = Some((window, WINDOWS[window] << (13 * s)));
        }
        let cards = highest(held, 5) << (13 * s);
        let worth = chips(cards);
        if flush.is_none_or(|(best, _)| worth > best) {
            flush = Some((worth, cards));
        }
    }

    if let Some((_, cards)) = run {
        return Some(Hand::new(Kind::StraightFlush, cards));
    }
    if four != 0 {
        return Some(Hand::new(Kind::Four, RANK0 << top(four)));
    }
    if three != 0 {
        let rank = top(three);
        let others = two & !(1 << rank);
        if others != 0 {
            let cards = take(held, rank, 3) | take(held, top(others), 2);
            return Some(Hand::new(Kind::FullHouse, cards));
        }
    }
    if let Some((_, cards)) = flush {
        return Some(Hand::new(Kind::Flush, cards));
    }
    if let Some(window) = straight(any) {
        let cards = one_of_each(held, WINDOWS[window]);
        return Some(Hand::new(Kind::Straight, cards));
    }
    if three != 0 {
        return Some(Hand::new(Kind::Three, take(held, top(three), 3)));
    }
    if two != 0 {
        let rank = top(two);
        let pair = take(held, rank, 2);
        let others = two & !(1 << rank);
        return Some(match others {
            0 => Hand::new(Kind::Pair, pair),
            _ => Hand::new(Kind::TwoPair, pair | take(held, top(others), 2)),
        });
    }
    Some(Hand::new(Kind::HighCard, take(held, top(any), 1)))
}

/// The best hand, and the lowest other cards played along with it to make five
/// played; they do not score.
pub fn play(held: u64) -> Option<(Hand, u64)> {
    let hand = best(held)?;
    let room = 5 - hand.scoring.count_ones();
    Some((hand, lowest(held & !hand.scoring, room)))
}

/// The cards that a discard with this aim holds on to.
pub fn kept(held: u64, aim: Aim) -> u64 {
    if held == 0 {
        return 0;
    }
    match aim {
        Aim::Kind => {
            // The two largest groups of equal ranks; the higher rank wins a tie.
            let (mut first, mut second) = ((1, 0), (1, 0));
            for rank in (0..13).rev() {
                let group = ((held & (RANK0 << rank)).count_ones(), rank);
                if group.0 > first.0 {
                    (first, second) = (group, first);
                } else if group.0 > second.0 {
                    second = group;
                }
            }
            match (first, second) {
                ((1, _), _) => take(held, top(ranks(held)), 1),
                ((4, rank), _) | ((_, rank), (1, _)) => held & (RANK0 << rank),
                ((_, rank), (_, other)) => held & (RANK0 << rank | RANK0 << other),
            }
        }
        Aim::Flush => {
            // Most cards, then most chips, then the earliest suit.
            let merit = |s: u32| {
                let cards = held & (SUIT0 << (13 * s));
                (cards.count_ones(), chips(cards))
            };
            let mut best = 0;
            for s in 1..4 {
                if merit(s) > merit(best) {
                    best = s;
                }
            }
            highest(suit(held, best), 5) << (13 * best)
        }
        Aim::Straight => {
            let any = ranks(held);
            // The last of equals, which is the highest window.
            let window = WINDOWS
                .iter()
                .max_by_key(|&&window| (any & window).count_ones())
                .expect("there are windows");
            one_of_each(held, any & window)
        }
    }
}

/// What a discard with this aim throws away: the up to 5 lowest cards that it
/// does not keep.
pub fn discards(held: u64, aim: Aim) -> u64 {
    lowest(held & !kept(held, aim), 5)
}

/// The most cards of one suit.
pub fn suited(held: u64) -> u32 {
    let counts = [0, 1, 2, 3].map(|s| suit(held, s).count_ones());
    counts.into_iter().max().unwrap_or_default()
}

/// The most ranks held that fit in one straight, from 0 to 5.
pub fn in_a_row(held: u64) -> u32 {
    let any = ranks(held);
    let counts = WINDOWS.iter().map(|window| (any & window).count_ones());
    counts.max().unwrap_or_default()
}

/// The card at place `k` of a set, counted from 0 and from the lowest bit. The
/// set must have more than `k` cards.
pub fn nth(set: u64, mut k: u32) -> u64 {
    let mut place = 0;
    for width in [32, 16, 8, 4, 2, 1] {
        let below = (set >> place & ((1 << width) - 1)).count_ones();
        if k >= below {
            k -= below;
            place += width;
        }
    }
    1 << place
}

/// A card, such as `K♠`, from its bit.
pub fn name(bit: u32) -> String {
    const RANKS: [&str; 13] = [
        "2", "3", "4", "5", "6", "7", "8", "9", "10", "J", "Q", "K", "A",
    ];
    const SUITS: [char; 4] = ['♠', '♥', '♣', '♦'];
    format!("{}{}", RANKS[bit as usize % 13], SUITS[bit as usize / 13])
}

/// The names of the cards from the highest rank down, earlier suits first.
pub fn high_to_low(set: u64) -> String {
    listed(set, (0..13).rev(), [0, 1, 2, 3])
}

/// The names of the cards in the order of [`lowest`].
pub fn low_to_high(set: u64) -> String {
    listed(set, 0..13, [3, 2, 1, 0])
}

fn listed(set: u64, ranks: impl Iterator<Item = u32>, suits: [u32; 4]) -> String {
    let bits = ranks.flat_map(|rank| suits.map(|suit| suit * 13 + rank));
    let names: Vec<String> = bits.filter(|&bit| set >> bit & 1 != 0).map(name).collect();
    match names.is_empty() {
        true => "nothing".to_string(),
        false => names.join(" "),
    }
}
