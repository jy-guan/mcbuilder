# Running a project and reading the results

| Command | Purpose |
|---|---|
| `mcb run <project>` | Simulate many runs and report the statistics |
| `mcb exact <project>` | Work out the exact chances, if the project is small enough |
| `mcb trace <project>` | Explain a single run, step by step |
| `mcb options <project>` | Try every option at the choices of many runs, to see what each is worth |
| `mcb combos <project>` | Give players every pair of items, to see which work together |
| `mcb tree <project>` | Show the paths that runs took, and open them a branch at a time |

A project with its own Rust modules is run with its own program instead of `mcb`.

## Options

| Option | Commands | Meaning |
|---|---|---|
| `--policy NAME` | all | Which player to follow. `run`, `options`, `combos`, `tree` and `exact` accept it several times, and use every policy if it is left out. `trace` needs it if there are several |
| `--json` | all | Print JSON instead of text |
| `--seed N` | `run`, `options`, `combos`, `tree`, `trace` | Default 1. The same seed gives the same results, on any number of threads |
| `--campaign N` | `run`, `options`, `trace` | Runs per player, default 1. See [campaigns](#campaigns) |
| `--runs N` | `run`, `options`, `combos`, `tree` | Runs per policy, default 100000, or 10000 for `tree` and for `options`, which plays many more to try the options. Rounded up to whole campaigns. For `combos`, the runs with which each reported pair is measured, default 20000 |
| `--screen N` | `combos` | Runs with which every pair is tried first, default 2000 |
| `--top N` | `combos` | How many pairs to measure and report, default 10 |
| `--measure NAME` | `combos` | What to compare, in place of the `measure` in `project.yaml` |
| `--threads N` | `run`, `options`, `combos`, `tree` | Default: one for each processor |
| `--most N` | `exact` | The most states to follow, default 5000000. More need more time and memory |
| `--run N` | `trace` | Which run to explain, counting from 0. Default 0 |
| `--grant A,B` | `trace` | Give the run these items, one or more, as `combos` does |
| `--open PATH` | `tree` | The node to open, such as `"climb.fight: cleared > climb.between: shop"`; default the start |
| `--unfold GRAPH` | `tree` | Show the steps inside this graph; may be repeated |
| `--depth N` | `tree` | Levels to open below the node, default 3 |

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

**Choices.** For each `choice` node: how many runs reached it, how often it was visited, and how
many of those visits were *open*, with at least two different options to choose from. For each option:
at how many visits it was available, and at how many it was taken. At a `pick` node the options are
the items, whatever the number of copies, and passing. Items that were never available are left out.
These numbers describe how the policy plays, so they have no interval. `exact` does not report them.

That an option is often taken, or that runs which took it did well, does not show that it is good:
strong runs may simply take it more. That is what `mcb options` is for.

### Signals

These are reported if `project.yaml` has [`signals`](FORMAT.md#signals). They describe; they do not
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

### What each option is worth

`mcb options` plays runs as `mcb run` does. From each run it picks one open visit to each choice node
at random, if there was one, and tests it: from that same moment it tries every available option, and
lets the policy finish the run each time. It measures how the run ends:

- whether it was won, if `project.yaml` has `signals` with `win`;
- the value of every metric recorded at `run_end`. A boolean one counts as 1 or 0, as in `mcb run`.

With neither there is nothing to measure, which is an error. The text shows `win` and the `progress`
of the signals, or everything if neither is given; the JSON and the web app have them all.

For each option and measure, over the tests in which the option was available:

- **Mean**, or for `win` the share won, when the option is taken. That of a boolean metric is a share too.
- **Difference** from the policy's own choice at the same moments. It is what the policy would gain by
  always taking this option at one such moment, whenever it can. Where the policy would have taken it
  anyway the difference is 0, and `own` is the share of the tests in which that was so. An option that is
  always the policy's own has a difference of exactly 0.
- **Highest**: the share of the tests in which this option alone gave the highest value. A single
  continuation is mostly luck, so use the means to judge an option. Whether high is good depends on
  the metric.

How to read it:

- Differences near 0 for every option mean that the choice matters little on average, for this policy.
  It can still matter at particular moments.
- If every option is worse than the policy's own choice, no fixed rule beats it: what is right depends
  on the situation, and the policy uses that.
- An option that beats the policy's own choice is a mistake of the policy. For `random`, whose own choice
  is any available option, it is one that is better than the average of the others.
- The results depend on how well the policy plays afterwards. An item that needs a plan is worth little
  to a policy without one.

Some details:

- Every option of a test continues with the same random numbers, so that they differ less by luck. They
  are not those of the run that the moment came from.
- Each run counts once for a node, however often it went there.
- An item that several copies offer is tried once, with the copy that the policy would take: the one it
  scores highest, or for `random` any of them.
- With campaigns, a moment can come from any of a player's runs, but only the rest of that run is played.
  What an option does for later runs is not measured.
- If a run fails after an option was tried, there is no report. The error names the policy, the run,
  the node, the visit and the option. Such a failure need not show up in `mcb run`, as the policy might
  never take that option there.
- Each interval is right 95% of the time by itself, so among 40 options that do nothing, about two will
  seem to do something.

### Which items work together

`mcb combos` needs a [`combos` block](FORMAT.md#combos). For items A and B it plays the same runs four times:
with A, with B, with both and with neither. The items are free, and everything else goes on as usual.
The **combo** is `both - A - B + neither`: what the pair adds beyond the sum of what each adds alone. It is
0 if they do nothing for each other, and below 0 if they get in each other's way.

It works in two stages, because the top of a noisy ranking is mostly luck:

1. **Screening** tries every pair with few runs, and keeps those with the highest combos and those with the
   lowest: half of `--top` each, and one more of the highest if it is odd. If there are no more pairs than
   `--top`, there is no screening.
2. **Measuring** plays those pairs again, with more runs and other random numbers. Only these results
   are reported, from the highest combo to the lowest.

For each pair:

- **Combo**, and what A, B and **both** add to a run with neither.
- **Held**: the share of normal runs, with nothing given, that held both at once at the end of
  some step. A strong combo that is hardly ever held is one that players don't get to see.

And for each policy:

- **Normal**: the measure in runs with neither. They are the runs that `mcb run` plays with the same seed.
- **Could miss**: the smallest combo above 0, and the smallest below 0, that screening would have kept with a
  chance of about 90%, or about 80% if `--top` is only 2 or 3. Weaker ones may be missing from the list. A larger `--top` or `--screen` finds more.

How to read it:

- A combo is measured on the scale of the measure. If each item alone nearly always wins, both cannot win
  twice as often, so the combo is below 0 though nothing is wrong between them. The same happens to a
  metric with a highest value. The columns for each alone and for both show it.
- The results depend on the policy. One that never makes use of a pair shows no combo.

Some details:

- An item is given as a new copy, with its counters at their starting values. It takes up room like
  any other, may keep the item from being offered again, and raises no event, so what a game does when an
  item is bought does not happen.
- With `at`, every number but `held` is over the runs that got the items. Whether a run does is decided
  before it gets any, so it is the same for all four. The rest are counted in `granted`.
- Each run is a new player's first; there are no campaigns.
- Only pairs of different items are tried: not two copies of one, nor three items.
- If a run fails, there is no report. The error gives the `mcb trace` command that shows it, with the
  items it was given.
- Trying every pair of 150 items takes 11,000 times as long as `mcb run` with as many runs. Limit them
  with `tag`, or lower `--screen`.

## The tree

`mcb tree` shows how runs got where they ended: the paths they took, opened a branch at a time. It
plays the runs that `mcb run` plays with the same seed and number of runs, without campaigns, so
the ends of the tree add up to the results of `mcb run` exactly.

**Steps.** A run is a path of steps, written `graph.node: way`. Each node with more than one way
out adds one:

| Node | The way |
|---|---|
| `chance`, with a module or without | the outcome |
| `choice` of options | the option |
| `choice` of an item | the item, or `pass` |
| `chance` that draws | the items drawn, in the order of their names, as `ant, bee`; `nothing` if none |
| `check` | the node it goes on to |
| `call` of a folded graph, with `next` by outcome | the outcome the graph ended with |
| the `end` of the start graph | its outcome, or `end` if it has none: the last step of every run |

Effects add none, even when a module rolls dice inside one.

**Folding.** Every graph but the start graph is folded: a `call` of it is one step, and nothing
inside it is one. A call with a single `next` is then no step at all. `--unfold` puts a graph's
own steps in place of the call's.

**Nodes and chains.** A node of the tree is the runs that share a path so far, and its children
are the different next steps they took. Where all the runs of a child take the same step next,
it is written on the same line, so a line is a chain of steps. A node's path is the chain of its
line and of those it is indented under, joined with ` > `, after the path that was opened; that
is what `--open` takes. A path may stop in the middle of a chain. The empty path is the start,
where the steps that every run begins with are listed first.

**The numbers.**

- On each line, for each policy: the **chance of the step**, the share of the node's runs that
  take it, with its 95% interval and the number of runs; "not taken" if the policy has none
  there. The JSON also has the **chance of getting there**, out of all runs.
- **What follows** is how the opened node's runs end: the share of each outcome, and of each
  `end` node, and the mean of each metric recorded at `run_end`.
- **State here** is that of the node's runs as each reaches the node of its next step, or its
  end. A variable that all agree on is given; otherwise the mean, smallest and largest number,
  the share in which a boolean is true, or the share with each text. For each collection, the
  share of runs holding at least one copy of each item, and for each status the share holding
  it. The text names the five most held items.

Children are in order of chance, taking for each the highest among the policies. They are shown
until, for every policy, those shown hold 90% of the node's runs, eight at most and one at least.
A single child left over is shown too, rather than counted as one other.
The rest are counted on a line such as `12 others: 4.0%, 3.1%`, one share for each policy.

**Gaps.** With several policies, each one after the first is compared with the first at the
opened node, on a line under what follows such as `informed less random: win points +9 [...],
floor_reached +0.3 [...], here points 0 [0, 0]`: its number minus the first's, with a 95%
interval.

- `here` is the chance of getting to the node. The policies play the same run numbers, so it is
  Newcombe's interval for paired shares, with the correlation over all run numbers of getting
  there under one and under the other. If exactly the same runs get there under both, as at the
  start, the gap is 0 with no width.
- `win` and the `progress` signal are over the runs that are at the node. Those differ between
  policies, so they are treated as independent: Newcombe's interval for `win`, and for
  `progress` the normal interval of a difference of two means, which needs two runs on each
  side. There are none if a policy has no run there, or without the signal.

The JSON has `project`, `seed`, `runs`, `policies`, `unfolded` and `node`. A node has `path`,
`chain` (at the start only), `policies`, `children` (all of them, each with `chain`, `leaf`,
`shown`, its own `policies` and, if it was opened, `node`), `others` and `gaps`. `progress` names
the metric of the `progress` signal. A step of a folded `call` also has `graph`, the one that
`--unfold` would take.

### How accurate it is

- **Intervals** are 95% confidence intervals. They cover sampling error only, not whether
  the model is right. For shares they are Wilson intervals; for means, normal ones, which
  need many runs to be trusted.
- Values recorded in the same campaign are related, so the intervals treat the player, not
  the run or the recording, as the independent unit.
- In a gap, both policies play with the same random numbers, player by player, and the interval
  allows for how alike that makes them. For wins it is Newcombe's interval for paired shares, made from
  those of the two policies, so it is not empty when neither won a run.
- In a test of options, the same holds for an option and the policy's own choice, which share their
  moments and random numbers. For `win` it is Newcombe's interval again.
- For combos, every run is compared with itself, played with other items. The intervals of the combos allow for
  the number of pairs reported: 95% of the time, all of those of a policy are right at once. The others
  are right 95% of the time each. For `win` they are widened a little, as in a Wilson interval, so that they are
  not empty when no run was won.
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
signals:                  # as in project.yaml, with null for what is left out; null without any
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
    choices:              # each choice node, in the order of the files
      - node: climb.between
        runs: 62000       # that reached it
        visits: 118000
        open: 118000      # visits with at least two different options
        options:          # in file order; items in the order of the items file, then passing
          - { option: shop, available: 118000, taken: 59000 }   # option is null for passing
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

`options` prints one object too:

```yaml
project: Tower
seed: 1
runs: 10000
campaign: 1
progress: floor_reached   # the metric that signals call `progress`, or null
measures:                 # the order of every `results` and `own` below
  - { measure: win, of: outcome, type: boolean }   # always `win`, whatever the outcome is called
  - { measure: floor_reached, of: metric, type: number }
policies:
  - policy: big_spender
    choices:              # as for `run`, and also:
      - node: climb.between
        runs: 6200
        visits: 11800
        open: 11800
        tests: 6200       # runs with an open visit, each of which was tested once
        own:              # what the policy's own choice gives, over all tests
          - { mean: 0.21, low: 0.2, high: 0.22 }
          - { mean: 3.4, low: 3.38, high: 3.42 }
        options:
          - option: shop
            available: 11800
            taken: 5900
            tests: 6200   # in which it was available
            own: 0.5      # share of these in which it was the policy's own choice
            results:      # empty if it was never tested, as is `own` above
              - { mean: 0.23, low: 0.22, high: 0.24, difference: { difference: 0.02, low: 0.01, high: 0.03 }, highest: 0.08 }
              - { mean: 3.5, low: 3.48, high: 3.52, difference: { difference: 0.1, low: 0.08, high: 0.12 }, highest: 0.31 }
```

`combos` prints:

```yaml
project: Tower
seed: 1
runs: 20000
screen: 2000              # 0 if there was no screening
top: 10
measure: { measure: win, of: outcome, type: boolean }   # as for `options`
into: owned
at: null                  # the node, or null for the start of a run
items: [whetstone, lucky_coin, light_boots, loaded_dice, glass_blade]   # those tried
tried: 10                 # pairs
policies:
  - policy: combo_seeker
    granted: 20000        # runs that got the items, when measuring
    normal: { mean: 0.033, low: 0.031, high: 0.036 }   # null if none did
    could_miss: { above: 0.02, below: -0.03 }   # null without screening, or if no pair made a difference in it;
                          # `below` is null if `top` is 1
    pairs:                # the highest combo first; empty if no run got the items when screening
      - items: [loaded_dice, glass_blade]     # in file order
        combo: { difference: 0.31, low: 0.3, high: 0.32 }   # null, as are the next two, if `granted` is 0
        both: { difference: 0.45, low: 0.44, high: 0.46 }   # from neither
        alone:                                              # from neither, in the order of `items`
          - { difference: 0.1, low: 0.09, high: 0.11 }
          - { difference: 0.04, low: 0.03, high: 0.05 }
        held: { runs: 900, share: 0.045, low: 0.042, high: 0.048 }   # of all runs
```

`exact` prints the same shape as `run` without `seed`, `runs`, `campaign`, `signals`, `gaps`, `first`,
`choices`, `low`, `high`, `count` and `bins`. In place of each count of runs is only its `share`, and every group of a metric has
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

Items given with `--grant` are an event of type `grant`, with the `items` and the collection in `to`. It is
the first event of the step that they are given before.

What a module says about its own work is an event of type `note`, with the `module` and the
`text`. It comes before the changes the module makes.
