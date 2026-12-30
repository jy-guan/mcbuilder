# mcbuilder plan

mcbuilder is a general tool for modelling scenarios that combine chance and choice. You author a
small graph of events. The tool simulates it many times, then shows the results as an explorable
probability tree and as aggregate statistics.

Status: **milestones 1 to 3 are complete (steps 0 to 20). The later milestones come next.**

## Principles

1. **The engine knows no scenario.** It runs the logic of any one. Rules live in the project: config
   or Rust modules. The design is wrong if an example needs a special case in the engine.
2. **You author the graph, and the tool derives the tree.** Graphs may loop. The tree is the
   unrolled graph. Nobody edits it, and the tool never stores all of it.
3. **Chance and choice are separate.** Policies make choices, so every result says "under policy X".
4. **Results are reproducible.** The same project, seed and run count give the same
   result on any number of threads.
5. **Check against exact answers** wherever a model is small enough to solve.

## Architecture

```text
crates/engine     config model, expressions, simulation, exact solver; no file or network I/O
crates/cli        `mcb` binary: validate, run, exact, trace
crates/server     local HTTP API; reads files through the CLI
web/              Vite + React + TypeScript + Mantine; React Flow for the graph canvas (milestone 4)
examples/         tower, coinflip, shop, target, dice, balatro (the last two include a Rust module crate)
projects/         gitignored; optional home for private projects
```

A project is any folder that contains `project.yaml`, so private projects can live outside this
repo: `mcb run ../my-project`.

**Frontend:** a plain single-page app. In development, Vite serves it and proxies `/api` to the Rust
server. For release, the Rust binary embeds the built files, so users need neither Node nor a second
process. There is no render on the server side and no Next.js. Package manager: npm.

## Core concepts

| Concept | Meaning |
| --- | --- |
| State | Declared variables: number, boolean, or text from a fixed set. Each lasts for a run or persists across a campaign |
| Campaign | A series of runs by one simulated player, which carries persistent state forward |
| Collection | Ordered list of item instances, with optional capacity |
| Item | Tags, attributes and modifiers |
| Status | Like an item, but expires after a set number of a named event, such as 2 x `round_end`. Stacks, each with its own countdown |
| Modifier | Reacts to an event: `event`, optional `if`, then `do` |
| Node | `chance`, `choice`, `effect`, `check`, `call` (run a subgraph) or `end` |
| Module | Rust logic with a name, built in or from the project. Any `do` list, chance node, status `stacking` rule or formula can use it |
| Policy | Scores the available options at each choice node |
| Metric | Value recorded at the end of a run or at a named event |

### Config format

[RESULTS.md](RESULTS.md) defines the reports. [FORMAT.md](FORMAT.md) defines the config, and
[examples/tower](../examples/tower) is a complete sample. We agreed on the config format before step
1.

### Decisions that are costly to change later

- **Randomness appears only in chance nodes and modules**, never in
  expressions. Modules must use the engine's random source, so runs stay
  reproducible.
- **Each random stream has its own key.** It is the seed, run, node and visit count. Streams do not
  come from one sequence per run. An edit of one item then disturbs unrelated rolls less. This makes
  before/after comparisons less noisy. The name of a node identifies it.

  So a new name changes its rolls, but a new or moved node does not change the others.
- **Modifier order has a definition:** collection order, then order within the item. Events from
  modifiers have a depth limit, and it is an error to exceed it.
- **Snapshots:** you can save state, position and visit counts, and resume from them. The tree view
  depends on this to simulate onwards from any node. Snapshots live in memory and belong to the
  loaded project. A form for storage waits until the server needs it.
- **Formulas in YAML stay small. Rust modules have no such limit.** An expression is a one-line
  formula in config, such as `"mult * 2"`. The language has arithmetic, comparison, logic and lookup
  tables. It also has `if`, `min`, `max`, `floor`, `count`, `sum` and `tagged`. YAML defines no
  loops or functions. Anything more is a Rust module.

  An expression can call a module that uses no random numbers like any other function:
  `"poker_rank(hand) >= 5"`. The load checks names once.
- **A step limit per run bounds every loop.** A run at the limit is a reported error. It is not a
  silent loss.
- **YAML keys do not use `on`, `yes` and `no`,** which some parsers read as booleans. The parser is
  `serde-saphyr`: `serde_yaml` is in an archive, and its forks had no release after 2024. It needs
  Rust 1.89.
- **Notes go in `note:` fields.** The UI will rewrite config files, and it would lose YAML comments.

- **The engine stays a library with no file or network I/O.** That permits thin Python bindings
  later. Custom modules would still be in Rust.

### Why Rust

We measured this on an Apple M4 before step 1, with throwaway versions that all gave identical
results. The numbers are median runs per second on 10 threads. "Large project" is synthetic: 150
items, 12 owned, 40 floors, at least 20 swings each.

| | Large project | Poker hands | Code (characters) |
| --- | --- | --- | --- |
| Rust | 26,500 | 25,800,000 | 16,700 |
| Python + Rust | 30,800 | 82,000 (logic in Python) | 14,700 |
| C# | 19,100 | 5,100,000 (6,300,000 tuned) | 13,900 |
| TypeScript | 12,100 | 3,000,000 | 13,400 |
| Swift | 6,500 | 3,800,000 | 13,600 |
| Elixir | 2,700 | 2,000,000 | 12,100 |

No expert tuned any of them, so small gaps mean little. Lessons for the engine:

- Resolve names to indexes at load, and turn formulas into closures. That was fast enough.
- Share one read-only model between threads, and give each thread its own run state.
- Runs on 10 threads were about 4.4 times as fast as on 1: this chip has 4 fast cores.

The engine itself, at step 3, plays `coinflip` (about 21 nodes a run). It does 4.8 million runs per
second on 1 thread and 30 million on 10.

The exact solver, at step 4, follows about 2 million states per second on 1 thread. This comes from
649,263 states, from a model of 5 variables and 30 five-way rolls. A state counts once for each
number of steps at which a run can reach it, so long retry loops cost more. The caller sets the
maximum number of states to follow. Deep recursion makes each state larger, which that limit does
not count.

At step 5, we measured a synthetic model of 150 items, with 6 statuses. The player holds 12 of the
items, and they react. It runs at 0.21 million runs per second on 1 thread and 1.26 million on 10.
Padding in the buffers of each thread, so that threads do not share cache lines, still gains about
5% there. Release builds use link-time optimisation, which made `coinflip` about 15% faster.

At step 6, `tower` runs at about 1 million runs per second on 1 thread and 5 million on 10. The
solver gives its exact win rates: 11.283% for `big_spender`, 3.324% for `combo_seeker` and 2.093%
for `random`. The last one needs 18 million states and 8 seconds. A separate Python calculation
gives the same numbers.

At step 7, the records of its four metrics make `tower` 7 to 8% slower. Full statistics cost about
20% more: about 0.8 million runs per second on 1 thread and 4 million on 10. A generated large
project runs at about 2,400 on 1 thread and 11,000 on 10. It has 150 items (12 of them owned), 6
statuses, 40 floors of at least 20 swings, a shop and two policies.

To repeat it: `cargo run --release -p mcbuilder-engine --example large -- 10 40000`. That is slower
than the synthetic model that we measured before step 1, but the two are not the same. The other
programs that ran at the time make all of these numbers a few percent uncertain.

The statistics of `tower` match a separate Python calculation. In one test, the runs of each player
had a strong relation. There, 95% intervals held the true value for 94 to 95% of 1,000 seeds.

To revisit:

- `mcb exact examples/tower` needs `--most 20000000` for the `random` policy, and about
  1.7 GB of memory. The default of 5 million states is enough for the other two.
- Milestone 4: a module cannot check its own fixed numbers at the load of a project. So `radius: -1`
  or a polygon with two corners is an error only when the node runs.
- Counters made projects that use none of them 2 to 4% slower, which is more than intended. The
  maximum was 7%, for the large random project on one thread. We found no single cause.
- A formula cannot ask for one particular item, so each combo needs a tag. This needs a
  second, unrelated example before the format changes.

### A target first, then a sample around it

Many scenarios share one pattern: pick a target, then chance decides what you get. An aim at a board
and play towards a flush are both examples. Two built-in modules cover it:

- `table`: a weighted outcome table for each target.
- `spatial`: an aim point plus random spread, which resolves to a region. Regions are circles,
  polygons and ring sectors. Aim points are the options of a choice, or items with coordinates as
  attributes.

  Spread is a shape, not one number. It has an outline (which may be irregular), a size, an
  involuntary drift and a distribution of hits inside. That distribution is continuous (denser
  towards the centre) or banded (nested rings, each with a stated probability). All of these are
  ordinary state, so items and statuses can change them.

`spatial` samples a point, so projects that use it need simulation: the solver cannot solve them
exactly. We accepted this. Sampled chances are good enough with enough runs, so we will not
calculate region chances numerically.

The tree groups outcomes by label or region, never by coordinates.

### Custom logic: Rust modules

Config covers common rules, and modules cover the rest, such as the value of a poker hand.

- A module is a Rust type that implements the `Module` trait of the engine. It receives state, its
  config parameters and the random source of the engine. It returns a value or a list of effects. It
  can also return a weight for each outcome, or the stacks that a status has left.
- **Common effects stay native.** `set`, `add`, `emit`, `gain` and `move` are not modules. Every
  project uses them, and native ones are faster and get full drop-downs and checks.
- **Built-in modules use the same trait.** `table`, `spatial`, `separate` and `together` ship with
  the engine and have no special access. This proves that the interface is sufficient.
- Config refers to modules by name: `{ module: poker_hand, with: { target: flush } }`.
- **Modules are part of the compiled program.** A project with custom logic includes a small Rust
  crate. The crate registers its modules and calls the shared CLI and server entry point. That gives
  full speed, and the program loads no plugins. Projects without custom logic use the standard `mcb`
  binary.
- A change to a module needs a new build and a Rust toolchain, and a change to config does not. So
  numbers that you want to tune should stay in config, as parameters.
- Modules are trusted code and have no sandbox. Only build projects that you trust.
- A module that picks an outcome gives each one a weight, and the engine rolls. If the module asks
  for random numbers itself, the exact solver reports that only simulation is possible.

We rejected modules that load at run time, for now. Rust has no stable binary interface for native
plugins, and WebAssembly adds setup for no current need.

### Does it entice?

The tool is a sanity check: does a sequence of chances and choices give people a reason to
continue, and with what odds? It cannot measure fun, but it can report warning signs:

| Signal | Question it answers |
| --- | --- |
| Loss margin | Are losses near misses or blowouts? |
| End point by level | Is there a wall, or a steady climb? |
| Runs until first win, and between wins | Does a new player see progress soon enough? |
| Gap between policies | Do good choices matter, or is it luck? |
| Gap between options at a choice | Is the choice real, or is one option always right? |
| Power relative to threshold, by level | Does the player ever feel strong? |
| Runs that see a strong combo | Do moments of excitement happen often enough? |

## Milestone 1: engine and CLI

One commit per step, made only when its check passes.

| # | Step | Done when |
| --- | --- | --- |
| 0 | Rust workspace, `.gitignore`, README, CI (format, lint, test) | CI is green |
| 1 | Load and check of config. JSON Schemas with the project's own names, for editor drop-downs | `tower` loads. Broken fixtures (absent file, unknown name, dangle edge, bad type) each give an error with the file and field. `tower` passes its own schemas, and a wrong event name fails them |
| 2 | Expression parser and evaluator | Unit tests pass. An expression can call a registered Rust function. Unknown names fail at load, not during a run. `mcb validate` reports formula errors by file and field |
| 3 | Runtime: state, `chance`, `effect`, `check`, `call`, `end`, random streams, snapshots | `coinflip` runs. 1 thread and 8 threads match exactly. A resumed snapshot matches the original run |
| 4 | Exact solver: it lists all outcomes and merges equal states | `coinflip` matches a hand calculation. Simulation agrees with the solver within the sample error |
| 5 | Collections, items, statuses, modifiers, events, `draw`. The `Module` trait, for effects and `stacking` | Tests of order, `stacking`, expiry and depth limit pass. `separate` and `together` are modules with no special access. An unknown module name fails at load. A two-item combo gives a hand-calculated score |
| 6 | `choice` nodes, `pick` and `move`, policies, `table` and `spatial` modules for chance nodes | `shop` and `target` run. `spatial` matches the closed-form hit rate for a centred circle, both continuous and banded. A test crate outside the engine registers its own module and runs it from config |
| 7 | Parallel runner, campaigns, metrics, CLI output (text and JSON), progress bar | Win rate has a confidence interval. Reports give quantiles, end reasons, loss margin and runs until first win. `mcb trace` explains one run. `tower` win rates match the exact ones above. A generated large project runs as a stress test, and this file records its speed |
| 8 | Balatro example: economy and shop | Checks in the next section pass |
| 8a | Items with abilities, collections that start with items, draws from a collection and moves of all of one | A `deck` example matches a separate simulation. The solver agrees with hand calculations on piles with copies |
| 8b | Counters that belong to each copy of an item | A charm that acts on every third attack. The Balatro jokers that grow use counters and give the same results as before |
| 9 | Balatro example: poker module and full runs | Checks in the next section pass. We measure the speed (below) |

**Policies in milestone 1:** `random`, and `weighted`, which picks the option with the highest score
from an expression that the project supplies. Greedy players and players that seek synergy are both
`weighted` configs. Lookahead by simulation comes later.

**Speed goal:** 100,000 simplified Balatro runs in under 10 seconds on a laptop. **Met:** they take
about 1 second on 10 threads. On one thread they take 3.5 to 5.3 seconds. The time depends on the
policy. That is about 100,000 runs a second, with 17 to 22 hands in each run.

**Not in milestone 1:** server, UI, a rank of combos, balance targets, plugins.

## The Balatro example

Balatro is a test of the engine: its rules are well documented, and it was not
designed around this tool. It is a **simplified model**, not a clone.

**Included:** 8 antes of 3 blinds, blind rewards, unused-hand income, interest, a
two-slot shop with rerolls, five joker slots, planet upgrades, about 15 jokers.

**Left out:** tarots, spectrals, vouchers, packs, tags, editions, seals, deck
changes, and boss effects beyond the score requirement. A shop slot that rolls a
tarot shows as "not modelled", so the odds for other cards stay right.

**Poker is a Rust module in the example.** It deals from a real 52-card deck. It applies a simple
discard strategy for a chosen target (pair, flush, straight and so on), and scores the hand. Hands
within a round share the deck correctly, and jokers may depend on the cards in play.

### Checks

| Fact | Value |
| --- | --- |
| Base scores of antes 1 to 8 | 300, 800, 2,000, 5,000, 11,000, 20,000, 35,000, 50,000 |
| Blind multipliers | 1x, 1.5x, 2x |
| Blind rewards | $3, $4, $5 |
| Interest | $1 per $5 held before the cash-out, at most $5 |
| Reroll | $5, then +$1 each, reset per shop |
| Joker rarity | 70% / 25% / 5% |
| Shop slot weights (joker/tarot/planet) | 20 / 4 / 4 |
| Level 1 pair of aces, no jokers | (10 + 22) x 2 = 64 |
| 5+ of one suit in 8 cards, no discards | 6.96%, calculated exactly (step 9) |

[The example's README](../examples/balatro/README.md) gives the source of every value. It marks the
few that we inferred or simplified. Most come from one community wiki.

**Steps 8 and 9** needed two additions to the engine, both general. One is `keep`, which lets a draw
add to a collection. The other is notes, with which a module says in a trace what it did. The cards
themselves are two number variables, each a set of 52 bits, so the engine knows nothing of them.

Money, shops, progress and the mix of hands agree with a separate Python simulation of the same
rules, under all five policies of the time. The sale and arrangement of jokers came later, in step
15.

**Hardly any run wins:** at most 3 in 100,000, by the random player, before step 15. The other
policies mostly end at antes 3 to 5. They never swap out a joker, never choose a hand to suit their
jokers, and do without the parts left out above. Step 15 asks how much a better player changes this:
see [a better player](#a-better-player).

**The reports give the win rate, but it is not a check.** It depends on the policy and on the parts
left out. So it will not match the win rates of real players.

Use facts and rules only, described in our own words. Use no art, code or card text from the game. A
note in the README says that the example is unofficial.

## Milestone 2: aggregate view

`mcb serve <project>` starts a local server and prints an address. The page shows what `mcb run`
reports, plus three new things: the enticement signals, a test of each choice, and a rank of combos.
All three are also CLI commands or part of `run`, so the app adds no calculation of its own.

### Pages

| Page | Shows |
| --- | --- |
| Choices | For each choice node, how often each option was available and taken, and the option test |
| Metrics | One metric at a time: distribution, quantiles, split by group or outcome, policies side by side |
| Choices | For each choice node, how often each option was available and taken, and the option test |
| Combos | The ranked pairs, with their single effects, and how often normal runs hold both |

Every page has the runs, campaign length, seed and policies at the top. You edit in your own editor.
The page reads the files again before each job, and shows config errors by file and field. It marks
results as out of date after a file changes. It keeps results in memory only. A comparison before
and after an edit remains in milestone 4.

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

Every field is optional. The page leaves out a signal without its field, and says which field would
add it.

| Signal | How the engine calculates it |
| --- | --- |
| Loss margin | The distribution of `margin` in runs that did not win, and the share that were near misses |
| Wall | For each value of `progress`, the share of runs that reached it and ended there without a win |
| Runs until the first win, and between wins | As now, plus the wait after each win. Waits cut off by the end of the campaign count as "longer than this", not as missing |
| Gap between policies | Each pair's difference in win rate and mean `progress`, with an interval |
| Power by level | `power` for each group |
| Options, combos | From the two tests below |

The page shows signals beside the question that they answer, **without a good or bad verdict**.
Limits that pass or fail belong to milestone 5.

### Is a choice real?

A policy may take an option often, and runs that took it may do well. Neither shows that the option
is good: strong runs may only take it more. So `mcb options` tests it directly:

1. Play normal runs. From each run, pick at random one visit to each choice node that had a real
   choice there. A real choice has at least two different options.
2. From that moment, try every available option, then let the policy finish the run.
3. Report what each option gives on average, compared with the choice of the policy. Report also how
   often each option came out best.

Every option continues with the same random numbers, which makes the differences less noisy. These
are not the numbers of the run that had the moment. A run that goes well has more visits to pick
from. So the picked visit says something about how that run continued, and its own numbers would
make every average wrong. Fresh numbers know nothing of it.

"Best" in a single continuation is partly luck, so the averages are the main result. At a `pick`
node the options are the items and a pass. Results depend on how well the policy plays afterwards,
so the reports always show them per policy.

On `tower` the results agree with a separate Python model, which calculates the exact value of each
option at a moment. On `balatro` it already points at step 15. By `blinds_beaten`, `saver` would
gain about 2.3 blinds if it always bought `abstract_joker` when it could. It does so about a third
of the time.

### Combos

`mcb combos` ranks pairs by *injection*. For items A and B it plays the same runs four times, and
grants A, B, both or neither. It reports `both - A - B + neither`: what the pair adds beyond the two
separate effects.

- **The measure:** win rate or the mean of any `run_end` metric. Balatro needs `blinds_beaten`,
  because almost no run wins.
- **The place:** a `combos` block in `project.yaml` gives the collection that receives the items. It
  also gives a tag that limits which items to try. Optionally, it gives the node at which the run
  gets them. The default is the start of the run.

  If the collection may lack room, the report leaves out all four runs or none. Otherwise the
  comparison would not be fair.
- **Shared runs:** the runs with neither item serve every pair, and those with one serve every pair
  that has it. So 105 pairs of 15 items take 121 sets of runs, not 420.
- **The pairs to keep:** half from each end of the screen. When we kept the pairs furthest from 0,
  this hid every real combo of `balatro` under `random`. Strong jokers overlap, so 111 of 120 pairs
  are below 0, and the ten strongest of those filled the list.
- **Two stages:** screen every pair with few runs, then measure the best again with many runs and a
  different seed. The report gives only the second numbers, because luck flatters the top of a noisy
  rank list. Intervals allow for the number of pairs in the second stage.
- **How often it happens:** the share of normal runs that hold both items at once.
- **Limits:** granted items take up slots and raise no "bought" event, and the screen can miss a
  weak combo. The report states the smallest effect that the screen would probably find. It tries
  only pairs, and that includes pairs that hurt each other. Each run is the first run of a new
  player. The carry from one run to the next is a question for the graph [between
  runs](#between-runs).

On `tower`, every pair agrees with a separate Python model that calculates each combo exactly. Over
150 seeds and four measures, all the intervals of a policy were right at once 95.7% of the time.
After a screen with `--top 4`, the number was 95.7% again. The screen missed 1.4% of the pairs
beyond what it "could miss".

The strong pair is `loaded_dice` + `glass_blade`, by design, for `random` and `big_spender`. For
`combo_seeker` it adds only 2.7 points, and the exact model agrees. We do not yet know why.

On `balatro`, measured by `blinds_beaten`, most pairs of jokers are worth less together than apart.
Two strong jokers overlap, and a run can only go so far. The pairs that do work point at step 15.
`abstract_joker`, which grows with the jokers that you hold, gains from almost any partner. With
`constellation` it adds about 2 blinds for `saver`, yet the runs of `saver` hold both only 7% of the
time. For `random`, `abstract_joker` + `bull` added 1.6 blinds, before it could sell.

`balatro`'s `mcb combos` with the defaults plays 4,070,000 runs for its five policies. It takes 31
to 33 seconds in release on 10 threads, about 130,000 runs a second. `tower`'s takes 0.3 seconds.
With `informed`, the sixth policy from step 15, `balatro`'s takes 45 seconds.

### A better player

**The question.** Hardly any `balatro` run wins. From experience of the real game, a player who
plays well survives antes 1 to 5. That player needs an OK build for ante 6 and a good one to beat
ante 8. Most of their runs end at ante 7 or 8. The policies of the example fall well short: the best
reaches ante 6 in 3.5% of runs.

Real players learn which jokers to keep, so step 15 tests the player, not the rules. The score
rules, blind targets and the shop stay as they are. If a better player still falls short, we report
the gap, and the designer decides whether to change the rules.

**What a first look found.** These numbers come from scratch copies of the project, before the build
of any of this:

- A policy buys jokers in the order that `mcb options` ranks them, and digs for flushes. The share
  that reaches ante 5 goes from 31% to 50%. The share that reaches ante 6 stays at about 4%.
- `constellation` looks bad to `flush_builder`, by -0.55 blinds, only because that policy buys no
  planets except jupiter. The tool measures an option by how the policy plays afterwards. So an item
  that needs a different follow-up looks worse than it is.
- Some runs start with the five best jokers, held in the order of purchase. They reach ante 8 1.4%
  of the time. With the multipliers moved to the end, they reach it 14.7% of the time, and 2.7% win.
  Jokers score from left to right, and the model cannot change their order.

So even a perfect start rarely wins: the ceiling seems to lie in the rules. Step 15 measures this properly.

**What the player gains.** These are moves that the real game allows and that the model left out:

- **A sale of a joker** for half its cost, rounded down, at least $1. The offer is only in the shop.
  It needs every joker slot full and a joker on offer. So a policy can make room for a better one. A
  sale only for the money is not part of this.

  The joker goes to a `sold` collection, which does not react to events. A later shop can offer it
  again as a fresh copy.
- **An order for the jokers:** the player may move the multipliers to the end, and they keep their
  order. This is possible after a purchase of a joker that is not a multiplier, while the player
  holds one. The jokers that multiply the mult have the tag `x_mult`.

The five policies there already never sell and keep the order bought, so their numbers do not
change. `random` may now do either, so its numbers move a little.

**Two general additions to the engine:**

- `highest(c, 'attr')` and `lowest(c, 'attr')`: the largest or smallest value of an attribute or
  counter. It covers the items of a collection that have it. The result is 0 if no item has it.
- `move: all` takes an optional `if`, a condition on `item`: only the items for which it is true
  move. With an `if`, `from` and `to` may be the same collection, which moves those items to its
  end.

**The `informed` policy** plays like a player who has learnt from the tool:

- **It buys by worth:** each joker has a `worth` attribute, its value to this policy. `mcb options`
  measured it, and later measurements refine it. `worth` is the player's opinion, not a rule of the
  game.
- **It keeps the right jokers:** with full slots, an offer may be clearly worth more than its
  weakest joker. It then sells that joker to buy the offer.
- **It arranges its jokers**, multipliers last.
- **It buys planets for its hand**, and every planet once it holds `constellation`.
- **It plays to suit its jokers:** it digs for the hand its jokers favour.

We measure each skill alone and with the others, against the target above. The measures are the
share of runs that reach each ante, wins and blinds beaten. We also measure the ceiling: runs that
start with the best jokers.

**Results** (20,000 runs of each, seed 1). The ladder adds one skill at a time, in an order in which
a player might learn them. To reach ante 6, a player must survive ante 5:

| Player | Ante 4 | 5 | 6 | 7 | 8 | Wins | Blinds beaten |
| --- | --- | --- | --- | --- | --- | --- | --- |
| `flush_builder` | 77.5% | 31.3% | 3.5% | 0.1% | 0% | 0% | 10.21 |
| + buys by worth | 89.8% | 43.0% | 1.7% | 0% | 0% | 0% | 11.04 |
| + every planet with `constellation` | 92.2% | 49.6% | 3.8% | 0.2% | 0% | 0% | 11.40 |
| + multipliers last | 92.9% | 54.2% | 7.4% | 0.6% | 0% | 0% | 11.71 |
| + sells to make room | 96.4% | 89.0% | 47.3% | 12.7% | 1.7% | 0.20% | 14.56 |
| + digs for its jokers' hand: `informed` | 96.6% | 89.0% | 46.8% | 12.5% | 1.6% | 0.19% | 14.55 |
| `informed`, with the best five jokers in order at the start | 99.8% | 97.1% | 87.6% | 55.7% | 14.5% | 2.70% | 18.01 |

- **The key skill is to keep the right jokers.** Without sales, `informed` reaches ante 6 in 8.9% of
  runs. With them, the number is 47%. A policy that buys everything with some value fills the slots
  early. Only a sale frees them for the rare jokers that arrive later. The designer expected real
  players to learn this.
- **Order matters in a good build.** Without it, `informed` reaches ante 8 in 0.5% of runs, not
  1.6%.
- **A dig to suit its jokers adds nothing.** `informed` almost always holds more flush cards than
  pair cards.
- Under `informed`, its own purchases are close to the best. No joker beats its choice by more than
  0.03 blinds. In `mcb combos`, no pair of jokers adds more than noise.

**The answer.** The player was most of the problem below ante 6, and the rules are the problem above
it. A better player survives antes 1 to 4 in 89% of runs, ante 5 in about half of those, and wins
0.2% of runs. The target asks for most runs to reach ante 7 or 8. Even the best five jokers, held
from the first blind, win only 2.7%.

Their median hand grows only about 3 times from ante 1 to ante 8, from about 9,000 to 27,000. The
blinds grow 167 times. In this model little grows during a run but planets, and the shop is their
only source. That is consistent with the parts left out: packs, tarots, vouchers, and the many
jokers of the real game that grow.

The designer chooses which of those to add. That choice waits until the tools are complete: the
milestones below come first.

**What was awkward to use:**

- `mcb options` values an item by how the policy plays afterwards. So we had to measure `worth`
  under `informed` itself, from guesses at the start.
- We copied the worths by hand from the report into `items.yaml`. A policy cannot name an item, so
  its opinion has to be an attribute of the items. It finds `constellation` by its counter:
  `sum(owned, 'x_mult') > 0`.
- There is no way to switch off one skill of a policy. For the ladder and the variants without each
  skill, a script wrote 16 policies into a scratch copy. The ceiling needed another copy with a
  different start.
- You cannot state the target in the tool. A script calculated the share that reaches each ante from
  `ante_reached`.
- Hand scores by ante come only from runs that got that far, so they flatter the later antes.

**`random` changed.** It now also sells and arranges at random. It reaches ante 5 in 1.4% of runs
instead of 8.1%. It beats 5.1 blinds instead of 5.65, and won none of 100,000. Its best pair is now
`golden_joker` + `bull`, +0.30 blinds.

The other four policies never sell and keep the order of purchase, and their results did not change.

### Technical choices

| Part | Choice | Reason |
| --- | --- | --- |
| Server | `axum`, in `crates/server`, started by the shared CLI entry point | Projects with their own modules get `serve` with no extra code |
| Access | Listens on 127.0.0.1 only, and rejects requests from other sites | A web page you visit must not be able to reach it |
| Long jobs | One at a time, with a progress bar and a cancel button. The page asks for progress | A job already uses every core. The engine needs a way to stop early |
| Types | `ts-rs` makes TypeScript types from the Rust ones. CI fails if they are stale | The two sides cannot drift apart |
| Charts | Our own small SVG components, in Mantine's colours | Histograms need bars at their values, with gaps where there are no values. Chart libraries built around categories do this badly. We can still add Mantine Charts for a chart that suits it |
| Statistics | All in the engine | One implementation, usable from the CLI and checked by tests |
| Built files | The Rust build embeds them if `web/dist` exists. Otherwise `serve` explains how to build them | Work on the engine never needs Node |

React Flow is not necessary until the graph canvas of milestone 4: the tree is an outline.

### Steps

| # | Step | Done when |
| --- | --- | --- |
| 10 | Server: `mcb serve`, project details, jobs with progress and cancel | The served report equals `mcb run --json` for the same seed. A cancel stops within a second. The server refuses requests with a foreign `Host` or `Origin`. A broken config gives its errors and recovers after the fix |
| 11 | Web app: Overview and Metrics, embedded built files, CI for the web code | `tower` and `balatro` show the same numbers as the CLI. A browser test loads the page, runs a job and reads a result. Light and dark both work |
| 12 | Signals, in the engine, the CLI and Overview | `tower` matches the exact solver where it applies, and a separate simulation elsewhere. The wait between wins matches the known distribution of a coin, short campaigns included |
| 13 | Choices: option counts and `mcb options` | A small model with a known best option gives the calculated difference. On `tower`, options match the values of the exact solver from the same moments. `mcb run` is no more than 3% slower |
| 14 | Combos: `mcb combos` and its page | `tower` pairs match exact values from the solver. A made-up model has one planted combo among items that do nothing together. That combo ranks first, and the intervals of the others hold 0 about as often as they should. `balatro` finishes, and this file records its time |
| 15 | A better player for `balatro`: `informed`, with sales, an order for jokers and two new formula functions | We measure each of its skills alone and together against the target in [a better player](#a-better-player). That section records the answer, and what was awkward to use |

Steps 10 and 11 come first so that there is something to look at early. The later steps each
add a command and its page together.

**Not in milestone 2:** the tree, edit functions, saved results and before/after comparison. Also
not pass/fail limits, combos of three or more, or use over a network.

## Milestone 3: tree view

The pages so far say how often runs end each way. The tree says how they got there: the graph
unrolled under one or more policies, opened a branch at a time. It is never built whole.

### What the tree is made of

- **A run is a path of steps.** Each node with more than one way out adds a step. The step depends
  on the node. It is the outcome of a `chance` node, or the option of a `choice`. For a `pick` it is
  the item or pass. For a `draw` it is the items, as a set in any order. For a `check` it is the
  case, and for a `call` the outcome.

  Effects add none, even when a module rolls dice inside one. That random result shows in the steps
  that follow, as with the shuffle of `balatro`.
- **A node is the runs with one path so far.** Its children are the different next steps of those
  runs. Where all runs take the same step, nothing branches. The line has that step, so a chain of
  certain steps takes one line.
- **Subgraphs start as folds.** A `call` is then one step, with the name of the outcome of its
  subgraph. Nothing inside it is a step. You can unfold any subgraph, which puts its steps in place.
  As a fold, the tree of `balatro` is one line per blind, beaten or lost. With `shop` unfolded, it
  shows the purchases.
- **The runs at a node can be in different states.** Runs that share a path can hold different
  things. A folded shop or a shuffled deck can cause this. The numbers of a node then cover all its
  runs.
- **Several players in one tree.** You can choose any number of policies. Each plays the same run
  numbers with the same seed. The tree merges their paths by the names of their steps. So a line
  belongs to every policy that took it. Each line shows the numbers of every chosen policy, and "not
  taken" for a policy with no run there.

  That shows where players of different skill part ways, and what it is worth to each of them.
- **One run, from the start.** The tree of a campaign, or of a graph between runs, comes later.

### Numbers on every node

| Number | How the engine calculates it |
| --- | --- |
| Chance of this step | Its runs out of its parent's, with an interval and the count: "62% (61–63), 6,210 of 10,000" |
| Chance of arrival here | Its runs out of all of them, the same way |
| What follows | The share of each outcome and the mean of each `run_end` metric over its runs, with intervals. The `progress` signal is first |
| State here | Each variable's value if all runs agree, else its mean and range. For each collection, the held items and the number of runs with each |

The engine gives every number for each chosen policy. It calculates the differences between two
policies, with intervals, as on the Overview. The runs are those of `mcb run` with the same seed and
number of runs. So the ends of the tree add up to its results exactly. More runs make a rare branch
more certain. The tree adds them everywhere, so that every count stays a share of the same runs.

**Exact where it can be.** Where all the runs at a node are in one state, the engine calculates the
exact chances of its children. It follows every way to the next step, as `mcb exact` does. The list
also has the children that no run took, with their chance and no runs. A chance of arrival here is
exact if every step before it is exact. What follows is exact where the solver finishes within a
limit of states. A module that rolls its own dice, or too many states, leaves the chances as
samples, and the node says why.

### How to find the way

- **N others.** Children are in order of chance. Each child counts with its highest chance among the
  chosen policies. The tree shows the most likely ones, eight at most. It stops when they hold 90%
  of the parent's runs for every policy. The rest are one line, "12 others, 4%", which opens into
  the full list.

  The tree shows a single last child instead of a count.
- **A search by name** finds steps by node, outcome, option or item, such as `the_duo`.

  **A search by formula** finds the first step with a true formula. An example is
  `gold >= 20 and ante <= 3`. Either one plays every run once. It then opens the paths to what it
  found, most likely first. For each policy it gives the share of runs that found it.
- **Pinned paths.** A pinned node stays open while others close, and you can show pinned nodes side
  by side. The address of the page keeps the pins, by name, so they survive a reload and an edit. A
  pin whose path no longer occurs says so.
- **What if.** At a choice of the policy, the tree lists the options that it did not take, in grey.
  A click on one plays the runs of the node again with that option there. Each policy chooses from
  then on. The rest of each run keeps its own random numbers as far as it can. So luck does not
  drown the difference from the policy's own choice.

  You cannot force chance outcomes: that would be a choice of your luck.

### Command and page

`mcb tree <project>` prints the tree, open to a depth (default 3), as text or JSON. It takes
`--policy` once or more (every policy if left out) and `--runs` (default 10,000). It also takes
`--seed`, `--depth`, `--open` with a path of steps and `--unfold` with a graph. Later it also takes
`--search`, `--find` and a path that ends in an option that the policy did not take.

The **Tree** page sits beside the other four, with the same settings row and out-of-date marks. You
choose policies with a multi-select, the first one by default. The tree is an outline on the left,
like a file explorer. Each line has a bar for each chosen policy, in the colour of that policy, with
its chance and count beside it. The colour stays the same while you add or remove other policies. A
legend is above.

The numbers of the chosen node are on the right, and search and pins are above. It should take under
half a second to open a node of `balatro` at 10,000 runs.

### How it works

- The engine keeps the end and `run_end` metrics of each run. For 10,000 runs of `balatro`, this is
  under a megabyte for each policy. A tree of several policies costs each of them what a tree of one
  does.
- A node keeps the numbers of its runs. The seed and the number of a run fix it. So to open a node,
  the engine plays its runs again from the start to their next step. It keeps the snapshots from
  there, within a memory limit, so that the children can continue from them instead.
- Exact chances use the method of the solver: it follows every outcome and merges equal states.
- The server keeps the trees of the current settings in memory, like its other results.

### Steps

| # | Step | Done when |
| --- | --- | --- |
| 16 | `mcb tree`: steps, branches and chains, folds, "N others", counts and intervals, what follows, state here, for one policy or several | On every example, the ends add up to those of `mcb run` exactly. On `tower`, the interval of each branch holds the exact chance about as often as it should. As a fold, the chain of blinds of `balatro` gives the same distribution of `blinds_beaten` as `mcb run`. With several policies, the numbers of each one equal its tree alone, and the merged tree has its lines. This file records the time to open a `balatro` node, with one policy and with all six |
| 17 | The Tree page: outline, numbers, choice of policies, unfold, more runs | It shows the numbers of `mcb tree --json`. When you add or remove a policy, the others keep their colours. A browser test opens three levels and unfolds a subgraph. Light and dark both work |
| 18 | Exact where the runs share a state | On `tower` and `coinflip`, every chance in the first levels equals a separate Python calculation. What follows equals the result of the solver from the state of each node. A module with dice stays sampled and says so |
| 19 | Search and pinned paths, in the command and the page | A formula search finds the same share as a metric that records the same thing. A name search finds a planted item at its known chance. Pins survive a reload and an edit, and a lost pin says so |
| 20 | What if, in the command and the page | On `tower`, take a node with exact numbers. A forced option there gives the numbers of the solver. A force of the policy's own option gives exactly the node's own numbers |

**Step 16, measured.** We ran 10,000 runs of every policy. The ends of the tree equal those of
`mcb run` exactly, for all six policies of `balatro` and all three of `tower`. So does the whole
distribution of `blinds_beaten` of `balatro`, counted from the beaten blinds of each path. Over
1,000 seeds, the 95% intervals of `tower` held the exact chance 95.1% of the time. The record of
steps costs a plain `mcb run` nothing measurable. Times for `balatro` at 10,000 runs, as a fold, in
seconds:

| | One policy | All six |
| --- | --- | --- |
| The play of the runs | 0.17 | 0.64 |
| Open the start | 0.01 | 0.08 |
| Open a node 12 blinds deep: from the start / from its parent | 0.12 / 0.03 | 0.57 / 0.07 |
| Open a node 20 blinds deep: from the start / from its parent | 0.15 / 0.003 | 0.61 / 0.003 |

The engine opens a node from the snapshots of its parent when it has them. This is the usual case
when you open a tree one level at a time.

**Step 17, measured.** The Tree page shows the numbers of `mcb tree --json`. The browser test
compares every line that it opens, and the side panel, with the output of the command. It uses the
same settings, on `balatro` and `tower`. A policy keeps its colour when you choose or drop others.
The colour comes from its place in the list of the project.

The page can make a tree again, with more runs, other policies or another unfolded graph. It then
opens again the lines that were open, where they still occur. The tables of the panel have a row for
each policy under each number, so they never scroll sideways.

A `call` with a single `next` is no step as a fold, so its line has no unfold button. You unfold
such a graph, as the `shop` of `balatro`, from the settings. Times through the server, release
build, `balatro` at 10,000 runs, as a fold, in seconds:

| | One policy | All six |
| --- | --- | --- |
| Make the tree | 0.07 to 0.19 | 0.61 |
| Open the start | 0.01 | 0.06 |
| Open a node 12 blinds deep, one level at a time: slowest open | 0.03 | 0.12 |
| The same node, opened cold | 0.05 to 0.11 | 0.49 |

The server keeps only one tree in memory: the newest one. It opens at most one node at a time.

**Step 18, measured.** A separate Python calculation gives the chance of every path of `tower` and
`coinflip`. The exact chances of the tree equal it at every node that has them: 104 nodes and
policies of `tower` and 38 of `coinflip`. The largest difference is 1.5e-15. The sampled numbers
of every example are the same as before, and `mcb exact` gives the same output.

The tree follows the states of each policy from the start. It merges states that differ only in
their number of steps, and keeps the largest. This changes no chance unless a run can reach the
step limit, and then the tree keeps them apart again. The states of `tower` still grow fast,
because a fight leaves its variables behind. At the default limit of 200,000 states, `random` has
exact numbers at 34 of its 46 nodes, and the three policies at 126 of 138. With `--most 2000000`,
all nodes have them, in 13.8 s. What follows is seldom exact on `tower`: from the start, it needs
more than 5,000,000 states. On `target`, the start is exact and the shot is not, because
`spatial` rolls dice. On `balatro`, nothing is exact, because of the deal. Times through the
server, release build, 10,000 runs, in seconds:

| | One policy | All of them |
| --- | --- | --- |
| `tower`: open the start | 0.003 | 0.007 |
| `tower`: open a node 3 deep, one level at a time / cold | 0.046 / 0.048 | 0.067 / 0.085 |
| `tower`, `fight` unfolded: open a node 10 deep, one level at a time / cold | 0.042 / 0.044 | 0.046 / 0.050 |
| `balatro`: open a node 12 blinds deep, cold | 0.09 | 0.49 |

The exact numbers add about 0.04 s to each open on `tower`, mostly for the solve of what follows.
They add nothing measurable on `balatro`.

**Step 19, measured.** A separate Python calculation gives the exact chance of the first find at
each path of `tower`. It does this for all five items and three formulas, under all three policies.
The 95% intervals of the search hold it for all 24 totals, and for 161 of the 164 totals and paths
together. A formula search and a `run_end` metric of the same formula find the same runs exactly. A
name search finds an item that a folded graph grants with chance 7/16, at that chance.

A search for an item finds the runs where any collection holds it. On `tower`, a shop leaves the
items that a run did not buy in `offers` until its next draw. So `lucky_coin` finds the runs that
were offered the coin: 46% of the runs of `random`. So a search for an item also gives a share for
each collection that held it, with its own paths. For `lucky_coin` under `random`, `owned` has 23%
and `offers` has 26%. Against the same Python calculation, the 95% intervals hold the exact chance
for 233 of 240 totals and paths, anywhere and in `owned`. At 1,000,000 runs, the one total outside
falls inside too. A run of an item search goes on until each collection has a find. This makes a
search for a `balatro` item about 40% slower. Times through the server, release build, 10,000 runs,
before that change, in seconds:

| | Make the tree | Search by name | Search by formula |
| --- | --- | --- | --- |
| `tower`, one policy | 0.048 | 0.002 | 0.002 |
| `tower`, all three | 0.069 | 0.006 | 0.007 |
| `balatro`, one policy | 0.075 | 0.055 | 0.041 |
| `balatro`, all six | 0.665 | 0.479 | 0.224 |

**Step 20, measured.** No node of `tower` at a choice has one state, so the test takes the node
before the first choice. Its 11 states differ only in what the next fight resets. A separate Python
calculation gives what follows from there with each option forced, under all three policies. At
100,000 runs, the 95% intervals of the forced nodes hold it for all 24 shares and means. The paired
change of `win` and `floor_reached` holds the exact change in all 12 cases. For `big_spender`, a
forced `train` changes `win` from 14.05% to 9.99%. The change is -4.03 points (-4.28 to -3.78),
narrower than two intervals that are apart. Over 200 seeds at 2,000 runs, the interval of the forced
win holds the exact share 193 times. A force of the policy's own option gives the node of that
option exactly, with every change 0. What follows a forced node of `tower` needs `--most 5000000`,
as the node of its own option does. The untaken lines cost nothing measurable when you open a node
of `balatro` (the table of step 16). A forced node of `balatro` with `shop` unfolded opens in 0.01 s
with one policy and 0.03 s with six.

**Not in milestone 3:** trees of campaigns, groups of runs by a formula, and edit functions.

## Later milestones

**Agreed: the command comes first.** Each later milestone ships as `mcb` output and JSON first. It
gets a web page only where clicking around pays off, as for the tree. The current page stays, and no
low-code builder replaces it. Files stay editable in the editor with the schema. A page can reload
when a file changes. For a quick look at results, a tool outside this repo can read the JSON or CSV.

<!-- The numbers are milestone numbers, so this list starts at 4. -->
<!-- markdownlint-disable MD029 -->

4. **Edit functions:** graph canvas, item and event forms, save to files, before/after comparison.
   Node positions live in a separate layout file. By the rule above, the canvas and the forms come
   only if editing in the editor is not enough. The before/after comparison comes first.
5. **Balance targets:** pass/fail rules, then possibly automatic adjustment.
6. **Skill ladder:** policies in a declared order, from a new player to an expert. A policy can
   switch skills on and off. The report gives what each rung adds. It also gives how much of the
   result of a run is skill and how much luck. With the graph [between runs](#between-runs), it
   shows the reward over a campaign for a player who climbs the ladder. We built the ladder of step
   15 by hand.

### Between runs

**Agreed: this comes after the tree view (milestone 3).** The tree is a tool. This is another target
for the tools that exist: the same commands and pages, aimed at a different graph. The details below
are still a proposal. Today a campaign only repeats the run, and you cannot model anything between
two runs. The idea is one graph for the events within a run and another for the events between runs.

- **A second graph, of the same node types.** An optional graph between runs, in which one node
  plays a run. Its outcomes lead on: to a choice of what to unlock, a harder difficulty, or an end.
  A campaign of today is such a graph with a single loop. The engine needs no new type of logic, and
  an unlock becomes an ordinary choice.
- **Separate reports, but one play.** Each graph has its own report, and its own test of options and
  tree. Between runs the measures are runs until the first win, runs played, and what the player
  unlocks. But the tool must really play the runs inside. Unlocks change their odds, and their ends
  decide what the player can unlock. Draws from a table of earlier results would be faster, but
  wrong as soon as something carries over.
- **Players who stop.** A node could give the chance that a player stops. An example is after three
  blowouts in a row. This is close to the main question: do players want to continue? The chance is
  the assumption of the author, so the report must say so.
- **What it settles.** `mcb options` cannot yet say what a choice does for later runs. Within a run
  that stays so, on purpose. Choices between runs get a test that plays the rest of the campaign.

<!-- markdownlint-enable MD029 -->

## Main risks

| Risk | Response |
| --- | --- |
| Effects are too limited for combos of interest | Steps 5 and 8 test this before any UI exists |
| The config language grows into a full program language | New operations need two unrelated examples that use them |
| Weak policies make good items look bad | Always compare several policies. Add lookahead if needed |
| Custom modules put off designers who do not write Rust | Keep common rules in config. Add useful general modules to the built-in set |
| Simulation is too slow for a rank of combos | Measured at step 9: about 100,000 Balatro runs a second. Screen pairs with few runs first |
