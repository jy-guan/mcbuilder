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

### Signals

These are reported if `game.yaml` has [`signals`](FORMAT.md#signals). They describe; they do not
say whether a number is good. A run that ended with any outcome but `win` is *lost* here.

**Losses** need `win` and `margin`. The distribution of `margin` over the lost runs and, with
`near`, the share of them that were near misses: a margin of at least `-near`.

**Wall** needs `win` and `progress`. For each value of `progress` at which a run ended: how many
runs reached it, which are those that ended with this value or a higher one, and what share of
these ended there and lost. Runs that won there count as reaching it. The values are those of
every policy in the report. There is no wall if they are more than 50 in all; a coarser metric,
such as `"floor(distance / 100)"`, then gives one.

**Waits** need `win` and campaigns. The number of runs from one win to the player's next, counting
the run that has it, so two wins in a row are a wait of 1.

- The last win of each player begins a wait that the campaign cuts off. Leaving those out would
  make waits look short, since long ones are cut off most. They count for as long as they lasted
  (the Kaplan-Meier estimate): the chance that a wait ends at its 3rd run is taken from all waits
  that got that far. So short campaigns give the same quantiles as long ones, as far as they reach.
- This assumes that a wait which was cut off would have gone on like the others that lasted as long.
  It need not hold if winning gets easier or harder during a campaign.
- A quantile that is not reached within the longest wait seen is "more than" that length.
- No interval is given. The longest waits rest on few players.

**Gaps** need two policies, and `win` or `progress`. For each pair, the difference in the share of
runs won, and in the mean of `progress`: the first policy less the second.

**Power** is the metric named by `power`, for each of its groups. It is reported with the metrics.

`exact` does not report signals. Losses and the wall can be worked out from its metrics.

### How accurate it is

- **Intervals** are 95% confidence intervals. They cover sampling error only, not whether
  the model is right. For shares they are Wilson intervals; for means, normal ones, which
  need many runs to be trusted.
- Values recorded in the same campaign are related, so the intervals treat the player, not
  the run or the recording, as the independent unit.
- In a gap, both policies play with the same random numbers, player by player, and the interval
  allows for how alike that makes them. For wins it is Newcombe's interval for paired shares, made from
  those of the two policies, so it is not empty when neither won a run.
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

`run` prints one object. Numbers that do not exist, such as an interval from one player's recordings, or
that are too large to represent, are `null`.

```yaml
project: Tower            # the name, or null
seed: 1
runs: 100000              # for each policy, after rounding
campaign: 20
signals:                  # as in game.yaml, with null for what is left out; null without any
  { win: win, progress: floor_reached, margin: final_margin, near: 3, power: fight_margin }
gaps:                     # each pair of policies, in order; empty if there are none to give
  - policy: big_spender
    other: random
    win: { difference: 0.05, low: 0.047, high: 0.053 }        # null without `win`
    progress: { difference: 0.4, low: 0.39, high: 0.41 }      # null without `progress`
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
    signals:              # null if the project has none
      losses:             # null without `win` and `margin`
        margin: {}        # like `all` above, bins included
        near: { runs: 21000, share: 0.24, low: 0.23, high: 0.25 }   # null without `near` or a loss
      wall:               # null without `win` and `progress`, or with too many values
        - value: 1
          reached: 100000         # runs
          reached_share: 1        # of all runs
          stopped: 14000          # runs that ended here and lost
          share: 0.14             # of those that reached it; null, as are low and high, if none did
          low: 0.137
          high: 0.143
      waits:              # null without `win` or campaigns
        count: 9000       # wins with a run after them, each of which begins a wait
        cut_off: 4000     # those of them that the campaign cut off
        longest: 19       # the longest of them, cut off or not; 0 if there are none
        quantiles: { "0.05": 1, "0.25": 3, "0.5": 6, "0.75": 12, "0.95": null }
```

`exact` prints the same shape without `seed`, `runs`, `campaign`, `signals`, `gaps`, `first`, `low`,
`high`, `count` and `bins`. In place of each count of runs is only its `share`, and every group of a metric has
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
