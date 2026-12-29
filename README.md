# mcbuilder

A general tool for modelling games of chance and choice.

**Status: early development.** The engine can simulate every kind of node, with
choices made by policies, items, statuses, events and Rust modules, records metrics and
campaigns, and can solve small projects exactly. The `mcb` command reports the statistics
of many runs, works out exact chances and explains single runs. There is no web app yet.

## The idea

You author a small graph of events. The tool will simulate it many times, then
show the results as an explorable probability tree and as aggregate statistics.

See [the plan](docs/PLAN.md) for the design and milestones.

## Projects

A project is a folder with a `game.yaml`; [the format](docs/FORMAT.md) describes it.

| Example | Shows |
|---|---|
| [coinflip](examples/coinflip) | The smallest project: weighted chances and a called graph |
| [tower](examples/tower) | Items, statuses, events, draws, choices and metrics |
| [shop](examples/shop) | Buying drawn items, small enough to solve and to check by hand |
| [target](examples/target) | Aiming with a random spread, using the built-in `spatial` module |
| [deck](examples/deck) | A deck of cards that grows: abilities, starting items and drawing from a pile |
| [balatro](examples/balatro) | A larger game: an unofficial, simplified model of Balatro, with its poker as a Rust module |
| [dice](examples/dice) | Adding your own module in Rust, in a small crate of its own |

`dice` and `balatro` need their own modules, so each is run with its own program:
`cargo run -p mcbuilder-example-dice -- run examples/dice`, and
`cargo run --release -p mcbuilder-example-balatro -- run examples/balatro`.

## Running a project

```sh
# Simulate 100,000 runs under each policy and compare them.
cargo run --release -p mcbuilder-cli -- run examples/tower

# 5,000 players who make 20 runs each, under one policy, as JSON.
cargo run --release -p mcbuilder-cli -- run examples/tower --policy big_spender --campaign 20 --json

# Exact chances, for a project small enough to follow every outcome.
cargo run --release -p mcbuilder-cli -- exact examples/shop

# What happened in run 3, step by step.
cargo run --release -p mcbuilder-cli -- trace examples/tower --policy big_spender --run 3
```

[Running a project and reading the results](docs/RESULTS.md) describes the options, the
statistics and the JSON.

## Serving a project

```sh
cargo run --release -p mcbuilder-cli -- serve examples/tower
```

`mcb serve <project>` starts a local server with the same results as `mcb run`, for the web
app that is not built yet. [The local server](docs/SERVER.md) describes its requests.

## Checking a project

```sh
cargo run -p mcbuilder-cli -- validate examples/tower
cargo run -p mcbuilder-cli -- schema examples/tower
```

- `mcb validate <project>` reports every problem it finds, with the file and field,
  and exits with status 1 if there are any.
- `mcb schema <project>` writes schemas to `.mcb/schema/` in the project, so that an
  editor can offer your own event, status and node names. It also writes
  `.vscode/settings.json`, or prints what to add if you already have your own.

For drop-downs in VS Code, install the Red Hat YAML extension and open the project
folder itself, not a folder above it. Once the schemas exist, `validate` refreshes
them; until then it writes nothing.

## Build and test

You need Rust 1.89 or later.

```sh
cargo build --workspace
cargo test --workspace
cargo run -p mcbuilder-cli -- --help
```

## License

[MIT](LICENSE)
