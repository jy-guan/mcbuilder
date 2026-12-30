# Run a project and read the results

| Command | Purpose |
| --- | --- |
| `mcb run <project>` | Simulate many runs and report the statistics |
| `mcb exact <project>` | Work out the exact chances, if the project is small enough |
| `mcb trace <project>` | Explain a single run, step by step |
| `mcb options <project>` | Try every option at the choices of many runs, to see what each is worth |
| `mcb combos <project>` | Give players every pair of items, to see which work together |
| `mcb tree <project>` | Show the paths that runs took, and open them a branch at a time |

A project with its own Rust modules has its own program, which you use instead of `mcb`.

## Options

| Option | Commands | Meaning |
| --- | --- | --- |
| `--policy NAME` | all | Which player to follow. `run`, `options`, `combos`, `tree` and `exact` accept it several times. Without it, they use every policy. `trace` needs it if there are several |
| `--json` | all | Print JSON instead of text |
| `--seed N` | `run`, `options`, `combos`, `tree`, `trace` | Default 1. The same seed gives the same results, on any number of threads |
| `--campaign N` | `run`, `options`, `trace` | Runs per player, default 1. See [campaigns](#campaigns) |
| `--runs N` | `run`, `options`, `combos`, `tree` | Runs per policy, default 100000, or 10000 for `tree` and for `options`, which plays many more to try the options. The number goes up to whole campaigns. For `combos`, the runs for each reported pair, default 20000 |
| `--screen N` | `combos` | Runs for the first try of every pair, default 2000 |
| `--top N` | `combos` | How many pairs to measure and report, default 10 |
| `--measure NAME` | `combos` | What to compare, in place of the `measure` in `project.yaml` |
| `--threads N` | `run`, `options`, `combos`, `tree` | Default: one for each processor |
| `--most N` | `exact` | The most states to follow, default 5000000. More need more time and memory |
| `--run N` | `trace` | Which run to explain. The first run is 0, which is the default |
| `--grant A,B` | `trace` | Give the run these items, one or more, as `combos` does |
| `--open PATH` | `tree` | The node to open, such as `"climb.fight: cleared > climb.at_top: between > climb.between: shop"`. The default is the start. You can give it several times |
| `--search NAME` | `tree` | [Find](#search-the-tree) a node, outcome, option or item, in place of the tree |
| `--in COLLECTION` | `tree` | With `--search ITEM`: list the paths to where this collection held it |
| `--find FORMULA` | `tree` | [Find](#search-the-tree) where a formula is first true, in place of the tree |
| `--unfold GRAPH` | `tree` | Show the steps inside this graph. You can give it several times |
| `--depth N` | `tree` | Levels to open below the node, default 3 |

Results go to standard output. Progress and errors go to standard error, and a command that fails
exits with status 1. If a run fails, there are no statistics. The error names the run, and the
`mcb trace` command that shows what led to the failure. `trace` itself succeeds even when the run
failed, because its job is to show the failure.

## Campaigns

A campaign is a series of runs by one player. Variables and collections with `lasts: campaign` keep
their values from one run to the next. Everything else, statuses included, starts afresh. Players
are independent of each other.

With `--campaign 20 --runs 100000`, 5,000 players make 20 runs each. Player 0 makes runs 0 to 19,
player 1 makes runs 20 to 39, and so on. With the default of 1, a new player makes every run.

`exact` covers the first run of a new player only.

## What the reports give

**Ends.** The share of runs that ended at each `end` node of the start graph, and with each outcome.
The list also has the nodes that no run reached.

**Runs until the first.** Only for campaigns. For each outcome, this is the number of runs that a
player needs to see it for the first time. The number includes the run that has it. A player who
never saw it counts as a need for more runs than the campaign has. So a quantile can be "more than
20".

**Metrics.** For each metric in the project: the number of records, mean, standard deviation,
smallest and largest value, and quantiles. The report gives the same:

- for each value of its `by` formula, if it has one. More than 1,000 groups is an error.
- for each outcome of the run, for a metric at `run_end`. This shows the size of the loss in the
  lost runs.

A boolean metric counts as 1 when true and 0 when false, so its mean is the share that were true.

`exact` reports only metrics recorded at `run_end`.

**Choices.** For each `choice` node: the number of runs that reached it, the number of visits, and
the number of *open* visits. An open visit has at least two different options. For each option, it
gives the visits where it was available and the visits where the policy took it. At a `pick` node
the options are the items, for any number of copies, and a pass.

The list leaves out items that were never available. These numbers describe how the policy plays, so
they have no interval. `exact` does not report them.

A policy may take an option often, or runs that took it may do well. Neither shows that the option
is good: strong runs may only take it more. That is what `mcb options` is for.

### Signals

The reports give these if `project.yaml` has [`signals`](FORMAT.md#signals). They describe, and they
do not say whether a number is good. A run that ended with any outcome but `win` is *lost* here.

**Losses** need `win` and `margin`. The distribution of `margin` over the lost runs and, with
`near`, the share of them that were near misses: a margin of at least `-near`.

**Wall** needs `win` and `progress`. It has one entry for each value of `progress` at which a run
ended. The entry gives the runs that reached the value: those that ended with this value or a higher
one. It also gives the share of these runs that ended there and lost. A run that won there counts as
one that reached it.

The values are those of every policy in the report. There is no wall if there are more than 50
values in all. A coarser metric, such as `"floor(distance / 100)"`, then gives one.

**Waits** need `win` and campaigns. A wait is the number of runs from one win to the next win of the
player. The number includes the run that has the next win, so two wins in a row are a wait of 1.

- The last win of each player begins a wait that the campaign cuts off. Without these waits, waits
  would look short, because the campaign cuts off the long ones most. They count for as long as they
  lasted (the Kaplan-Meier estimate). The chance that a wait ends at its 3rd run comes from all
  waits that got that far. So short campaigns give the same quantiles as long ones, as far as they
  reach.
- This assumes that a cut wait would have continued like the other waits of the same length. That
  need not be true if a win becomes easier or harder during a campaign.
- A quantile that is not reached within the longest wait seen is "more than" that length.
- A quantile beyond the longest wait is "more than" that length.

**Gaps** need two policies, and `win` or `progress`. For each pair, the difference in the share of
runs won, and in the mean of `progress`: the first policy less the second.

**Power** is the metric that `power` names, for each of its groups. The report gives it with the
metrics.

`exact` does not report signals. You can calculate the losses and the wall from its metrics.

### What each option is worth

`mcb options` plays runs as `mcb run` does. From each run it picks one open visit to each choice
node at random, if there was one, and tests it. From that same moment it tries every available
option, and lets the policy finish the run each time. It measures how the run ends:

- whether the run won, if `project.yaml` has `signals` with `win`.
- the value of every metric recorded at `run_end`. A boolean one counts as 1 or 0, as in `mcb run`.

With neither one there is nothing to measure, which is an error. The text shows `win` and the
`progress` signal, or everything if you give neither. The JSON and the web app have all the
measures.

For each option and measure, over the tests in which the option was available:

- **Mean**, or for `win` the share of wins, with this option. The mean of a boolean metric is a
  share too.
- **Difference** from the policy's own choice at the same moments. It is the gain for the policy if
  it always takes this option at one such moment, when it can. The difference is 0 where the policy
  takes this option anyway. `own` is the share of the tests where that was so. An option that is
  always the policy's own choice has a difference of exactly 0.
- **Highest**: the share of the tests in which this option alone gave the highest value. A single
  continuation is mostly luck, so use the means to judge an option. Whether high is good depends on
  the metric.

How to read it:

- Differences near 0 for every option mean that the choice matters little on average, for this policy.
  It can still matter at particular moments.
- If every option is worse than the policy's own choice, no fixed rule is better than that choice.
  The best option depends on the situation, and the policy uses that.
- An option that does better than the policy's own choice shows a mistake of the policy. The own
  choice of `random` is any available option. So such an option is one that is better than the
  average of the others.
- The results depend on how well the policy plays afterwards. An item that needs a plan is worth little
  to a policy without one.

Some details:

- Every option of a test continues with the same random numbers. Luck then makes less of a
  difference between them. The run that had the moment used other random numbers.
- Each run counts once for a node, for any number of visits.
- If several copies offer an item, the test tries it once, with the copy that the policy would take.
  That is the copy with the highest score, or for `random` any of them.
- With campaigns, a moment can come from any run of a player. The test plays only the rest of that
  run. It does not measure what an option does for later runs.
- If a run fails after a try of an option, there is no report. The error names the policy, the run,
  the node, the visit and the option. `mcb run` may not show such a failure, because the policy
  might never take that option there.
- Each interval is right 95% of the time by itself. So among 40 options that do nothing, about two
  will seem to do something.

### Which items work together

`mcb combos` needs a [`combos` block](FORMAT.md#combos). For items A and B it plays the same runs
four times: with A, with B, with both and with neither. The items are free, and everything else goes
on as usual. The **combo** is `both - A - B + neither`. This is what the pair adds beyond the sum of
the effects of each item alone. It is 0 if they do nothing for each other, and below 0 if they are
bad for each other.

It works in two stages, because the top of a noisy rank list is mostly luck:

1. **Screen** tries every pair with few runs. It keeps the pairs with the highest combos and the
   pairs with the lowest, half of `--top` each. If `--top` is odd, it keeps one more of the highest.
   If there are no more pairs than `--top`, there is no screen.
2. **Measure** plays those pairs again, with more runs and other random numbers. The report gives
   only these results, from the highest combo to the lowest.

For each pair:

- **Combo**, and what A, B and **both** add to a run with neither.
- **Held**: the share of normal runs, with no items given, that held both at once after some step.
  If runs rarely hold a strong combo, players do not get to see it.

And for each policy:

- **Normal**: the measure in runs with neither. They are the runs that `mcb run` plays with the same
  seed.
- **Could miss**: the smallest combo above 0, and the smallest below 0, that the screen probably
  keeps. The chance to keep it is about 90%, or about 80% if `--top` is only 2 or 3. The list may
  not have weaker ones. A larger `--top` or `--screen` finds more.

How to read it:

- A combo has the scale of the measure. Suppose that each item alone nearly always wins. Both
  together cannot win twice as often, so the combo is below 0, although there is no problem between
  them. The same happens to a metric with a highest value. The columns for each item alone and for
  both show it.
- The results depend on the policy. One that never makes use of a pair shows no combo.

Some details:

- Each given item is a new copy, with its counters at their start values. It takes up room like any
  other item, and it may stop a new offer of that item. It raises no event, so the effects of a
  purchase or other gain do not happen.
- With `at`, every number but `held` covers only the runs that got the items. Each run gets this
  decision before it gets any item, so it is the same for all four. `granted` counts these runs.
- Each run is the first run of a new player. There are no campaigns.
- It tries only pairs of different items: not two copies of one item, and not three items.
- If a run fails, there is no report. The error gives the `mcb trace` command that shows it, with
  the items of that run.
- A try of every pair of 150 items takes 11,000 times as long as `mcb run` with as many runs. Limit
  the items with `tag`, or lower `--screen`.

## The tree

`mcb tree` shows how runs got to their ends: the paths that they took. You open the tree one branch
at a time. It plays the same runs as `mcb run` with the same seed and number of runs, without
campaigns. So the ends of the tree add up exactly to the results of `mcb run`.

**Steps.** A run is a path of steps, written `graph.node: way`. Each node with more than one way
out adds one:

| Node | The way |
| --- | --- |
| `chance`, with a module or without | the outcome |
| `choice` of options | the option |
| `choice` of an item | the item, or `pass` |
| `chance` that draws | the drawn items, in the order of their names, as `ant, bee`, or `nothing` if none |
| `check` | the node it goes on to |
| `call` of a folded graph, with `next` by outcome | the outcome the graph ended with |
| the `end` of the start graph | its outcome, or `end` if it has none: the last step of every run |

Effects add none, even when a module rolls dice inside one.

**Folds.** Every graph but the start graph starts as a fold: a `call` of it is one step, and nothing
inside it is a step. A call with a single `next` is then no step at all. `--unfold` puts the steps
of a graph in place of the step of the call.

**Nodes and chains.** A node of the tree is the runs that share a path so far. Its children are the
different next steps that they took. If all the runs of a child take the same next step, that step
is on the same line. So a line is a chain of steps. Where a policy has [exact
chances](#exact-chances), a step is on the line only if every way of every such policy takes it, and
no way reaches the step limit first. So a line splits where the exact chances show a way that no
run took.

The path of a node joins the chains of its line and of the lines above it in the indents, with
` > `. It comes after the path that you opened, and `--open` takes it. A path may stop in the middle
of a chain. The empty path is the start, where the steps that every run begins with are first.

**The numbers.**

- On each line, for each policy, is the **chance of the step**. This is the share of the node's runs
  that take it, with its 95% interval and the number of runs. It says "not taken" if no run of the
  policy takes it. The JSON also has the **chance of arrival**, out of all runs.
- **What follows** shows how the runs of the opened node end. It gives the share of each outcome and
  of each `end` node, and the mean of each metric at `run_end`.
- **State here** is the state of the node's runs at their next step, or end. If all runs have the
  same value of a variable, the report gives it. Otherwise it gives a summary: mean and range for
  numbers, or the share of each value.

  For each collection, it gives the share of runs that hold at least one copy of each item. For each
  status, it gives the share of runs that hold it. The text names the five items that most runs
  hold.

The children are in order of chance. Each child counts with its highest chance among the policies.
The chance of a policy is its exact one where it has one, and else the share of its runs. Among
equal chances, the child with the higher share of runs comes first, then the name. The report shows
children until, for every policy, they hold 90% of the node's runs. It shows one at
least and eight at most. It also shows a single last child, instead of a count of one other child. A
line such as `12 others: 4.0%, 3.1%` counts the rest, with one share for each policy.

**Gaps.** With several policies, a gap compares each policy after the first with the first, at the
opened node. It is on a line below "what follows", such as
`informed less random: win points +9 [...], floor_reached +0.3 [...], here points 0 [0, 0]`. Each
number is that of the policy minus that of the first one, with a 95% interval.

- `here` is the chance of arrival at the node. The policies play the same run numbers, so this is
  Newcombe's interval for paired shares. It uses the correlation of the arrival under one policy and
  under the other, over all run numbers. If exactly the same runs arrive under both, as at the
  start, the gap is 0 with no width.
- `win` and the `progress` signal cover the runs at the node. These differ between policies, so the
  report treats them as independent. It uses Newcombe's interval for `win`. For `progress` it uses
  the normal interval of a difference of two means, which needs two runs on each side. There are
  none if a policy has no run there, or without the signal.

### Exact chances

A sample has an error, but the engine can often calculate the chances. It then follows every way to
the next step, as `mcb exact` does, and merges equal states. The exact numbers stand beside those of
the runs, which do not change.

For each policy at a node, the engine has a *spread*: the states that runs can stand in there, each
with its chance. Its *basis* says where the spread comes from:

| Basis | Meaning |
| --- | --- |
| Start | The spread follows from the start of a run, through every step of the path |
| Shared | The spread cannot be followed from the start. But all the runs of the policy at a node of the path are in one state, so a new spread starts from that state. The node can differ from the one you open |
| None | There is no spread. A reason says why |

A module that rolls its own dice cannot be followed, and neither can more states than the limit of
`--most` (200,000 by default). The limit holds for each policy and for each way to the next step. It
also holds for each solve. A node where the next step cannot be followed has no exact numbers.

The number of steps of a run only matters for the [step limit](FORMAT.md#projectyaml). So states that
differ only in that number merge, and take the largest number. This keeps the spreads small. A state
with fewer steps reaches the limit no sooner than one with more. So while no way reaches the limit,
the chances are exact. Where a way does reach it, the engine works out the spread again from its
start, and keeps the numbers of steps apart. This can need more states.

The same holds for the state that the runs share, which takes the largest number of steps of theirs.
The engine does not know the chance of each number there, so it cannot keep them apart. So if the
runs differ in their numbers of steps, and a way from there can reach the step limit, this gives no
exact numbers. The basis is None, there and below, until a later node qualifies again.

The exact numbers of a node are these:

- **Chance of this step** and **of arrival**. The second is exact only with the basis Start.
- **What follows.** The solver goes on from the spread to the end. It gives the share of each outcome
  and end, and the mean of each metric at `run_end`. If there are too many states, it gives the
  reason instead.
- **Unfinished.** The chance of no next step within the step limit.

At every node with exact numbers, the exact chances of all its children and `unfinished` add up
to 1.

**A child that no run took** has 0 runs and an exact chance above 0. It is in the list like the
others, and you can open it. Its node and those below have only exact numbers.

In the text, `= 79.84%` is an exact chance, beside the sampled numbers: `79.8% (79.0–80.6) 7,980 =
79.84%`. A child that no run took reads `0 runs = 0.0123%`. With several policies, a tree can be too
wide for this. Then the exact chances are on the lines below, in the same columns. Exact chances
have up to 5 significant digits. A line under the heading of the node gives the basis of each
policy.

### What if

The tree can show what another choice does. At a `choice` node, it lists the options and items that
a policy did not take. Each one is a **forced step**. A path writes it with the word `force`:

```text
climb.fight: cleared > climb.at_top: between > force climb.between: train
```

`--open` takes such a path, and a path can have several forced steps. A forced step can also be in
the middle of a chain. You can force only the option or item of a `choice` node, or its `pass`. You
cannot force a chance outcome, a draw, a check or the outcome of a folded call.

**The lines listed.** The tree lists a way at each choice on the way to a child, and at the node. A
way is on the list if both of these are true:

- At least one run there can take it.
- At least one policy that can take it there did not take it in any of its runs.

A run cannot take an item that it does not hold, or a way with a false condition. A random policy
takes every way sooner or later, so it rarely lists one. A weighted policy usually lists every other
available way. Such a line comes after the line that it branches from and the lines under that line.
It has the same indent, because its path has only the steps before the choice. Its column for each
policy says how many runs stood at the choice and can take the way, such as `could: 7,980`. A `-`
means none.

**The runs of a forced node.** They are the runs of the node before it that meet two conditions.
Their next step is at that choice, and they can take the way. The tree leaves the other runs out.
The engine plays these runs again from that point, forces the way once, and lets each policy choose
after it.

Each visit to a node has its own random numbers. So a run keeps the same luck after the force, as
far as it takes the same path. The luck does not hide the effect of the choice. A force rolls
nothing new. A random policy passes over the number that it rolled for the choice before. So if a
policy takes the forced way anyway, the run is the same as before.

The engine then plays each of these runs to its end. It keeps the end and the `run_end` metrics, and
uses them for this node and all nodes below it.

**What the force changes.** For each policy with runs at a forced node, the report compares each run
with the same run without the force. With more than one forced step, it removes only the last one.
It says `could take it: 7,980 of 8,000`: the runs that can take the way, and the runs that stood at
the choice. Then it gives the change in `win` and in the `progress` signal, each with a 95%
interval:

- The two results come from the same runs, so they are not independent.
- For `win`, it is Newcombe's interval for paired shares, with the correlation of the two results.
- For `progress`, it is the mean of the difference of each run, with its normal interval.
- If no run changes, each change is exactly 0, with no width.
- The interval of `progress` needs two runs, unless no run changes.

**Exact chances** go through a force. Each state that can take the way takes it with its full
chance, and the states that cannot take it drop out. Then the exact numbers work as for any node.
With the basis Start, the chance of arrival is the chance of the states that can take the way. A
forced node can need more states than the limit, as any node can. Raise the limit with `--most`.

A search does not use forced steps. `mcb trace` cannot force a step yet, so it cannot show a forced
run. In a fold of `balatro`, no choice adds a step, so the tree lists
no forced step there until you unfold `shop` or `round`.

### Search the tree

`--search NAME` and `--find FORMULA` find the first step of each run that has something. You can
give one of the two, without `--open` and `--depth`. The search plays every run of every policy
once more, with the seed and runs of the tree. A run stops at its first find. A run of a search
for an item goes on until it has a find in each collection, or until it ends.

**A name** can be any of these, and a step that matches any of them counts:

| Name | The first step found |
| --- | --- |
| A node, as `graph.node`, or `node` alone if one graph has that name | the first step at the node |
| An outcome, an option, or a node that a `check` goes on to. Also the outcome of an `end` | the first step with that way |
| An item | the first step that picks or draws it, or after which a collection holds it |

An item that the run holds at the start counts there, with an empty path. So an item that a folded
graph grants is found at the step of that `call`. A node, option or outcome that is only inside
folded graphs can never be a step. The result has a note that says which graph to unfold.

**An item in a collection.** A search by name counts every way that a run meets an item. For
example, an item in a collection of offers counts, though the run can pass it. For an item, the
search also gives one share for each collection that held it. A run counts for a collection at the
first step after which the collection holds a copy. It counts at the start if the collection holds
one there. In `tower`, `owned` gives the runs that got `lucky_coin`, and `offers` gives the runs
that saw it in an offer. A collection that no run used for the item is not in the list.

The text shows these shares and lists the paths to the first find anywhere. With `--in COLLECTION`,
it lists the paths to the first step after which that collection held the item. `--in` changes only
the text, because `--json` always has every collection.

**A formula** is true or false, and cannot use `item`. The engine checks it on the state at the
start, and then on the state after each step. So a search sees the state between steps only. It
does not find a condition that is true for a moment inside a folded graph. A fault in the formula,
such as a division by zero, fails the search and names the policy and the run.

The text gives, for each policy, the share of all runs that found it. Then come the paths to the
first step found, the most likely first, with the share of each policy. There are at most 20, and a
line counts the rest. Each path is in the form that `--open` takes.

With `--json`, the result has the facts of the tree and `found`:

```yaml
found:
  search: { kind: name, name: lucky_coin, matched: [item] }
  # or { kind: formula, formula: "floor >= 3" }
  notes: []
  policies: [{ runs: 874, share: 0.437, low: 0.415, high: 0.459 }]
  paths:                      # most likely first, 20 at most
    - path:                   # from the start, the step found last
        - { node: climb.fight, way: cleared, graph: fight }
        - { node: climb.at_top, way: between }
        - { node: climb.between, way: shop }
      policies: [{ runs: 457, share: 0.229, low: 0.211, high: 0.247 }]   # null without runs
  others: { paths: 0, runs: [0] }
  held:                       # for an item, one entry for each collection that held it
    - collection: owned
      policies: [{ runs: 445, share: 0.223, low: 0.205, high: 0.241 }]
      paths: []               # like `paths` above, to the first step after which it held a copy
      others: { paths: 0, runs: [0] }
```

### Several paths

`--open` can be given several times. The command prints each node in turn. A path that no run takes
and no spread reaches does not stop the command. Its place says so, with the longest start of it
that is reached. The command then exits with status 1. With `--json`, `nodes` is a list in place of
`node`. A lost path there is `{ path, lost: { taken } }`.

### The Tree page

The [server](SERVER.md) shows the tree in a browser. A way that a policy did not take is a grey
line with the mark "what if". A click opens the forced node, and its side panel shows what the force
changes. It searches by name or by formula, and opens
the ways to the first paths that it found. For an item, a table has one share for each
collection, and you choose whose paths it lists. You can pin a line. The address of the page keeps the
pins, so they survive a reload and a new tree. A pin whose path no longer occurs says so, with the
part that is still reached. **Close all but pinned** closes the other lines, and **Side by side**
shows the panels of all pins.

### The JSON of a tree

The JSON has `project`, `seed`, `runs`, `policies`, `unfolded` and `node`. A node has `path`,
`chain` (at the start only), `policies`, `children`, `others`, `gaps` and `untaken`. `children` has
all of them, each with `chain`, `leaf`, `shown`, its own `policies` and, if it is open, `node`.
`progress` names the metric of the `progress` signal. A step of a folded `call` also has `graph`,
which is the one that `--unfold` would take. A forced step also has `forced: true`.

`untaken` lists the ways that a policy did not take. A policy of a forced node also has `what_if`:

```yaml
untaken:                      # of a node
  - path:                     # from the start, the forced step last
      - { node: climb.fight, way: cleared, graph: fight }
      - { node: climb.between, way: train, forced: true }
    child: 0                  # the child that it branches from, or null at the node itself
    policies: [7980]          # the runs of each policy that can take it
policies:                     # of a node
  - what_if:                  # only where the last step of the path is forced
      runs: 7980
      stood: 7980
      win: { difference: -0.042, low: -0.050, high: -0.034 }     # null without `win`
      progress: { difference: 0.024, low: 0.002, high: 0.046 }   # null without `progress`
```

The exact numbers are in these fields:

```yaml
policies:                     # of a node
  - exact:
      basis: { kind: start, states: 412 }
      # or { kind: shared, at: [...], why: "...", runs: 7980, states: 3 }
      # or { kind: none, why: "..." }
      here: 0.7984            # only with the basis start
      unfinished: 0.0         # 0 without a spread
      follows:                # only if the solver finishes
        ends: [{ node: win, outcome: win, share: 0.1 }]
        outcomes: [{ outcome: win, share: 0.1 }]
        metrics: [{ metric: floor_reached, type: number, mean: 2.9 }]
        unfinished: 0.0
        states: 1200
      unsolved: "..."         # why `follows` is missing
children:
  - policies:
      - exact: { step: 0.7984, here: 0.7984 }   # only if the parent has a spread
others:
  policies:
    - exact: 0.04             # the exact share of the children not shown
```

### How accurate it is

- **Intervals** are 95% confidence intervals. They cover only the error from the sample, not the
  error of the model. For shares they are Wilson intervals. For means they are normal intervals,
  which you can trust only with many runs.
- The records from one campaign are related. So the intervals treat the player, not the run or the
  record, as the independent unit.
- In a gap, both policies play with the same random numbers, player by player. The interval includes
  the effect of this likeness. For wins it is Newcombe's interval for paired shares, from the
  intervals of the two policies. So it is not empty when neither policy won a run.
- In a test of options, the same is true for an option and the policy's own choice. They share their
  moments and random numbers. For `win` it is Newcombe's interval again.
- For combos, the report compares every run with itself, with other items. The intervals of the
  combos allow for the number of reported pairs. All intervals of a policy are right at once 95% of
  the time. Each of the other intervals is right 95% of the time. For `win` the report makes them a
  little wider, as in a Wilson interval. So they are not empty when no run won.
- **Quantiles:** the quantile for 0.05 is the smallest value that at least 5% of the
  recordings do not exceed. They are exact while a metric, or group, has at most 1,024
  different values. Beyond that they are within 0.4% of the true value.
- With at most 50 different values, the report also gives the share of each value.

### Histograms

A metric with more than 50 different values has `bins` in the JSON. The whole metric, each group and
each outcome have their own bins. The bins are the same for every policy in the report, so that you
can compare policies. If one policy needs bins, all policies with records there get them. There are
no bins if the numbers are too large for bin edges.

- A bin holds the values from its lower edge to, but not at, its upper edge.
- All bins have the same width: 1, 2 or 5 times a power of ten. The width is at least 1 if every
  value is a whole number. Edges are multiples of the width.
- The width is the smallest at which at most 40 bins hold the middle 99% of each policy's records.
  If at most 50 bins of that width hold all records, they do. Otherwise `below` and `above` give the
  shares outside.
- With more than 1,024 different values the shares are approximate, because each value is only
  accurate to 0.4%. So some values near an edge count in the next bin.

## JSON

`run` prints one object. Numbers that do not exist, such as an interval from one player's
recordings, or that are too large to represent, are `null`.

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

`exact` prints the same shape as `run` without `seed`, `runs`, `campaign`, `signals`, `gaps`,
`first`, `choices`, `low`, `high`, `count` and `bins`. In place of each count of runs is only its
`share`, and every group of a metric has the `share` of runs that it covers. Each policy also has
`states`, the number of states that `exact` followed, and `unfinished`, the chance of a run beyond
the step limit.

`trace` prints `project`, `policy`, `seed`, `run`, `campaign`, `steps` (a list, each with its `node`
and `events` in order), `end`, `outcome` and `error`. If some collections hold items at the start of
the run, `start` lists them. A use of an item's ability is an event of type `ability`. A draw from a
collection names it in `from`, and the change to it follows.

Where items have counters, `start_counters`, `from_counters`, `to_counters` and the `counters` of a
draw give those of each item in the list beside them. A change to a counter is an event of type
`counter`. It names the `collection`, the `index` of the copy in it (the first is 0), the `item`,
the `counter` and its values `from` and `to`.

Items from `--grant` are an event of type `grant`, with the `items` and the collection in `to`. It
is the first event of the step that follows the grant.

What a module says about its own work is an event of type `note`, with the `module` and the
`text`. It comes before the changes the module makes.
