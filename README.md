# mcbuilder

A general tool for modelling scenarios that combine chance and choice.

**Status: early development.** The engine can simulate every kind of node. Choices come from
policies, and projects can have items, statuses, events and Rust modules. The engine records metrics
and campaigns, and it can solve small projects exactly. The `mcb` command reports the statistics of
many runs, calculates exact chances and explains single runs. A first version of the web app shows
the results of many runs.

## The idea

You author a small graph of events. The tool will simulate it many times, then
show the results as an explorable probability tree and as aggregate statistics.

See [the plan](docs/PLAN.md) for the design and milestones.

## Terms

These terms have the same meaning in all the documents. Each entry says how
[`tower`](examples/tower) uses the term, or another example if `tower` does not.

### The parts of a project

**Project.** A folder with a `project.yaml` and the files that it includes. It describes one
scenario. In `tower`, you climb five floors: you fight on each one, and between them you choose.
[Format](docs/FORMAT.md#projectyaml).

**Graph.** A set of connected nodes in one file, with one entry node. In `tower`, the graphs are
`climb`, where a run begins, `fight` and `shop`. [Graph files](docs/FORMAT.md#graph-files).

**Node.** One point in a graph. Its type says what happens there and where the run goes next.
In `tower`, the reward after a fight is an `effect` node, `climb.reward`, which adds gold.
[Graph files](docs/FORMAT.md#graph-files).

- **Effect node.** It changes the state, then goes to one next node. In `tower`, `climb.ascend`
  adds 1 to `floor`.
- **Chance node.** Chance picks one of its outcomes by weight. In `tower`, `fight.swing` gives
  `miss`, `hit` or `crit`.
- **Draw.** A chance node that moves random items into a collection. In `tower`, `shop.stock`
  draws two items that you do not own into `offers`.
- **Choice node.** The policy picks one of its options. In `tower`, `climb.between` offers `shop`
  and `train`.
- **Pick node.** A choice node that offers the items of a collection, and a pass. In `tower`,
  `shop.buy` offers the items in `offers` that you can pay for.
- **Check node.** The first true condition decides the next node. In `tower`, `climb.at_top` goes
  to `win` on floor 5, and otherwise to `between`.
- **Call node.** It runs another graph, then continues. In `tower`, `climb.fight` runs `fight`, and
  the outcome of `fight` decides the next node.
- **End node.** It ends its graph, and in the start graph it ends the run. In `tower`, `climb.lose`
  ends the run with the outcome `loss`.

**Outcome.** A named result, of a chance node or of an end node. In `tower`, the outcomes of a
run are `win` and `loss`, and those of `fight.swing` are `miss`, `hit` and `crit`.
[Graph files](docs/FORMAT.md#graph-files).

**State.** Everything that a run holds at one moment: variables, collections, counters and
statuses. In `tower`, the state has your floor, gold, items and more.
[State file](docs/FORMAT.md#state-file).

**Variable.** A named number, boolean or text in the state. In `tower`, `gold` starts at 4, and
`climbs` keeps the number of wins from run to run. [State file](docs/FORMAT.md#state-file).

**Collection.** An ordered list of items in the state. In `tower`, `owned` holds up to three items
and `offers` holds those on sale. [State file](docs/FORMAT.md#state-file).

**Item.** A thing with tags, attributes and reactions, which a collection can hold. In `tower`,
`whetstone` adds 1 damage to each strike that does damage. [Items file](docs/FORMAT.md#items-file).

**Ability.** What an item does when the policy uses it. `tower` has none. In
[`deck`](examples/deck), the `play` ability of the card `jab` costs energy and hurts the foe.
[Items file](docs/FORMAT.md#items-file).

**Status.** A temporary set of reactions that ends after a number of events. In `tower`, the
choice to train gives `focused`, which lasts for two fights.
[Statuses file](docs/FORMAT.md#statuses-file).

**Event.** A named moment that items, statuses and metrics react to. In `tower`, the events are
`fight_start`, `strike` and `fight_end`. [project.yaml](docs/FORMAT.md#projectyaml).

**Effect.** One change to a run, such as an addition to a variable or a move of an item. In
`tower`, `{ add: gold, by: 2 }` is the effect of `lucky_coin` after a fight.
[Effects](docs/FORMAT.md#effects).

**Formula.** A short expression that calculates a value from the state. In `tower`, the
margin of a fight is `"score - floor_target[floor]"`. [Formulas](docs/FORMAT.md#formulas).

**Module.** Rust logic with a name, for rules that formulas cannot express. The status of `tower`
uses the built-in module `separate` by default. [`dice`](examples/dice) adds its own module,
`best_die`. [Modules](docs/FORMAT.md#modules).

### Runs and players

**Run.** One pass through the graphs, from the start graph to an end. In `tower`, a run ends when
you win on floor 5 or fail a fight. [Graph files](docs/FORMAT.md#graph-files).

**Seed.** The number that fixes the random numbers. The same seed, project and number of runs give
the same results. In `tower`, the default seed is 1. [Options](docs/RESULTS.md#options).

**Policy.** A rule for the choices, which stands for one kind of player. In `tower`, `random`
picks any option, and `combo_seeker` buys only items with the tag `crit`.
[Policies file](docs/FORMAT.md#policies-file).

**Player.** The simulated person who makes runs and follows one policy. In `tower`,
`big_spender` is a player who shops with 4 gold or more. [Campaigns](docs/RESULTS.md#campaigns).

**Campaign.** A series of runs by one player, in which some state stays. In `tower`, with
`--campaign 20`, `climbs` counts the wins of a player over 20 runs.
[Campaigns](docs/RESULTS.md#campaigns).

### Results

**Metric.** A value that the engine records at an event or at the end of a run. In `tower`,
`floor_reached` records the floor at the end. [Metrics file](docs/FORMAT.md#metrics-file).

**Signals.** The names that tell the reports which outcome and metrics to study. In `tower`, they
are these five:

- **Win.** The outcome that counts as success. In `tower`, it is `win`.
- **Progress.** How far a run got. In `tower`, it is the metric `floor_reached`.
- **Margin.** By how much a run was won or lost. In `tower`, `final_margin` is the score less the
  target of the last fight.
- **Near.** How close a loss must be to count as a near miss. In `tower`, it is 3 points or fewer.
- **Power.** How strong the player is at each level. In `tower`, `fight_margin` gives it by floor.

[Signals](docs/FORMAT.md#signals) and [their results](docs/RESULTS.md#signals).

**Option.** One thing that a policy can choose at a choice node or pick node. In `tower`, the
options of `climb.between` are `shop` and `train`. `mcb options` measures what each option is
worth. [What each option is worth](docs/RESULTS.md#what-each-option-is-worth).

**Combo.** What two items add together, beyond the sum of what each adds alone. In `tower`,
`loaded_dice` makes crits likely and `glass_blade` doubles the damage of a crit.
[Which items work together](docs/RESULTS.md#which-items-work-together).

### The tree

**Tree.** The paths that runs took, which you open one branch at a time. In `tower`, `mcb tree`
shows how runs got to a win or a loss. [The tree](docs/RESULTS.md#the-tree).

**Step.** The way that a run took out of a node with more than one way. In `tower`, one step is
`climb.between: shop`. [The tree](docs/RESULTS.md#the-tree).

**Path.** The steps of a run in order, joined with ` > `. In `tower`, one path begins
`climb.fight: cleared > climb.at_top: between > climb.between: shop`.
[The tree](docs/RESULTS.md#the-tree).

**Chain.** Steps on one line of the tree, because every run at one step takes the next one too.
In `tower`, the path above is one line at the start, under `big_spender`.
[The tree](docs/RESULTS.md#the-tree).

**Fold.** A called graph that counts as one step, and shows only its outcome. In `tower`, `fight`
starts as a fold, and `--unfold fight` shows each swing. [The tree](docs/RESULTS.md#the-tree).

**Search.** The first step of each run that has a name, or after which a formula is true. In
`tower`, `mcb tree --search lucky_coin` shows the paths on which players get the coin.
[Search the tree](docs/RESULTS.md#search-the-tree).

**Pin.** A line of the tree that the Tree page keeps in its address, to compare it with others.
[The Tree page](docs/RESULTS.md#the-tree-page).

**Exact chance.** The chance that the engine calculates, not one that it finds from the runs. In
`tower`, the first fight ends `cleared` with an exact chance beside the sampled one.
[Exact chances](docs/RESULTS.md#exact-chances).

## Projects

A project is a folder with a `project.yaml`. [The format](docs/FORMAT.md) describes it.

| Example | Shows |
| --- | --- |
| [coinflip](examples/coinflip) | The smallest project: weighted chances and a called graph |
| [tower](examples/tower) | Items, statuses, events, draws, choices and metrics |
| [shop](examples/shop) | Purchases of drawn items, small enough to solve and to check by hand |
| [target](examples/target) | An aim point with a random spread, with the built-in `spatial` module |
| [deck](examples/deck) | A deck of cards that grows: abilities, items at the start and draws from a pile |
| [balatro](examples/balatro) | A larger model: an unofficial, simplified Balatro, with its poker as a Rust module |
| [dice](examples/dice) | Your own module in Rust, in a small crate of its own |

`dice` and `balatro` need their own modules, so each one has its own program:
`cargo run -p mcbuilder-example-dice -- run examples/dice`, and
`cargo run --release -p mcbuilder-example-balatro -- run examples/balatro`.

## Run a project

```sh
# Simulate 100,000 runs under each policy and compare them.
cargo run --release -p mcbuilder-cli -- run examples/tower

# 5,000 players who make 20 runs each, under one policy, as JSON.
cargo run --release -p mcbuilder-cli -- run examples/tower --policy big_spender --campaign 20 --json

# What each option at each choice is worth.
cargo run --release -p mcbuilder-cli -- options examples/tower

# Which pairs of items are worth more together than each alone.
cargo run --release -p mcbuilder-cli -- combos examples/tower

# The paths that runs took, opened a branch at a time.
cargo run --release -p mcbuilder-cli -- tree examples/tower

# Exact chances, for a project small enough to follow every outcome.
cargo run --release -p mcbuilder-cli -- exact examples/shop

# What happened in run 3, step by step.
cargo run --release -p mcbuilder-cli -- trace examples/tower --policy big_spender --run 3
```

[Run a project and read the results](docs/RESULTS.md) describes the options, the combos, the
statistics and the JSON.

## Serve a project

```sh
(cd web && npm ci && npm run build)   # once, with Node 24 or later
cargo run --release -p mcbuilder-cli -- serve examples/tower
```

`mcb serve <project>` starts a local server and prints its address. Open it in a browser to run the
project and see the results, which are those of `mcb run`, `mcb options`, `mcb combos` and
`mcb tree`. The app is part of the program, so build it before the program. Without it, the server
offers only its requests. [The local server](docs/SERVER.md) describes them, and how to work on the
app.

## Check a project

```sh
cargo run -p mcbuilder-cli -- validate examples/tower
cargo run -p mcbuilder-cli -- schema examples/tower
```

- `mcb validate <project>` reports every problem it finds, with the file and field,
  and exits with status 1 if there are any.
- `mcb schema <project>` writes schemas to `.mcb/schema/` in the project. With them, an editor can
  offer your own event, status and node names. The command also writes `.vscode/settings.json`, or
  prints what to add if you already have your own.

For drop-downs in VS Code, install the Red Hat YAML extension and open the project folder itself,
not a folder above it. When the schemas exist, `validate` refreshes them. Until then it writes
nothing.

## Build and test

You need Rust 1.89 or later.

```sh
cargo build --workspace
cargo test --workspace
cargo run -p mcbuilder-cli -- --help
```

The web app is in `web`. After `npm ci` there, `npm run typecheck` and `npm test` check it.
To test it in a browser, run `npm run build`, then
`cargo build -p mcbuilder-cli -p mcbuilder-example-balatro`, then, in `web`,
`npx playwright install chromium` once and `npm run e2e`.

## License

[MIT](LICENSE)
