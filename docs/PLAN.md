# mcbuilder plan

mcbuilder is a general tool for modelling games of chance and choice. You author
a small graph of events. The tool simulates it many times, then shows the results
as an explorable probability tree and as aggregate statistics.

Status: **milestone 1 approved, in progress.**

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
crates/server     local HTTP API; reads and writes project files   (milestone 2)
web/              Vite + React + TypeScript + Mantine + React Flow (milestone 2)
examples/         coinflip, shop, target, balatro (balatro includes a Rust module crate)
projects/         gitignored; optional home for private projects
```

A project is any folder containing `game.yaml`, so private projects can live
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
| Status | Like an item, but expires after a set number of a named event, such as 2 x `round_end` |
| Modifier | Reacts to an event: `event`, optional `if`, then `do` |
| Node | `chance`, `choice`, `effect`, `check`, `call` (run a subgraph) or `end` |
| Module | Named Rust logic, built in or supplied by the project; callable from effects, modifiers, chance nodes and policies |
| Policy | Scores the available options at each choice node |
| Metric | Value recorded at the end of a run or at a named event |

### Config sketch

```yaml
# game.yaml
version: 1
start: main
include:
  state: state.yaml
  items: items.yaml
  graphs: [graphs/main.yaml, graphs/shop.yaml]
  policies: policies.yaml
  metrics: metrics.yaml
```

```yaml
# items.yaml
- id: lucky_coin
  tags: [luck]
  attrs: { cost: 4, rarity: common }
  modifiers:
    - event: score
      if: "count(owned, 'luck') >= 2"
      do: [{ set: mult, to: "mult * 2" }]
```

```yaml
# graphs/shop.yaml
id: shop
entry: stock
nodes:
  stock:
    type: chance
    draw: { pool: items, count: 2, weight: "rarity_weight(item)", into: offers }
    next: buy
  buy:
    type: choice
    options: { from: offers, if: "item.cost <= money", pass: leave }
    do: [{ add: money, by: "-item.cost" }, { move: item, to: owned }]
    next: buy
  leave: { type: end }
```

This is the intended shape. Step 1 settles the exact schema. `rarity_weight` stands
for a lookup table declared by the project.

### Decisions that are costly to change later

- **Randomness appears only in chance nodes and modules**, never in
  expressions. Modules must use the engine's random source, so runs stay
  reproducible.
- **Random streams are keyed by seed, run, node and visit count**, not taken from
  one sequence per run. Editing one item then disturbs unrelated rolls less, which
  makes before/after comparisons less noisy.
- **Modifier order is defined:** collection order, then order within the item.
  Events raised by modifiers have a depth limit; exceeding it is an error.
- **Snapshots:** state, position and visit counts can be saved and resumed. The
  tree view depends on this to simulate onwards from any node.
- **Formulas in YAML stay small; Rust modules have no such limit.** An expression is
  a one-line formula in config, such as `"mult * 2"`. The built-in language has
  arithmetic, comparison, logic, lookup tables, `min`, `max`, `floor`, `count` and
  `sum`, with no loops or functions defined in YAML. Anything more is a Rust module.
  Modules that use no randomness can be called from an expression like any other
  function: `"poker_rank(hand) >= 5"`. Names are checked once, at load.
- **Every loop is bounded** by a per-run step limit. Hitting it is a reported error,
  not a silent loss.
- **YAML keys avoid `on`, `yes` and `no`,** which some parsers read as booleans.
  `serde_yaml` is archived, so step 1 picks a maintained parser.
- **Notes go in `note:` fields.** The UI will rewrite config files, and YAML
  comments would be lost.

### Choosing a target, then sampling around it

Many games share one pattern: pick a target, then chance decides what you get.
Aiming at a board and playing towards a flush are both examples. Two built-in modules cover it:

- `table`: a weighted outcome table for each target.
- `spatial`: an aim point plus random spread, resolved to a region. Regions are
  circles, polygons and ring sectors. Policies choose from a grid of aim points.
  Spread is a shape, not one number: an outline (which may be irregular), a size,
  an involuntary drift, and how hits are distributed inside. That distribution is
  either continuous (denser towards the centre) or banded (nested rings, each with
  a stated probability). All of these are
  ordinary state, so items and statuses can change them.

The tree groups outcomes by label or region, never by coordinates.

### Custom logic: Rust modules

Config covers common rules; modules cover the rest, such as evaluating a poker hand.

- A module is a Rust type implementing the engine's `Module` trait. It receives
  state, its config parameters and the engine's random source, and returns a value,
  a list of state changes, or an outcome label.
- **Built-in modules use the same trait.** `table` and `spatial` ship with the
  engine and have no special access, which proves the interface is sufficient.
- Config refers to modules by name: `{ module: poker_hand, with: { target: flush } }`.
- **Modules are compiled in.** A project with custom logic includes a small Rust
  crate that registers its modules and calls the shared CLI and server entry point.
  That gives full speed with no plugin loading. Projects without custom logic use
  the standard `mcb` binary.
- Changing a module needs a rebuild and a Rust toolchain; changing config does not.
  Numbers to be tuned should therefore stay in config, passed as parameters.
- Modules are trusted code and are not sandboxed. Only build projects you trust.
- A module may list its possible outcomes. Without that list, the exact solver
  reports that the model can only be simulated.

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
| 1 | Config loading, validation, JSON Schema export for editor completion | Broken fixtures (missing file, unknown name, dangling edge, bad type) each give an error naming the file and field |
| 2 | Expression parser and evaluator | Unit tests pass; a registered Rust function can be called; unknown names fail at load, not during a run |
| 3 | Runtime: state, `chance`, `effect`, `check`, `call`, `end`, random streams, snapshots | `coinflip` runs; 1 thread and 8 threads match exactly; a resumed snapshot matches the original run |
| 4 | Exact solver: enumerates outcomes and merges equal states | `coinflip` matches a hand calculation; simulation agrees with the solver within sampling error |
| 5 | Collections, items, statuses, modifiers, events | Ordering, expiry and depth-limit tests pass; a two-item combo gives a hand-calculated score |
| 6 | `choice` nodes, policies, the `Module` trait, `table` and `spatial` modules | `shop` and `target` run; `spatial` matches the closed-form hit rate for a centred circle, both continuous and banded; a test crate outside the engine registers its own module and runs it from config |
| 7 | Parallel runner, campaigns, metrics, CLI output (text and JSON), progress bar | Win rate has a confidence interval; quantiles, end reasons, loss margin and runs until first win are reported; `mcb trace` explains one run |
| 8 | Balatro example: economy and shop | Checks in the next section pass |
| 9 | Balatro example: poker module and full runs | Checks in the next section pass; speed is measured and recorded here |

**Policies in milestone 1:** `random`, and `weighted`, which picks the option with
the highest score from a project-supplied expression. Greedy and synergy-seeking
players are both `weighted` configs. Lookahead by simulation comes later.

**Speed goal:** 100,000 simplified Balatro runs in under 10 seconds on a laptop.
This is a goal, not an estimate; step 9 measures it.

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

| Fact | Value | Source status |
|---|---|---|
| Blind multipliers | 1x, 1.5x, 2x | Confirmed online |
| Ante 1 and ante 8 base | 300 and 50,000 | Confirmed online |
| Antes 2 to 7 base | 800, 2,000, 5,000, 11,000, 20,000, 35,000 | From memory; verify |
| Blind rewards | $3, $4, $5 | One secondary source |
| Interest | $1 per $5 held, at most $5 | One secondary source |
| Reroll | $5, then +$1 each, reset per shop | Confirmed online |
| Joker rarity | 70% / 25% / 5% | One secondary source |
| Shop slot weights (joker/tarot/planet) | 20 / 4 / 4 | From memory; verify |
| Level 1 pair of aces, no jokers | (10 + 22) x 2 = 64 | From memory; verify |
| 5+ of one suit in 8 cards, no discards | 6.96% | Calculated exactly |

Step 8 must verify the "from memory" rows and the single-source rows before using
them. The secondary source has mistakes elsewhere: it gives two bosses the same
suit effect. Each value in the example config records where it came from.

**Win rate is reported, but is not a check.** It depends on the policy and on the
parts left out, so it will not match real players' win rates.

Use facts and rules only, described in our own words: no game art, code or card
text, and a README note that the example is unofficial.

## Later milestones

2. **Aggregate view:** server and web app. Win rate, end reasons, score
   distributions, policy comparison and the "is it enticing" signals. Combos are
   ranked by *injection*: grant items A, B, both or neither at a fixed point, and
   measure what the pair adds beyond the two separate effects.
3. **Tree view:** lazy expansion from snapshots, "N others" grouping, search,
   pinned paths, and sample counts on every probability.
4. **Editing:** graph canvas, item and event forms, save to files, before/after
   comparison. Node positions live in a separate layout file.
5. **Balance targets:** pass/fail rules, then possibly automatic tuning.

## Main risks

| Risk | Response |
|---|---|
| Effects are too limited for interesting combos | Steps 5 and 8 test this before any UI exists |
| The config language grows into a programming language | New operations need two unrelated examples that use them |
| Weak policies make good items look bad | Always compare several policies; add lookahead if needed |
| Custom modules put off designers who don't write Rust | Keep common rules in config; add useful general modules to the built-in set |
| Simulation is too slow for combo ranking | Measure at step 9, before building the ranking |
