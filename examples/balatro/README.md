# Balatro, simplified

**Unofficial: not affiliated with or endorsed by the makers of Balatro.** This is a simplified model
to test mcbuilder, not a clone. It uses facts and rules only, described in our own words.

```sh
cargo run --release -p mcbuilder-example-balatro -- run examples/balatro

# What each play and each thing in the shop is worth.
cargo run --release -p mcbuilder-example-balatro -- options examples/balatro

# Which pairs of jokers are worth more together than each alone.
cargo run --release -p mcbuilder-example-balatro -- combos examples/balatro
```

## What the model includes

- Eight antes of three blinds, with rewards, money for unused hands, and interest.
- A two-slot shop with rerolls, five joker slots and planet upgrades.
- A sale of a joker to make room for one on offer. It pays half its cost, rounded down, and at least
  $1. The shop can offer a sold joker again, as a fresh copy.
- A new order of the jokers: you can move the multipliers to the end, and they keep their order.
  This is possible after a purchase of a joker that is not a multiplier, while you hold one. Jokers
  score from left to right.
- 16 jokers and all nine planets.
- Real deals from one 52-card deck each round, with hands and discards.

## How the model plays the cards

The poker is a Rust module in `src/`, so the standard `mcb` cannot load this project. A
round starts with 8 cards. At each turn the policy either plays or discards:

- **Play** the highest kind of hand that you hold. Only the cards that make the hand score. If they
  are fewer than five, the lowest other cards go with them, to draw new ones.
- **Dig for a kind** keeps the largest group of equal ranks and the second one, if there is one. It
  keeps a four alone. Without a pair it keeps the highest card.
- **Dig for a flush** keeps the five highest cards of the suit held most.
- **Dig for a straight** keeps one card of each rank in the run of five ranks held most.

A discard throws away the lowest cards that are not kept, up to five. Cards played or
discarded stay out until the round ends.

The win rate is close to zero, even for `informed` and even from the best start. It reflects the
policies and the parts that the model leaves out, so it says little about the real game. The
project's plan, under "A better player", says why.

## The `informed` policy

The other weighted policies never sell and keep the order in which they bought. `informed` plays like
someone who has learnt from the tool:

- It buys jokers by their `worth`, a number on each joker in `items.yaml`. It is this player's
  opinion of the joker, not a rule of the game. No other part of the model reads it. You measure the
  values with `mcb options`, and measure them again after the policy changes.
- With every slot full, it sells its weakest joker for one on offer that is worth at least 3 more.
  The money must then cover the most expensive thing on offer.
- It moves the multipliers to the end.
- It buys the planets of its main hand, and every planet once it holds Constellation.
- It digs for pairs if it holds more pair jokers and planets than flush ones, otherwise for flushes.

## What the model leaves out

- Tarots, spectrals, vouchers, packs, tags, editions and seals. A shop slot can hold a tarot, but
  you cannot buy it. Boss effects other than the score requirement.
- A sale of a joker only for the money. You can sell only in the shop. Every joker slot must be
  full, and a joker must be on offer.
- A free order of the jokers. The only choice is to move the multipliers to the end, right after a
  purchase.
- The choice of deck and stake. It assumes the Red Deck, White Stake and everything unlocked.
- A choice of single cards. The player always plays the highest kind of hand that they hold, even if
  the jokers favour another.
- The 16 jokers stand in for all 150. So you see each one far more often than in the real game.
- The run ends after the win against the boss of ante 8. So the $8 reward of that blind never comes.

## Facts and sources

"INFERRED" marks a rule we worked out from what a page says.

| Fact | Value | Source |
| --- | --- | --- |
| Antes, and their base scores | 8: 300, 800, 2,000, 5,000, 11,000, 20,000, 35,000, 50,000 | <https://balatrowiki.org/w/Blinds_and_Antes> |
| Small, big and boss multipliers | 1, 1.5, 2 | <https://balatrowiki.org/w/Blinds_and_Antes> |
| Blind rewards | $3, $4, $5 | <https://balatrowiki.org/w/Money> |
| Money for each unused hand | $1 | <https://balatrowiki.org/w/Money> |
| Interest | $1 per $5 held, at most $5 | <https://balatrowiki.org/w/Money> |
| Start money | $4 | <https://balatrowiki.org/w/Money> |
| Interest is on money held before the cash-out | INFERRED: the money from Golden Joker does not count that round, although the same cash-out pays it | <https://balatrowiki.org/w/Interest> |
| Cards held | 8 | <https://balatrowiki.org/w/Hand_Size> |
| Cards played or discarded at once | Up to 5 | <https://balatrowiki.org/w/Poker_Hands>, <https://balatrowiki.org/w/Discards> |
| Only the cards that make the hand score | Others may go with them | <https://balatrowiki.org/w/Poker_Hands> |
| The higher kind of hand takes precedence | | <https://balatrowiki.org/w/Poker_Hands> |
| An ace is high or low in a straight, never both | | <https://balatrowiki.org/w/Poker_Hands> |
| Which hands contain a pair | | <https://balatrowiki.org/w/Jolly_Joker> |
| A straight flush is a straight and a flush to jokers | INFERRED | |
| Cards used stay out until the round ends | INFERRED | |
| Hands each round | 4 | <https://balatrowiki.org/w/Hands> |
| Discards each round | 3, and 1 more for the Red Deck | <https://balatrowiki.org/w/Discards>, <https://balatrowiki.org/w/Decks> |
| Joker slots | 5 | <https://balatrowiki.org/w/Jokers> |
| Sale of a joker | Half its cost, rounded down, at least $1 | <https://balatrowiki.org/w/The_Shop> ("Calculating sell value") |
| Sales only in the shop, and only with every slot full and a joker on offer | OUR SIMPLIFICATION | |
| Order of jokers | Added mult left of multiplied mult scores more. INFERRED: the player may rearrange them freely | <https://balatrowiki.org/w/Guide:_Activation_Sequence> ("Strategic Card Arrangement") |
| Arrangement only moves the multipliers to the end, after a purchase | OUR SIMPLIFICATION | |
| Joker rarity | 70% common, 25% uncommon, 5% rare | <https://balatrowiki.org/w/Jokers> |
| Joker costs and effects | See `items.yaml` | <https://balatrowiki.org/w/Jokers> |
| Cards in the shop | 2 | <https://balatrowiki.org/w/The_Shop> |
| Weights of joker, tarot and planet | 20, 4, 4 | <https://balatrowiki.org/w/The_Shop> |
| Reroll | $5, then $1 more each time, reset at each shop | <https://balatrowiki.org/w/The_Shop> |
| Planet and tarot price | $3 | <https://balatrowiki.org/w/The_Shop> |
| Owned jokers do not reappear | | <https://balatrowiki.org/w/Showman> |
| No joker or planet twice in one shop | INFERRED from the same page | <https://balatrowiki.org/w/Showman> |
| A rarity with every joker owned leaves the slot empty | OUR SIMPLIFICATION. We found no rule | |
| Rocket counts the boss just beaten | | <https://balatrowiki.org/w/Rocket> |
| The extra interest of To the Moon has the same cap as interest | | <https://balatrowiki.org/w/To_the_Moon> |
| Constellation ignores planets that you used before you bought it | | <https://balatrowiki.org/w/Constellation> |
| Chips and mult of each hand | See `state.yaml` | <https://balatrowiki.org/w/Poker_Hands> |
| Planet levels | See `items.yaml` | <https://balatrowiki.org/w/Planet_Cards> |
| Chips of each card | 2 to 10 their number, J Q K 10, ace 11 | <https://balatrowiki.org/w/Card_Ranks> |
| Score order | Hand, then cards, then jokers from left to right | <https://balatrowiki.org/w/Guide:_Activation_Sequence> |
