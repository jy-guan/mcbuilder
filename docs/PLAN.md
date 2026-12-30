# mcbuilder plan

mcbuilder is a general tool for modelling games of chance and choice. You author
a small graph of events. The tool simulates it many times, then shows the results
as an explorable probability tree and as aggregate statistics.

Status: **milestones 1 and 2 are done (steps 0 to 15). Milestone 3, the tree view, is
under way: steps 16 and 17 of 16 to 20 are done.**

## Principles

1. **The engine knows no game, but runs any game's logic.** Rules live in the
   project, as config or as custom Rust modules. If an example needs a special case in
   the engine itself, the design is wrong.
2. **The graph is authored; the tree is derived.** Graphs may loop. The tree is
   the graph unrolled, and is never edited or stored whole.
3. **Chance and choice are separate.** Policies make choices, so every result is
   reported as "under policy X".
4. **Results are reproducible.** The same project, seed and run count give the same
   result on any number of threads.
5. **Check against exact answers** wherever a model is small enough to solve.

## Architecture

```
crates/engine     config model, expressions, simulation, exact solver; no file or network I/O
crates/cli        `mcb` binary: validate, run, exact, trace
crates/server     local HTTP API; reads files through the CLI
web/              Vite + React + TypeScript + Mantine; React Flow for the graph canvas (milestone 4)
examples/         tower, coinflip, shop, target, dice, balatro (the last two include a Rust module crate)
projects/         gitignored; optional home for private projects
```

A project is any folder containing `project.yaml`, so private projects can live
outside this repo: `mcb run ../my-game`.

**Frontend:** a plain single-page app. In development, Vite serves it and proxies
`/api` to the Rust server. For release, the built files are embedded in the Rust
binary, so users need neither Node nor a second process. No server-side rendering
or Next.js. Package manager: npm.

## Core concepts

| Concept | Meaning |
|---|---|
| State | Declared variables: number, boolean, or text from a fixed set. Each lasts for a run or persists across a campaign |
| Campaign | A series of runs by one simulated player, carrying persistent state forward |
| Collection | Ordered list of item instances, with optional capacity |
| Item | Tags, attributes and modifiers |
| Status | Like an item, but expires after a set number of a named event, such as 2 x `round_end`. Stacks, each with its own countdown |
| Modifier | Reacts to an event: `event`, optional `if`, then `do` |
| Node | `chance`, `choice`, `effect`, `check`, `call` (run a subgraph) or `end` |
| Module | Named Rust logic, built in or supplied by the project; usable in any `do` list, chance node, status stacking rule or formula |
| Policy | Scores the available options at each choice node |
| Metric | Value recorded at the end of a run or at a named event |

### Config format

[RESULTS.md](RESULTS.md) defines what is reported. [FORMAT.md](FORMAT.md) defines the config, and [examples/tower](../examples/tower) is a complete
sample. The config format was agreed before step 1.

### Decisions that are costly to change later

- **Randomness appears only in chance nodes and modules**, never in
  expressions. Modules must use the engine's random source, so runs stay
  reproducible.
- **Random streams are keyed by seed, run, node and visit count**, not taken from
  one sequence per run. Editing one item then disturbs unrelated rolls less, which
  makes before/after comparisons less noisy. The node is identified by its name, so
  renaming one changes its rolls but adding or reordering others does not.
- **Modifier order is defined:** collection order, then order within the item.
  Events raised by modifiers have a depth limit; exceeding it is an error.
- **Snapshots:** state, position and visit counts can be saved and resumed. The
  tree view depends on this to simulate onwards from any node. They live in memory and
  belong to the loaded project; a form that can be stored waits until the server needs it.
- **Formulas in YAML stay small; Rust modules have no such limit.** An expression is
  a one-line formula in config, such as `"mult * 2"`. The built-in language has
  arithmetic, comparison, logic, lookup tables, `if`, `min`, `max`, `floor`, `count`,
  `sum` and `tagged`, with no loops or functions defined in YAML. Anything more is a Rust module.
  Modules that use no randomness can be called from an expression like any other
  function: `"poker_rank(hand) >= 5"`. Names are checked once, at load.
- **Every loop is bounded** by a per-run step limit. Hitting it is a reported error,
  not a silent loss.
- **YAML keys avoid `on`, `yes` and `no`,** which some parsers read as booleans.
  The parser is `serde-saphyr`: `serde_yaml` is archived, and its forks had no release
  after 2024. It needs Rust 1.89.
- **Notes go in `note:` fields.** The UI will rewrite config files, and YAML
  comments would be lost.

- **The engine stays a library with no file or network I/O.** That keeps thin Python
  bindings possible later, with custom modules still in Rust.

### Why Rust

Measured on an Apple M4 before step 1, with throwaway versions that all gave identical
results. Median runs per second on 10 threads. "Large game" is synthetic: 150 items, 12
owned, 40 floors, at least 20 swings each.

| | Large game | Poker hands | Code (characters) |
|---|---|---|---|
| Rust | 26,500 | 25,800,000 | 16,700 |
| Python + Rust | 30,800 | 82,000 (logic in Python) | 14,700 |
| C# | 19,100 | 5,100,000 (6,300,000 tuned) | 13,900 |
| TypeScript | 12,100 | 3,000,000 | 13,400 |
| Swift | 6,500 | 3,800,000 | 13,600 |
| Elixir | 2,700 | 2,000,000 | 12,100 |

None was expertly tuned, so small gaps mean little. Lessons for the engine:

- Resolve names to indexes at load, and turn formulas into closures. That was fast enough.
- Share one read-only model between threads; give each thread its own run state.
- Runs on 10 threads were about 4.4 times as fast as on 1: this chip has 4 fast cores.

The engine itself, at step 3, plays `coinflip` (about 21 nodes a run) at 4.8 million runs per
second on 1 thread and 30 million on 10.

The exact solver, at step 4, follows about 2 million states per second on 1 thread
(649,263 states, from a model of 5 variables and 30 five-way rolls). A state counts
once for each number of steps it can be reached in, so long retry loops cost more.
Whoever calls it sets the most states to follow. Deep recursion makes each state larger,
which that limit does not count.

At step 5, a synthetic game of 150 items, 12 of them held and reacting, plus 6 statuses,
runs at 0.21 million runs per second on 1 thread and 1.26 million on 10. Padding each
thread's buffers, so that threads do not share cache lines, still gains about 5% there.
Release builds use link-time optimisation, which made `coinflip` about 15% faster.

At step 6, `tower` runs at about 1 million runs per second on 1 thread and 5 million on 10.
The solver gives its exact win rates: 11.283% for `big_spender`, 3.324% for `combo_seeker`
and 2.093% for `random`, which needs 18 million states and 8 seconds. A separate Python
calculation gives the same numbers.

At step 7, recording its four metrics makes `tower` 7 to 8% slower, and full statistics cost
about 20% more: about 0.8 million runs per second on 1 thread and 4 million on 10. A
generated large game (150 items, 12 of them owned, 6 statuses, 40 floors of at least 20
swings, a shop, two policies) runs at about 2,400 on 1 thread and 11,000 on 10. To repeat it:
`cargo run --release -p mcbuilder-engine --example large -- 10 40000`. That is slower than
the synthetic game measured before step 1, but the two games are not the same. The other
programs running at the time make all of these a few percent uncertain.

The statistics of `tower` match a separate Python calculation. Where a player's runs are
strongly related, 95% intervals held the true value for 94 to 95% of 1,000 seeds.

To revisit:

- `mcb exact examples/tower` needs `--most 20000000` for the `random` policy, and about
  1.7 GB of memory. The default of 5 million states is enough for the other two.
- Milestone 4: a module cannot check its own fixed numbers when a project is loaded, so
  `radius: -1` or a polygon with two corners is an error only when the node runs.
- Counters made games that use none of them 2 to 4% slower (up to 7% for the large random
  game on one thread), more than intended. No single cause was found.
- A formula cannot ask for one particular item, so each combo needs a tag. This needs a
  second, unrelated example before the format changes.

### Choosing a target, then sampling around it

Many games share one pattern: pick a target, then chance decides what you get.
Aiming at a board and playing towards a flush are both examples. Two built-in modules cover it:

- `table`: a weighted outcome table for each target.
- `spatial`: an aim point plus random spread, resolved to a region. Regions are
  circles, polygons and ring sectors. Aim points are the options of a choice, or items
  with coordinates as attributes.
  Spread is a shape, not one number: an outline (which may be irregular), a size,
  an involuntary drift, and how hits are distributed inside. That distribution is
  either continuous (denser towards the centre) or banded (nested rings, each with
  a stated probability). All of these are
  ordinary state, so items and statuses can change them.

`spatial` samples a point, so projects that use it are simulated and cannot be solved
exactly. That was accepted: sampled chances are good enough with enough runs, so region
chances will not be worked out numerically.

The tree groups outcomes by label or region, never by coordinates.

### Custom logic: Rust modules

Config covers common rules; modules cover the rest, such as evaluating a poker hand.

- A module is a Rust type implementing the engine's `Module` trait. It receives
  state, its config parameters and the engine's random source, and returns a value,
  a list of effects, a weight for each outcome, or the stacks a status has left.
- **Common effects stay native.** `set`, `add`, `emit`, `gain` and `move` are not
  modules: they are used everywhere, and native ones are faster and get full drop-downs
  and checks.
- **Built-in modules use the same trait.** `table`, `spatial`, `separate` and `together`
  ship with the engine and have no special access, which proves the interface is sufficient.
- Config refers to modules by name: `{ module: poker_hand, with: { target: flush } }`.
- **Modules are compiled in.** A project with custom logic includes a small Rust
  crate that registers its modules and calls the shared CLI and server entry point.
  That gives full speed with no plugin loading. Projects without custom logic use
  the standard `mcb` binary.
- Changing a module needs a rebuild and a Rust toolchain; changing config does not.
  Numbers to be tuned should therefore stay in config, passed as parameters.
- Modules are trusted code and are not sandboxed. Only build projects you trust.
- A module that picks an outcome gives each one a weight, and the engine rolls. If it asks
  for random numbers itself, the exact solver reports that the model can only be simulated.

Loading modules at run time was rejected for now: Rust has no stable binary
interface for native plugins, and WebAssembly adds setup for no current need.

### Is it enticing?

The tool is a sanity check on whether the challenge and odds make a player want to
continue. It cannot measure fun, but it can report warning signs:

| Signal | Question it answers |
|---|---|
| Loss margin | Are losses near misses or blowouts? |
| End point by level | Is there a wall, or a steady climb? |
| Runs until first win, and between wins | Does a new player see progress soon enough? |
| Gap between policies | Do good choices matter, or is it luck? |
| Gap between options at a choice | Is the choice real, or is one option always right? |
| Power relative to threshold, by level | Does the player ever feel strong? |
| Runs that see a strong combo | Do exciting moments happen often enough? |

## Milestone 1: engine and CLI

One commit per step, made only when its check passes.

| # | Step | Done when |
|---|---|---|
| 0 | Rust workspace, `.gitignore`, README, CI (format, lint, test) | CI is green |
| 1 | Config loading, validation, and JSON Schemas that include the project's own names, for editor drop-downs | `tower` loads; broken fixtures (missing file, unknown name, dangling edge, bad type) each give an error naming the file and field; `tower` passes its own schemas and a wrong event name fails them |
| 2 | Expression parser and evaluator | Unit tests pass; a registered Rust function can be called; unknown names fail at load, not during a run; `mcb validate` reports formula errors by file and field |
| 3 | Runtime: state, `chance`, `effect`, `check`, `call`, `end`, random streams, snapshots | `coinflip` runs; 1 thread and 8 threads match exactly; a resumed snapshot matches the original run |
| 4 | Exact solver: enumerates outcomes and merges equal states | `coinflip` matches a hand calculation; simulation agrees with the solver within sampling error |
| 5 | Collections, items, statuses, modifiers, events, `draw`; the `Module` trait, used by effects and stacking | Ordering, stacking, expiry and depth-limit tests pass; `separate` and `together` are modules with no special access; an unknown module name fails at load; a two-item combo gives a hand-calculated score |
| 6 | `choice` nodes, `pick` and `move`, policies, `table` and `spatial` modules for chance nodes | `shop` and `target` run; `spatial` matches the closed-form hit rate for a centred circle, both continuous and banded; a test crate outside the engine registers its own module and runs it from config |
| 7 | Parallel runner, campaigns, metrics, CLI output (text and JSON), progress bar | Win rate has a confidence interval; quantiles, end reasons, loss margin and runs until first win are reported; `mcb trace` explains one run; `tower` win rates match the exact ones above; a generated large game runs as a stress test and its speed is recorded here |
| 8 | Balatro example: economy and shop | Checks in the next section pass |
| 8a | Items with abilities, collections that start with items, drawing from a collection and moving all of one | A `deck` example matches a separate simulation; the solver agrees with hand calculations on piles with copies |
| 8b | Counters that belong to each copy of an item | A charm that acts on every third attack; Balatro's growing jokers use counters and give the same results as before |
| 9 | Balatro example: poker module and full runs | Checks in the next section pass; speed is measured (below) |

**Policies in milestone 1:** `random`, and `weighted`, which picks the option with
the highest score from a project-supplied expression. Greedy and synergy-seeking
players are both `weighted` configs. Lookahead by simulation comes later.

**Speed goal:** 100,000 simplified Balatro runs in under 10 seconds on a laptop.
**Met:** they take about 1 second on 10 threads, and 3.5 to 5.3 seconds on one, depending
on the policy. That is about 100,000 runs a second, with 17 to 22 hands played in each run.

**Not in milestone 1:** server, UI, combo ranking, balance targets, plugins.

## The Balatro example

Balatro is a test of the engine: its rules are well documented, and it was not
designed around this tool. It is a **simplified model**, not a clone.

**Included:** 8 antes of 3 blinds, blind rewards, unused-hand income, interest, a
two-slot shop with rerolls, five joker slots, planet upgrades, about 15 jokers.

**Left out:** tarots, spectrals, vouchers, packs, tags, editions, seals, deck
changes, and boss effects beyond the score requirement. A shop slot that rolls a
tarot shows as "not modelled", so the odds for other cards stay right.

**Poker is a Rust module in the example.** It deals from a real 52-card deck, applies a
simple discard strategy for a chosen target (pair, flush, straight and so on), and
scores the hand. Hands within a round share the deck correctly, and jokers may
depend on the cards played.

### Checks

| Fact | Value |
|---|---|
| Base scores of antes 1 to 8 | 300, 800, 2,000, 5,000, 11,000, 20,000, 35,000, 50,000 |
| Blind multipliers | 1x, 1.5x, 2x |
| Blind rewards | $3, $4, $5 |
| Interest | $1 per $5 held before the cash-out, at most $5 |
| Reroll | $5, then +$1 each, reset per shop |
| Joker rarity | 70% / 25% / 5% |
| Shop slot weights (joker/tarot/planet) | 20 / 4 / 4 |
| Level 1 pair of aces, no jokers | (10 + 22) x 2 = 64 |
| 5+ of one suit in 8 cards, no discards | 6.96%, calculated exactly (step 9) |

[The example's README](../examples/balatro/README.md) gives the source of every value, and
marks the few that are inferred or simplified. Most come from one community wiki.

**Steps 8 and 9** needed two additions to the engine, both general: `keep`, which lets a
draw add to a collection, and notes, with which a module says in a trace what it did. The
cards themselves are two number variables, each a set of 52 bits, so the engine knows
nothing of them.

Money, shops, progress and the mix of hands played agree with a separate Python simulation
of the same rules, under all five policies of the time. Selling and arranging came later, in step 15.

**Hardly any run wins:** at most 3 in 100,000, by the random player, before step 15. The other
policies mostly end at antes 3 to 5. They never swap out a joker, never choose a hand to suit their jokers, and do
without the parts left out above. Step 15 asks how much a better player changes this: see
[a better player](#a-better-player).

**Win rate is reported, but is not a check.** It depends on the policy and on the
parts left out, so it will not match real players' win rates.

Use facts and rules only, described in our own words: no game art, code or card
text, and a README note that the example is unofficial.

## Milestone 2: aggregate view

`mcb serve <project>` starts a local server and prints an
address. The page shows what `mcb run` reports, plus three new things: the enticement
signals, a test of each choice, and a ranking of combos. All three are also CLI commands or
part of `run`, so the app adds no calculation of its own.

### Pages

| Page | Shows |
|---|---|
| Overview | Outcomes and end nodes for each policy, with intervals; the signals; the differences between policies |
| Metrics | One metric at a time: distribution, quantiles, split by group or outcome, policies side by side |
| Choices | For each choice node, how often each option was available and taken, and the option test |
| Combos | The ranked pairs, with their single effects, and how often normal runs hold both |

Runs, campaign length, seed and policies are set at the top of every page. Editing stays in
your editor: the page reads the files again before each job, shows config errors by
file and field, and marks results as out of date once a file has changed. Results are kept in
memory only. Comparing before and after an edit remains in milestone 4.

### Signals

The engine cannot know which metric means "how far you got", so the project says. An optional
`signals` block in `project.yaml` names an outcome and metrics that already exist:

```yaml
signals:
  win: win                  # the outcome that counts as success
  progress: floor_reached   # a run_end metric: how far the run got
  margin: final_margin      # a run_end metric: below 0 is a loss
  near: 3                   # a loss by 3 or less is a near miss
  power: fight_margin       # an event metric whose `by` is the level
```

Every field is optional; a signal without its field is left out, and the page says which field
would add it.

| Signal | How it is worked out |
|---|---|
| Loss margin | The distribution of `margin` in runs that did not win, and the share that were near misses |
| Wall | For each value of `progress`, the share of runs reaching it that ended there without winning |
| Runs until the first win, and between wins | As now, plus the wait after each win. Waits cut off by the end of the campaign count as "longer than this", not as missing |
| Gap between policies | Each pair's difference in win rate and mean `progress`, with an interval |
| Power by level | `power` for each group |
| Options, combos | From the two tests below |

Signals are shown beside the question they answer, **without a good or bad verdict**. Limits
that pass or fail belong to milestone 5.

### Is a choice real?

How often an option is taken, and how runs that took it did, does not show that the option is
good: strong runs may simply take it more. So `mcb options` tests it directly:

1. Play normal runs, and pick one visit to each choice node at random from each run that
   had something to choose there: at least two different options.
2. From that moment, try every available option, then let the policy finish the run.
3. Report what each option gives on average, compared with what the policy would have chosen,
   and how often each option came out best.

Every option continues with the same random numbers, which makes the differences less noisy.
They are not those of the run that the moment came from. A run that goes well has more visits
to pick from, so which visit is picked says something about how that run went on, and its own
numbers would make every average wrong. Fresh ones know nothing of it.
"Best" in a single continuation is partly luck, so the averages are the main result. At a
`pick` node the options are the items and passing. Results depend on how well the policy plays
afterwards, so they are always shown per policy.

On `tower` the results agree with a separate Python model, which works out what each option is
worth at a moment exactly. On `balatro` it already points at step 15: by `blinds_beaten`,
`saver` would gain about 2.3 blinds from always buying `abstract_joker` when it could, which it
does about a third of the time.

### Combos

`mcb combos` ranks pairs by *injection*. For items A and B it plays the same runs four times,
granting A, B, both or neither, and reports `both - A - B + neither`: what the pair adds
beyond the two separate effects.

- **What is measured:** win rate or the mean of any `run_end` metric. Balatro needs
  `blinds_beaten`, because almost no run wins.
- **Where:** a `combos` block in `project.yaml` gives the collection that receives the items,
  a tag to limit which are tried, and optionally the node at which they are granted. The
  default is the start of the run. If the collection may lack room, all four runs are left out
  or none is, or the comparison would not be fair.
- **Shared runs:** the runs with neither item serve every pair, and those with one serve every pair
  that has it. So 105 pairs of 15 items take 121 sets of runs, not 420.
- **Which are kept:** half from each end of the screening. Keeping those furthest from 0 hid every real combo
  of `balatro` under `random`: strong jokers overlap, so 111 of 120 pairs are below 0, and the ten strongest
  of those filled the list.
- **Two stages:** screen every pair with few runs, then measure the best again with many
  runs and a different seed. Only the second numbers are reported, because the top of a
  noisy ranking is flattered by luck. Intervals allow for the number of pairs confirmed.
- **How often it happens:** the share of normal runs that hold both items at once.
- **Limits:** granted items take up slots and raise no "bought" event, and a weak combo can
  be missed by the screening. The report states the smallest effect that screening would
  probably have found. Only pairs are tried, including those that hurt each other. Each run is a
  new player's first: what carries over between runs is a question for the graph
  [between runs](#between-runs).

On `tower`, every pair agrees with a separate Python model that works out each combo exactly: over 150 seeds
and four measures, all the intervals of a policy held at once 95.7% of the time, and 95.7% again after screening with
`--top 4`. Of the pairs beyond what screening "could miss", 1.4% were missed. The strong pair is
`loaded_dice` + `glass_blade`, as designed, for `random` and `big_spender`. For `combo_seeker` it adds only 2.7 points, the
exact model agreeing; why is not yet known.

On `balatro`, measured by `blinds_beaten`, most pairs of jokers are worth less together than apart: two strong jokers
overlap, and a run can only go so far. The pairs that do work point at step 15. `abstract_joker`, which grows with the
jokers held, gains from almost any partner. With `constellation` it adds about 2 blinds for `saver`, yet `saver`'s runs
hold both only 7% of the time. For `random`, `abstract_joker` + `bull` added 1.6 blinds, before it could sell.
`balatro`'s `mcb combos` with the defaults plays 4,070,000 runs for its five policies and takes 31 to 33 seconds in
release on 10 threads, about 130,000 runs a second; `tower`'s takes 0.3 seconds. With `informed`, step 15's sixth
policy, `balatro`'s takes 45 seconds.

### A better player

**The question.** Hardly any `balatro` run wins. From experience of the real game, a player who plays well survives
antes 1 to 5, needs an OK build for ante 6, and needs a good one to beat ante 8; most runs end at ante 7 or 8. The
example's policies fall well short: the best reaches ante 6 in 3.5% of runs. Real players learn which jokers to keep,
so step 15 tests the player, not the rules. Scoring, blind targets and the shop stay as they are. If a better player
still falls short, the gap is reported, and changing the rules is left to the designer.

**What a first look found.** These numbers come from scratch copies of the project, before any of this was built:

- Buying jokers in the order `mcb options` ranks them, and digging for flushes, raises the share reaching ante 5 from
  31% to 50%. The share reaching ante 6 stays at about 4%.
- `constellation` looks bad to `flush_builder`, by -0.55 blinds, only because that policy buys no planets besides
  jupiter. An option is measured by how the policy plays afterwards, so an item that needs a different follow-up
  looks worse than it is.
- Runs that start with the five best jokers, held in the order bought, reach ante 8 1.4% of the time. With the
  multipliers moved to the end, they reach it 14.7% of the time, and 2.7% win. Jokers score from left to right, and
  the model cannot rearrange them.

So even a perfect start rarely wins: the ceiling seems to lie in the rules. Step 15 measures this properly.

**What the player gains.** These are moves the real game allows and the model left out:

- **Selling a joker** for half its cost, rounded down, at least $1. It is offered only in the shop, and only while
  every joker slot is full and a joker is on offer, so that a policy can make room for a better one. Selling for money alone is left out. The
  joker goes to a `sold` collection, which does not react to events, and a later shop can offer it again as a fresh copy.
- **Arranging jokers:** after buying a joker that is not a multiplier while holding one, the player may move the
  multipliers to the end, keeping their order. The jokers that multiply the mult are tagged `x_mult`.

The five policies there already never sell and keep the order bought, so their numbers do not change. `random` may
now do either, so its numbers move a little.

**Two general additions to the engine:**

- `highest(c, 'attr')` and `lowest(c, 'attr')`: the largest or smallest value of an attribute or counter among the
  items of a collection that have it, or 0 if none has it.
- `move: all` takes an optional `if`, a condition on `item`: only the items for which it is true move. With an `if`,
  `from` and `to` may be the same collection, which moves those items to its end.

**The `informed` policy** plays like a player who has learnt from the tool:

- **It buys by worth:** each joker has a `worth` attribute, its value to this policy as measured by `mcb options`, and
  refined by measuring again. `worth` is the player's opinion, not a rule of the game.
- **It keeps the right jokers:** when the slots are full and an offer is clearly worth more than its weakest joker, it
  sells that joker to buy the offer.
- **It arranges its jokers**, multipliers last.
- **It buys planets for its hand**, and every planet once it holds `constellation`.
- **It plays to suit its jokers:** it digs for the hand its jokers favour.

Each skill is measured alone and with the others, against the target above, by the share of runs reaching each
ante, wins and blinds beaten. The ceiling is measured too: runs that start with the best jokers.

**Results** (20,000 runs of each, seed 1). The ladder adds one skill at a time, in an order a player might learn
them. Reaching ante 6 means surviving ante 5:

| Player | Ante 4 | 5 | 6 | 7 | 8 | Wins | Blinds beaten |
|---|---|---|---|---|---|---|---|
| `flush_builder` | 77.5% | 31.3% | 3.5% | 0.1% | 0% | 0% | 10.21 |
| + buys by worth | 89.8% | 43.0% | 1.7% | 0% | 0% | 0% | 11.04 |
| + every planet with `constellation` | 92.2% | 49.6% | 3.8% | 0.2% | 0% | 0% | 11.40 |
| + multipliers last | 92.9% | 54.2% | 7.4% | 0.6% | 0% | 0% | 11.71 |
| + sells to make room | 96.4% | 89.0% | 47.3% | 12.7% | 1.7% | 0.20% | 14.56 |
| + digs for its jokers' hand: `informed` | 96.6% | 89.0% | 46.8% | 12.5% | 1.6% | 0.19% | 14.55 |
| `informed`, starting with the best five jokers in order | 99.8% | 97.1% | 87.6% | 55.7% | 14.5% | 2.70% | 18.01 |

- **Keeping the right jokers is the skill that matters.** Without selling, `informed` reaches ante 6 in 8.9% of runs;
  with it, 47%. Buying everything worth something fills the slots early, and only selling frees them for the rare
  jokers that arrive later. This is what the designer expected real players to learn.
- **Arranging matters once the build is good:** without it, `informed` reaches ante 8 in 0.5% of runs instead of 1.6%.
- **Digging for the hand its jokers favour adds nothing:** `informed` almost always holds more flush cards than pair cards.
- Under `informed`, its own buying is close to the best: no joker beats its choice by more than 0.03 blinds, and no
  pair of jokers adds more than noise in `mcb combos`.

**The answer.** The player was most of the problem below ante 6, and the rules are the problem above it. A better
player survives antes 1 to 4 in 89% of runs, ante 5 in about half of those, and wins 0.2% of runs. The target asks for
most runs to reach ante 7 or 8. Even the best five jokers held from the first blind win only 2.7%. Their median hand
grows only about 3 times from ante 1 to ante 8, from about 9,000 to 27,000, while the blinds grow 167 times. In
this model little grows during a run but planets, and the shop is their only source. That is consistent with the
parts left out: packs, tarots, vouchers, and the many jokers of the real game that grow. Which of those to add is
the designer's choice. It waits until the tools are finished: the milestones below come first.

**What was awkward to use:**

- `mcb options` values an item by how the policy plays afterwards, so `worth` had to be measured under `informed`
  itself, starting from guesses.
- The worths were copied by hand from the report into `items.yaml`. A policy cannot name an item, so its opinion
  has to be an attribute of the items. It finds `constellation` by its counter: `sum(owned, 'x_mult') > 0`.
- There is no way to switch one skill of a policy off. The ladder and the variants without each skill needed 16
  policies written by a script into a scratch copy, and the ceiling another copy with a different start.
- The target cannot be stated in the tool, and the share reaching each ante was worked out by a script from
  `ante_reached`.
- Hand scores by ante come only from runs that got that far, so they flatter the later antes.

**`random` changed.** It now sells and arranges at random too. It reaches ante 5 in 1.4% of runs instead of 8.1%,
beats 5.1 blinds instead of 5.65, and won none of 100,000. Its best pair is now `golden_joker` + `bull`, +0.30
blinds. The other four policies never sell and keep the order bought; their results are unchanged.

### Technical choices

| Part | Choice | Reason |
|---|---|---|
| Server | `axum`, in `crates/server`, started by the shared CLI entry point | Projects with their own modules get `serve` with no extra code |
| Access | Listens on 127.0.0.1 only, and rejects requests from other sites | A web page you visit must not be able to reach it |
| Long jobs | One at a time, with a progress bar and a cancel button; the page asks for progress | A job already uses every core. The engine needs a way to stop early |
| Types | TypeScript types generated from the Rust ones with `ts-rs`; CI fails if they are stale | The two sides cannot drift apart |
| Charts | Our own small SVG components, in Mantine's colours | Histograms need bars placed by value, with gaps where there are no values, which chart libraries built around categories do badly. Mantine Charts can still be added for a chart that suits it |
| Statistics | All in the engine | One implementation, usable from the CLI and checked by tests |
| Built files | Embedded if `web/dist` exists when Rust is built; otherwise `serve` explains how to build them | Working on the engine never needs Node |

React Flow is not needed until the graph canvas of milestone 4: the tree is drawn as an outline.

### Steps

| # | Step | Done when |
|---|---|---|
| 10 | Server: `mcb serve`, project details, jobs with progress and cancel | The served report equals `mcb run --json` for the same seed; cancelling stops within a second; requests with a foreign `Host` or `Origin` are refused; a broken config gives its errors and recovers once fixed |
| 11 | Web app: Overview and Metrics, built files embedded, CI for the web code | `tower` and `balatro` show the same numbers as the CLI; a browser test loads the page, runs a job and reads a result; light and dark both work |
| 12 | Signals, in the engine, the CLI and Overview | `tower` matches the exact solver where it applies, and a separate simulation elsewhere; the wait between wins matches a coin's known distribution, short campaigns included |
| 13 | Choices: option counts and `mcb options` | A small game with a known best option gives the calculated difference; on `tower`, options match the exact solver's values from the same moments; `mcb run` is no more than 3% slower |
| 14 | Combos: `mcb combos` and its page | `tower` pairs match exact values from the solver; in a made-up game with one planted combo among items that do nothing together, it ranks first and the intervals of the others hold 0 about as often as they should; `balatro` finishes and its time is recorded here |
| 15 | A better player for `balatro`: `informed`, with selling, arranging and two new formula functions | Each of its skills is measured alone and together against the target in [a better player](#a-better-player); the answer, and what was awkward to use, are recorded there |

Steps 10 and 11 come first so that there is something to look at early. The later steps each
add a command and its page together.

**Not in milestone 2:** the tree, editing, saved results, before/after comparison, pass/fail
limits, combos of three or more, and use over a network.

## Milestone 3: tree view

The pages so far say how often runs end each way. The tree says how they got there: the graph
unrolled under one or more policies, opened a branch at a time. It is never built whole.

### What the tree is made of

- **A run is a path of steps.** Each node with more than one way out adds a step: the outcome
  of a `chance` node, the option of a `choice`, the item or pass of a `pick`, the items of a
  `draw` (as a set, whatever their order), the case of a `check`, and the outcome of a `call`.
  Effects add none, even when a module rolls dice inside one: that randomness shows in the
  steps that follow, as with `balatro`'s shuffle.
- **A node of the tree is the runs that share a path so far.** Its children are the different
  next steps those runs took. Where all of them take the same step, nothing branches: the step
  is written on the line, so a chain of certain steps takes one line.
- **Subgraphs start folded.** A `call` is then one step, named by the outcome its subgraph
  ended with, and nothing inside it is a step. Any subgraph can be unfolded, which puts its
  steps in place. Folded, `balatro`'s tree is one line per blind, beaten or lost; with `shop`
  unfolded, it shows what was bought.
- **The runs at a node can be in different states.** After a folded shop or a shuffled deck,
  runs that share a path hold different things. A node's numbers are then over all its runs.
- **Several players in one tree.** Any number of policies can be chosen. Each plays the same
  run numbers with the same seed, and their paths are merged by the names of their steps, so a
  line belongs to every policy that took it. Each line shows every chosen policy's numbers, and
  "not taken" for a policy none of whose runs got there. That shows where players of different
  skill part ways, and what it is worth to each of them.
- **One run, from the start.** The tree of a campaign, or of a graph between runs, comes later.

### Numbers on every node

| Number | How it is worked out |
|---|---|
| Chance of this step | Its runs out of its parent's, with an interval and the count: "62% (61–63), 6,210 of 10,000" |
| Chance of getting here | Its runs out of all of them, the same way |
| What follows | The share of each outcome and the mean of each `run_end` metric over its runs, with intervals; the `progress` signal first |
| State here | Each variable's value if all runs agree, else its mean and range; for each collection, which items are held, in how many runs |

Every number is given for each chosen policy. The differences between two policies, with
intervals, are worked out in the engine, as on the Overview. The runs are those of `mcb run`
with the same seed and number of runs, so the tree's ends add up to its results exactly. More runs make a rare branch more certain. They are added to the whole
tree, so that every count stays a share of the same runs.

**Exact where it can be.** Where all the runs at a node are in one state, the chances of its
children are worked out exactly, following every way to the next step as `mcb exact` does.
Children that no run took are listed too, with their chance and no runs. A chance of getting
here is exact if every step before it is. What follows is exact where the solver finishes
within a limit of states. A module that rolls its own dice, or too many states, leaves the
chances sampled, and the node says why.

### Finding the way

- **N others.** Children are in order of chance, taking for each the highest among the chosen
  policies. The most likely are shown until they hold 90% of the parent's runs for every
  policy, eight at most; the rest are one line, "12 others, 4%", which opens
  into the full list. A single child left over is shown rather than counted.
- **Search by name** finds steps whose node, outcome, option or item matches, such as
  `the_duo`. **Search by formula** finds the first step at which it is true, such as
  `gold >= 20 and ante <= 3`. Either plays every run once, then opens the paths to what it
  found, most likely first, with the share of each policy's runs that found it.
- **Pinned paths.** A pinned node stays open while others close, and pinned nodes can be shown
  side by side. Pins are kept in the page's address, by name, so they survive a reload and an
  edit. A pin whose path no longer occurs says so.
- **What if.** At a choice the policy settles, the options it did not take are listed, greyed.
  Opening one plays the node's runs again with that option taken there, and each policy
  choosing from then on. The rest of each run keeps its own random numbers as far as it can, so the
  difference from the policy's own choice is not drowned by luck. Chance outcomes cannot be
  forced: that would be choosing your luck.

### Command and page

`mcb tree <project>` prints the tree, opened to a depth (default 3), as text or JSON. It takes
`--policy` once or more (every policy if left out), `--runs` (default 10,000), `--seed`,
`--open` with a path of steps, `--unfold` with a graph, `--depth`, and later `--search`,
`--find` and a path that ends in an option the policy did not take.

The **Tree** page sits beside the other four, with the same settings row and out-of-date marks.
Policies are chosen with a multi-select, the first one by default. The tree is an outline on
the left, like a file explorer. Each line has a bar for each chosen policy, in that policy's
colour, which stays the same while others are added or removed, and its chance and count beside
it, with a legend above; the chosen node's numbers on the right; search
and pins above. Opening a node of `balatro` at 10,000 runs should take under half a second.

### How it works

- Each run's end and `run_end` metrics are kept, which for 10,000 runs of `balatro` is under a
  megabyte for each policy. A tree of several policies costs each of them what a tree of one does.
- A node keeps the numbers of its runs. A run is fixed by its seed and number, so opening a node
  plays its runs again from the start up to their next step. The snapshots taken there are kept,
  within a memory limit, so that opening the children carries on from them instead.
- Exact chances use the solver's way of following every outcome and merging equal states.
- The server keeps the trees of the current settings in memory, like its other results.

### Steps

| # | Step | Done when |
|---|---|---|
| 16 | `mcb tree`: steps, branches and chains, folding, "N others", counts and intervals, what follows, state here, for one policy or several | On every example, the ends add up to `mcb run`'s exactly; on `tower`, each branch's interval holds the exact chance about as often as it should; folded, `balatro`'s chain of blinds gives the same distribution of `blinds_beaten` as `mcb run`; with several policies, each one's numbers equal its tree alone, and its lines are found in the merged tree; the time to open a `balatro` node, with one policy and with all six, is recorded here |
| 17 | The Tree page: outline, numbers, choosing policies, unfolding, more runs | It shows the numbers of `mcb tree --json`; adding or removing a policy keeps the others' colours; a browser test opens three levels and unfolds a subgraph; light and dark both work |
| 18 | Exact where the runs share a state | On `tower` and `coinflip`, every chance in the first levels equals a separate Python calculation, and what follows equals the solver's from each node's state; a module with dice stays sampled and says so |
| 19 | Search and pinned paths, in the command and the page | A formula search finds the same share as a metric that records the same thing; a name search finds a planted item at its known chance; pins survive a reload and an edit, and a lost pin says so |
| 20 | What if, in the command and the page | On `tower`, at a node with one state, a forced option's numbers equal the solver's from that moment; forcing the option the policy takes anyway gives the node's own numbers exactly |

**Step 16, measured.** With 10,000 runs of every policy, the tree's ends and its whole
distribution of `balatro`'s `blinds_beaten`, counted from each path's beaten blinds, equal
`mcb run`'s exactly, for all six policies; so do the ends of `tower`'s three. Over 1,000 seeds,
`tower`'s 95% intervals held the exact chance 95.1% of the time. Recording steps costs a plain
`mcb run` nothing measurable. Times for `balatro` at 10,000 runs, folded, in seconds:

| | One policy | All six |
|---|---|---|
| Playing the runs | 0.17 | 0.64 |
| Opening the start | 0.01 | 0.08 |
| Opening a node 12 blinds deep: from the start / from its parent | 0.12 / 0.03 | 0.57 / 0.07 |
| Opening a node 20 blinds deep: from the start / from its parent | 0.15 / 0.003 | 0.61 / 0.003 |

A node is opened from its parent's snapshots when they are kept, which is the usual case when
a tree is opened a level at a time.

**Step 17, measured.** The Tree page shows the numbers of `mcb tree --json`: the browser test
compares every line it opens, and the side panel, with the command's output for the same
settings, on `balatro` and `tower`. A policy keeps its colour, which comes from its place in the
project's list, as others are chosen or dropped. When a tree is made again, with more runs,
other policies or another graph unfolded, the lines that were open are opened again where they
still occur. The panel's tables have a row for each policy under each number, so they never
scroll sideways. A `call` with a single `next` is no step when folded, so it has no unfold button
on its line: such a graph, as `balatro`'s `shop`, is unfolded from the settings. Times through the
server, release build, `balatro` at 10,000 runs, folded, in seconds:

| | One policy | All six |
|---|---|---|
| Making the tree | 0.07 to 0.19 | 0.61 |
| Opening the start | 0.01 | 0.06 |
| Opening a node 12 blinds deep, a level at a time: slowest open | 0.03 | 0.12 |
| The same node, opened cold | 0.05 to 0.11 | 0.49 |

Only one tree is kept in memory: the newest one made. A node is opened at most one at a time.

**Not in milestone 3:** trees of campaigns, grouping runs by a formula, and editing.

## Later milestones

4. **Editing:** graph canvas, item and event forms, save to files, before/after
   comparison. Node positions live in a separate layout file.
5. **Balance targets:** pass/fail rules, then possibly automatic tuning.
6. **Skill ladder:** policies in a declared order, from a new player to an expert, and skills that a policy can
   switch on and off. The report gives what each rung adds, and how much of a run's result is skill and how much
   luck. With the graph [between runs](#between-runs), it shows how a player who climbs the ladder is rewarded over
   a campaign. Step 15's ladder was built by hand.

### Between runs

**Agreed: this comes after the tree view (milestone 3).** The tree is a tool; this is another target for the
tools there are: the same commands and pages, pointed at a different graph. The details
below are still a proposal. Today a campaign only repeats the run, and nothing between two runs can be
modelled. The idea is a graph for what happens within a run and another for what happens between runs.

- **A second graph, of the same node types.** An optional graph between runs, in which one node plays a run.
  Its outcomes lead on: to a choice of what to unlock, a harder difficulty, or an end. A campaign of
  today is such a graph with a single loop. The engine needs no new kind of logic, and unlocking becomes
  an ordinary choice.
- **Reported apart, but played together.** Each graph has its own report, and its own test of options and tree.
  Between runs the measures are runs until the first win, runs played, and what is unlocked. But the runs
  inside must really be played: unlocks change their odds, and how they end decides what can be unlocked. Drawing
  results from a table of earlier runs would be faster, but wrong as soon as something carries over.
- **Players who stop.** A node could give the chance that a player stops, such as after three blowouts in a
  row. That is the closest the tool can come to its main question, whether players want to go on. The chance is the
  author's assumption, so the report must say so.
- **What it settles.** `mcb options` cannot yet say what a choice does for later runs. Within a run that stays so,
  on purpose. Choices between runs get a test that plays the rest of the campaign.

## Main risks

| Risk | Response |
|---|---|
| Effects are too limited for interesting combos | Steps 5 and 8 test this before any UI exists |
| The config language grows into a programming language | New operations need two unrelated examples that use them |
| Weak policies make good items look bad | Always compare several policies; add lookahead if needed |
| Custom modules put off designers who don't write Rust | Keep common rules in config; add useful general modules to the built-in set |
| Simulation is too slow for combo ranking | Measured at step 9: about 100,000 Balatro runs a second. Screen pairs with few runs first |
