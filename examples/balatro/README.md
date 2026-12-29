# Balatro, simplified

**Unofficial: not affiliated with or endorsed by the makers of Balatro.** This is a
simplified model for testing mcbuilder, not a clone. It uses facts and rules only,
described in our own words.

```sh
cargo run --release -p mcbuilder-example-balatro -- run examples/balatro

# What each play and each thing in the shop is worth.
cargo run --release -p mcbuilder-example-balatro -- options examples/balatro

# Which pairs of jokers are worth more together than each alone.
cargo run --release -p mcbuilder-example-balatro -- combos examples/balatro
```

## What is modelled

- Eight antes of three blinds, with rewards, money for unused hands, and interest.
- A two-slot shop with rerolls, five joker slots and planet upgrades.
- 16 jokers and all nine planets.
- Real dealing from one 52-card deck each round, with hands and discards.

## How the cards are played

The poker is a Rust module in `src/`, so the standard `mcb` cannot load this project. A
round starts with 8 cards. At each turn the policy either plays or discards:

- **Play** the highest kind of hand held. Only the cards making it score. If they are fewer
  than five, the lowest other cards are played along, to draw new ones.
- **Dig for a kind** keeps the largest group of equal ranks and the second, if there is
  one. A four is kept alone. Without a pair it keeps the highest card.
- **Dig for a flush** keeps the five highest cards of the suit held most.
- **Dig for a straight** keeps one card of each rank in the run of five ranks held most.

A discard throws away the lowest cards that are not kept, up to five. Cards played or
discarded stay out until the round ends.

The win rate is close to nothing. It reflects simple policies and the parts left out, so it
says little about the real game.

## What is left out

- Tarots (a shop slot can hold one, but it cannot be bought), spectrals, vouchers, packs,
  tags, editions, seals, and boss effects beyond the score requirement.
- Selling jokers, and the choice of deck and stake. It assumes the Red Deck, White Stake
  and everything unlocked.
- Choosing cards singly. The player always plays the highest kind held, even if the jokers
  favour another.
- The 16 jokers stand in for all 150, so each is seen far more often than in the real game.
- The run ends on beating the boss of ante 8, so that blind's $8 reward is never paid.

## Facts and sources

"INFERRED" marks a rule we worked out from what a page says.

| Fact | Value | Source |
|---|---|---|
| Antes, and their base scores | 8: 300, 800, 2,000, 5,000, 11,000, 20,000, 35,000, 50,000 | <https://balatrowiki.org/w/Blinds_and_Antes> |
| Small, big and boss multipliers | 1, 1.5, 2 | <https://balatrowiki.org/w/Blinds_and_Antes> |
| Blind rewards | $3, $4, $5 | <https://balatrowiki.org/w/Money> |
| Money for each unused hand | $1 | <https://balatrowiki.org/w/Money> |
| Interest | $1 per $5 held, at most $5 | <https://balatrowiki.org/w/Money> |
| Starting money | $4 | <https://balatrowiki.org/w/Money> |
| Interest is on money held before the cash-out | INFERRED: Golden Joker's money does not count that round, although it is paid in the same cash-out | <https://balatrowiki.org/w/Interest> |
| Cards held | 8 | <https://balatrowiki.org/w/Hand_Size> |
| Cards played or discarded at once | Up to 5 | <https://balatrowiki.org/w/Poker_Hands>, <https://balatrowiki.org/w/Discards> |
| Only the cards making the hand score | Others may be played along | <https://balatrowiki.org/w/Poker_Hands> |
| The higher kind of hand takes precedence | | <https://balatrowiki.org/w/Poker_Hands> |
| An ace is high or low in a straight, never both | | <https://balatrowiki.org/w/Poker_Hands> |
| Which hands contain a pair | | <https://balatrowiki.org/w/Jolly_Joker> |
| A straight flush is a straight and a flush to jokers | INFERRED | |
| Cards used stay out until the round ends | INFERRED | |
| Hands each round | 4 | <https://balatrowiki.org/w/Hands> |
| Discards each round | 3, and 1 more for the Red Deck | <https://balatrowiki.org/w/Discards>, <https://balatrowiki.org/w/Decks> |
| Joker slots | 5 | <https://balatrowiki.org/w/Jokers> |
| Joker rarity | 70% common, 25% uncommon, 5% rare | <https://balatrowiki.org/w/Jokers> |
| Joker costs and effects | See `items.yaml` | <https://balatrowiki.org/w/Jokers> |
| Cards in the shop | 2 | <https://balatrowiki.org/w/The_Shop> |
| Weights of joker, tarot and planet | 20, 4, 4 | <https://balatrowiki.org/w/The_Shop> |
| Reroll | $5, then $1 more each time, reset at each shop | <https://balatrowiki.org/w/The_Shop> |
| Planet and tarot price | $3 | <https://balatrowiki.org/w/The_Shop> |
| Owned jokers do not reappear | | <https://balatrowiki.org/w/Showman> |
| No joker or planet twice in one shop | INFERRED from the same page | <https://balatrowiki.org/w/Showman> |
| A rarity with every joker owned leaves the slot empty | OUR SIMPLIFICATION; rule not found | |
| Rocket counts the boss just beaten | | <https://balatrowiki.org/w/Rocket> |
| To the Moon's extra interest is capped with interest | | <https://balatrowiki.org/w/To_the_Moon> |
| Constellation ignores planets used before it was bought | | <https://balatrowiki.org/w/Constellation> |
| Chips and mult of each hand | See `state.yaml` | <https://balatrowiki.org/w/Poker_Hands> |
| Planet levels | See `items.yaml` | <https://balatrowiki.org/w/Planet_Cards> |
| Chips of each card | 2 to 10 their number, J Q K 10, ace 11 | <https://balatrowiki.org/w/Card_Ranks> |
| Scoring order | Hand, then cards, then jokers from left to right | <https://balatrowiki.org/w/Guide:_Activation_Sequence> |
