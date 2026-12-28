# Balatro, simplified

**Unofficial: not affiliated with or endorsed by the makers of Balatro.** This is a
simplified model for testing mcbuilder, not a clone. It uses facts and rules only,
described in our own words.

```sh
cargo run --release -p mcbuilder-cli -- run examples/balatro
```

## What is modelled

- Eight antes of three blinds, with rewards, money for unused hands, and interest.
- A two-slot shop with rerolls, five joker slots and planet upgrades.
- 16 jokers and all nine planets.

Playing the cards is **not** modelled yet. Each hand is picked at random with invented
weights (see `graphs/round.yaml`), so how often a run wins says nothing about the real game.

## What is left out

- Tarots (a shop slot can hold one, but it cannot be bought), spectrals, vouchers, packs,
  tags, editions, seals, and boss effects beyond the score requirement.
- Selling jokers, and the choice of deck and stake. It assumes the Red Deck, White Stake
  and everything unlocked.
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
