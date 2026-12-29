# Running a project and reading the results

| Command | Purpose |
|---|---|
| `mcb run <project>` | Simulate many runs and report the statistics |
| `mcb exact <project>` | Work out the exact chances, if the project is small enough |
| `mcb trace <project>` | Explain a single run, step by step |

A project with its own Rust modules is run with its own program instead of `mcb`.

## Options

| Option | Commands | Meaning |
|---|---|---|
| `--policy NAME` | all | Which player to follow. `run` and `exact` accept it several times, and use every policy if it is left out. `trace` needs it if there are several |
| `--json` | all | Print JSON instead of text |
| `--seed N` | `run`, `trace` | Default 1. The same seed gives the same results, on any number of threads |
| `--campaign N` | `run`, `trace` | Runs per player, default 1. See [campaigns](#campaigns) |
| `--runs N` | `run` | Runs per policy, default 100000. Rounded up to whole campaigns |
| `--threads N` | `run` | Default: one for each processor |
| `--most N` | `exact` | The most states to follow, default 5000000. More need more time and memory |
| `--run N` | `trace` | Which run to explain, counting from 0. Default 0 |

Results go to standard output. Progress and errors go to standard error, and a command that
fails exits with status 1. If a run fails, no statistics are given: the error names the run,
and the `mcb trace` command that shows what led to it. `trace` itself succeeds even when the run it
explains failed, because showing the failure is its job.

## Campaigns

A campaign is a series of runs by one player. Variables and collections with
`lasts: campaign` keep their values from one run to the next; everything else, statuses
included, starts afresh. Players are independent of each other.

With `--campaign 20 --runs 100000`, 5,000 players make 20 runs each: player 0 makes runs 0 to
19, player 1 makes runs 20 to 39, and so on. With the default of 1, every run is made by a
new player.

`exact` covers the first run of a new player only.

## What is reported

**Ends.** The share of runs that ended at each `end` node of the start graph, and with each
outcome. Nodes that no run reached are listed too.

**Runs until the first.** Only for campaigns. For each outcome, how many runs a player needs
to see it for the first time, counting the run that has it. Players who never saw it count as
needing more than the length of the campaign, so a quantile can be "more than 20".

**Metrics.** For each metric in the project: how often it was recorded, mean, standard
deviation, smallest and largest value, and quantiles. The same is given:

- for each value of its `by` formula, if it has one. More than 1,000 groups is an error;
- for each outcome of the run, if it is recorded at `run_end`. This is how to see by how
  much losing runs lost.

A boolean metric counts as 1 when true and 0 when false, so its mean is the share that were true.

`exact` reports only metrics recorded at `run_end`.

### How accurate it is

- **Intervals** are 95% confidence intervals. They cover sampling error only, not whether
  the model is right. For shares they are Wilson intervals; for means, normal ones, which
  need many runs to be trusted.
- Values recorded in the same campaign are related, so the intervals treat the player, not
  the run or the recording, as the independent unit.
- **Quantiles:** the quantile for 0.05 is the smallest value that at least 5% of the
  recordings do not exceed. They are exact while a metric, or group, has at most 1,024
  different values. Beyond that they are within 0.4% of the true value.
- With at most 50 different values, the share of each value is given as well.

### Histograms

A metric with more than 50 different values has `bins` in the JSON. The metric as a whole, each
group and each outcome has its own bins, which are the same for every policy in the report, so
that policies can be compared. If one policy needs bins, all that recorded anything there get
them. There are none if the numbers are too large for such edges.

- A bin holds the values from its lower edge up to, but not including, its upper edge.
- All bins are equally wide: 1, 2 or 5 times a power of ten, and at least 1 if every value is
  a whole number. Edges are multiples of the width.
- The width is the smallest at which at most 40 bins hold the middle 99% of the recordings of every
  policy. If at most 50 bins of that width hold everything, they do. Otherwise the shares outside
  are given as `below` and `above`.
- With more than 1,024 different values the shares are approximate: values are known only to
  within 0.4%, so some near an edge count towards the bin beside theirs.

## JSON

`run` prints one object. Numbers that do not exist, such as an interval from one player, or
that are too large to represent, are `null`.

```yaml
project: Tower            # the name, or null
seed: 1
runs: 100000              # for each policy, after rounding
campaign: 20
policies:
  - policy: big_spender   # null if the project has no policies
    outcomes:             # in the order of the graph file; outcome is null for ends without one
      - { outcome: win, runs: 11283, share: 0.11283, low: 0.1109, high: 0.1148 }
    ends:
      - { node: win, outcome: win, runs: 11283, share: 0.11283, low: 0.1109, high: 0.1148 }
    first:                # empty unless campaign is above 1
      - outcome: win
        players: 5000
        reached: 0.91     # share of players who saw it
        low: 0.90
        high: 0.92
        quantiles: { "0.05": 1, "0.25": 3, "0.5": 6, "0.75": 12, "0.95": null }
    metrics:
      - metric: floor_reached
        at: run_end
        type: number      # or boolean
        all:
          count: 100000
          mean: 2.9
          low: 2.89       # the interval of the mean
          high: 2.91
          sd: 1.2
          min: 1
          max: 5
          quantiles: { "0.05": 1, "0.25": 2, "0.5": 3, "0.75": 4, "0.95": 5 }
          values: [{ value: 1, share: 0.14 }]   # null if there are more than 50
          bins: null      # or { edges: [0, 10, 20], shares: [0.6, 0.39], below: 0, above: 0.01 }
        by: []            # like `all`, each with `group`: a number, boolean or text
        outcomes: []      # like `all`, each with `outcome`; empty unless at run_end
```

`exact` prints the same shape without `seed`, `runs`, `campaign`, `first`, `low`, `high`,
`count` and `bins`. In place of each count of runs is only its `share`, and every group of a metric has
the `share` of runs that it covers. Each policy also has `states`, the number followed, and
`unfinished`, the chance of passing the step limit.

`trace` prints `project`, `policy`, `seed`, `run`, `campaign`, `steps` (a list, each with its
`node` and `events` in the order they happened), `end`, `outcome` and `error`. If some
collections hold items as the run begins, `start` lists them. An item's ability that is used
is an event of type `ability`, and a draw from a collection names it in `from`, followed by
the change to it.

Where items have counters, `start_counters`, `from_counters`, `to_counters` and a draw's
`counters` give those of each item in the list beside them. A change to a counter is an event
of type `counter`, which names the `collection`, the copy's `index` in it, counted from 0, the
`item`, the `counter` and its value `from` and `to`.

What a module says about its own work is an event of type `note`, with the `module` and the
`text`. It comes before the changes the module makes.
