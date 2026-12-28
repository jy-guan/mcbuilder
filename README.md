# mcbuilder

A general tool for modelling games of chance and choice.

**Status: early development. There is no simulation yet.** The `mcb` binary only
answers `--help` and `--version`.

## The idea

You author a small graph of events. The tool will simulate it many times, then
show the results as an explorable probability tree and as aggregate statistics.

See [the plan](docs/PLAN.md) for the design and milestones.

## Build and test

You need Rust 1.85 or later.

```sh
cargo build --workspace
cargo test --workspace
cargo run -p mcbuilder-cli -- --help
```

## License

[MIT](LICENSE)
