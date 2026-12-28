# mcbuilder

A general tool for modelling games of chance and choice.

**Status: early development.** The engine can simulate graphs of `effect`,
`check`, weighted or drawing `chance`, `call` and `end` nodes, with items, statuses,
events and Rust modules, and can solve small ones exactly. Choices, moving items and
modules that pick outcomes are still to come, and there is no `mcb` command for
simulating or solving yet. The `mcb` binary can check a project and write editor
schemas for it.

## The idea

You author a small graph of events. The tool will simulate it many times, then
show the results as an explorable probability tree and as aggregate statistics.

See [the plan](docs/PLAN.md) for the design and milestones.

## Projects

A project is a folder with a `game.yaml`; [the format](docs/FORMAT.md) describes it,
[examples/coinflip](examples/coinflip) is a small one, and
[examples/tower](examples/tower) uses everything.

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
