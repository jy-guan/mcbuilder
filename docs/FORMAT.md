# Project format

A project is a folder with a `project.yaml`. That file links to the other files.
[examples/tower](../examples/tower) is a complete example. [examples/coinflip](../examples/coinflip)
is the smallest one.

## Rules that apply everywhere

- **Names are keys.** `whetstone:` defines an item with the name `whetstone`. It is an error to
  define a name twice, also in two different files.
- **Names** use lowercase letters, digits and `_`, and start with a letter.
- **Unknown fields are errors**, so a typo is never silently ignored.
- **The order stays.** Items, outcomes, options and modifiers run in file order.
- Any definition may have a `note:`. Use it instead of a comment: the web app will rewrite these
  files, and it would lose the comments.
- Only `true` and `false` are booleans. Do not use `on`, `yes` and `no` as names. Some YAML tools
  read them as booleans.
- Variables, collections and tables share one set of names. Do not use `item`, `and`, `or`, `not`,
  `true` or `false` as such a name. The same is true for the name of a module. A module also cannot
  take the name of a formula function. A collection cannot have the name `items`.

  An item cannot have the name `pass` or `nothing`. The tree uses these for a pick or draw that
  takes no item.

**Values and formulas.** Where you can write a formula, a YAML number or boolean is a plain value. A
YAML string is always a formula: `by: 1`, `by: "2 + floor"`. Text inside a formula takes single
quotes: `"tagged(item, 'crit')"`.

## project.yaml

| Field | Meaning |
| --- | --- |
| `version` | Format version. Must be `1` |
| `name`, `note` | Optional text |
| `start` | Graph where a run begins |
| `include` | Files, relative to this one. Keys: `state`, `items`, `statuses`, `graphs`, `policies`, `metrics`. Each takes one path or a list. You must give `state` and `graphs` |
| `events` | Names of every event that the project raises. `run_end` is built in: do not declare it. You can use it only as the `at` of a metric |
| `limits` | Optional. `steps` per run (default 10000) and `event_depth` (default 10). It is an error to exceed either one. The maximum `event_depth` is 100. Each visit to a node is one step, in called graphs too. An event from a node has a depth of 1. An event from a reaction to it has a depth of 2 |
| `signals` | Optional. Names the outcome and metrics that show how close and how varied the results are. See below |
| `combos` | Optional. Says which items `mcb combos` tries in pairs, and where they go. See below |

### Signals

The engine cannot know which outcome is a success, or which metric is the distance that a run
reached. With this block, `mcb run` and the web app report how close losses are and where runs end.
They also report how long the wait between wins is, and how much the policy matters.
[RESULTS.md](RESULTS.md#signals) says how.

```yaml
signals:
  win: win                  # an outcome of the start graph
  progress: floor_reached   # how far the run got
  margin: final_margin      # by how much it was won or lost: the further below 0, the worse
  near: 3                   # a loss with a margin of -3 or more is a near miss
  power: fight_margin       # how strong the player is at each level, which is its `by`
```

Every field is optional. If you leave out a field, the reports omit what needs it. `progress` and
`margin` are metrics at `run_end` whose value is a number. `power` is any metric with a `by`. `near`
is a number, 0 or more, and needs `margin`.

### Combos

`mcb combos` gives the player two items for free, and measures what they add together. It needs to know
which items, and where to put them. [RESULTS.md](RESULTS.md#which-items-work-together) says how it works.

```yaml
combos:
  into: owned               # the collection that receives the items
  tag: joker                # try only items with this tag; all of them if left out
  at: shop.stock            # graph.node: give them just before this node; when a run begins if left out
  measure: blinds_beaten    # what to compare: `win`, or a metric recorded at run_end
```

- You must give only `into`. There must be at least two items to try.
- With `at`, a run gets the items at that node. This happens on the first visit at which `into` has
  room for two more. Without `at`, `into` must have room for two when a run begins, beside the items
  it starts with.
- `measure: win` needs `signals` with `win`. If you leave out `measure`, it is `win`. Without a
  `win` signal, it is the `progress` signal. With neither one, you must give it. `win` never means a
  metric of that name.

## State file

- `variables`: each has `type`, `start` and optionally `lasts`.
  - `type` is `number`, `boolean` or `text`. `text` also needs `values`, the full list
    of allowed texts.
  - `lasts` is `run` (default) or `campaign`. A [campaign](RESULTS.md#campaigns) is a series
    of runs by one player.
- `collections`: ordered lists of items. Options: `active` (default false), `capacity`, `lasts` and
  `start`.

  **Only items in an active collection react to events.** It is an error to move an item into a full
  collection. So guard the move with an `if`.
  - `start` gives the items that it holds at first, as a map from item to number, such as
    `{ jab: 4, block: 4 }`. The total can be up to 10,000. If the collection lasts a `campaign`,
    only a new player gets them.
  - A collection can hold several copies of an item. Copies with the same counters are
    interchangeable, so a move of one copy takes the first.
- `tables`: named lookups from a number or text key to a number, read as
  `floor_target[floor]`. A missing key is an error.

## Items file

Each item has optional `tags` (list), `attrs` (number, boolean or text values), `counters`,
`modifiers` and `abilities`. An attribute must have the same type on every item that has it.

A modifier has an `event`, an optional `if`, and a `do` list of effects. Inside it,
`item` is the item that owns the modifier.

Counters are numbers that belong to one copy of an item. Give each one its start value. Formulas
read them as `item.hits`, and `set` and `add` change them. This charm deals 10 extra damage on every
third attack:

```yaml
drum:
  counters: { hits: 0 }
  modifiers:
    - event: attack
      do: [{ add: item.hits, by: 1 }]
    - event: attack
      if: "item.hits == 3"
      do: [{ set: item.hits, to: 0 }, { add: foe, by: -10 }]
```

- Two copies count separately, and a copy keeps its counters when it moves. A copy that you draw
  from `items` is new, so its counters have their start values.
- You can change counters wherever `item` is available in a `do` list. These places are the
  modifiers and abilities of the item, and a `pick` node, for the picked item.
- An item cannot have a counter and an attribute of the same name. `sum(charms, 'hits')` adds
  up a counter as it does an attribute.

An ability is what an item does when the player uses it, for example when the player plays a card.
Each one has a name, an optional `if` and a `do` list, where `item` is the item itself:

```yaml
jab:
  attrs: { cost: 1 }
  abilities:
    play: { if: "item.cost <= energy", do: [{ add: energy, by: "-item.cost" }, { add: foe, by: -6 }] }
```

A `pick` node with `{ use: play }` in its `do` offers only the items that have a `play` ability with
a true `if`. It runs that ability for the picked item. An ability works in any collection, active or
not.

## Statuses file

Each status has `modifiers` and `expires: { after: 2, event: fight_end }`.

- **Statuses stack.** Each gain adds a stack with its own countdown. You gain a three-round status
  in round 1 and again in round 2. You then have two stacks in rounds 2 and 3, and one in rounds 1
  and 4.
- Modifiers run once per stack, oldest first. Two stacks of `add: damage, by: 1` add 2,
  but two stacks of `set: mult, to: "mult * 2"` multiply by 4.
- Only the stacks that you hold at the time of an event react to it and count it. A stack reacts
  before the event counts towards its expiry, so its last event still has its effect.
- A reaction can raise another event, which finishes first. A stack that ends there no longer reacts
  to the outer event.
- `after` may be a formula. The engine calculates it once for each new stack. Anything but a whole
  number of 1 or more is an error. Use `floor` to round.
- `stacking` is optional and names a [module](#modules) that decides how stacks end. It runs at each
  gain of a stack of that status. It also runs after an event counts towards the expiry of at least
  one stack.

| Built-in `stacking` module | Rule |
| --- | --- |
| `separate` (default) | Each stack ends when its own countdown runs out |
| `together` | A stack that has run out stays active until every stack has run out. Then all stacks end at once. With a `when` condition, this rule applies only while the condition is true. Otherwise it acts as `separate` |

Items can therefore change how a status stacks. Here, any owned item with the tag `steady` keeps the
highest stack until the last one runs out. Each `lasting` item adds a fight:

```yaml
focused:
  expires: { after: "2 + count(owned, 'lasting')", event: fight_end }
  stacking: { module: together, with: { when: "count(owned, 'steady') > 0" } }
```

## Effects

| Effect | Meaning |
| --- | --- |
| `{ set: mult, to: "mult * 2" }` | Replace a variable |
| `{ add: gold, by: 2 }` | Add to a number variable |
| `{ add: item.hits, by: 1 }`, `{ set: item.hits, to: 0 }` | Change a [counter](#items-file) of the item |
| `{ emit: strike }` | Raise an event |
| `{ gain: focused }` | Add one stack of a status |
| `{ use: play }` | Run the picked item's ability of that name. Only allowed in a `pick` node's `do`, and only once |
| `{ move: item, to: owned }` | Move the picked item to the end of a collection. Only allowed in a `pick` node's `do` and in an ability, once in each |
| `{ move: all, from: discard, to: deck }` | Move every item of a collection to the end of another, in the same order. Only allowed in a node's `do` and in an ability |
| `{ move: all, from: owned, to: owned, if: "tagged(item, 'multiplier')" }` | With an `if`, move only the items for which it is true. `item` means each item of `from` in turn, with its counters. The engine calculates the condition for all of them before any item moves. The moved items and the other items keep their order and their counters. `from` and `to` may then be the same, which moves those items to its end |
| `{ module: my_rule, with: { size: 2 } }` | Run a [module](#modules), then apply the effects it returns |

The effects in a list run in order, and each sees the changes made before it.

The `move: item` of an ability takes the item from its current place. So a node can put a played
card in the discard pile first. A card with no uses left can then move itself on:
`do: [{ move: item, to: discard }, { use: play }]`.

On each event, items react first: collections in declared order, then item order, then modifier
order. Statuses react next, oldest stack first, for all statuses together. The engine then records
metrics. Last, the event counts towards expiry. The engine calculates the `if` of a modifier at its
turn, so it sees the changes of earlier modifiers.

## Graph files

One graph per file: `id`, `entry` and `nodes`. Nodes only link within their own graph.

| `type` | Fields |
| --- | --- |
| `effect` | `do`, `next` |
| `check` | `cases`: list of `{ if, next }`, and `else`. The first match wins |
| `chance` with `outcomes` | Named outcomes with `weight` and optional `do` and `next`. The `next` on the node is the default |
| `chance` with `module` | `module`, optional `with`, and named `outcomes` with optional `do` and `next` but no `weight`. The [module](#modules) picks the outcome. The `next` on the node is the default |
| `chance` with `draw` | `from` (`items` or a collection), `count`, `into`, optional `exclude` (collections), `weight` and `keep`, and `next` |
| `choice` with `options` | Named options with optional `if`, `do` and `next`. The `next` on the node is the default |
| `choice` with `pick` | `pick: { from, if }`, `do`, `next`, and `pass`, the node for a pass, which takes no item |
| `call` | `graph`, and `next`: either one node or a map from each outcome of that graph to a node |
| `end` | Optional `outcome` and `do` |

- Weights are relative and need not add up to 100. A weight of 0 means never. A negative
  weight is an error, and so is a node whose weights are all zero.
- `draw` empties `into`, then calculates every weight once and draws without replacement. Items end
  up in draw order. If there are too few items, it draws all of them. An item of weight 0 is not
  available. `count` cannot be more than the capacity of `into`.
- `from: items` draws from every item in the project, one copy of each. `from: deck` takes items out
  of that collection, and each copy in it has its own weight. You do not have to shuffle the pile,
  because each draw is random.
- With `keep`, a condition, a draw adds to the contents of `into` when the condition is true. It
  stops if `into` becomes full. This refills a hand, or stocks a shop one slot at a time. The draw
  can pick items that are already there, unless `exclude` lists `into` too.
- At a `choice` node, the [policy](#policies-file) of the player decides. An option is available if
  its `if` is true or left out. It is an error if no option is available.
- `pick` offers each item of `from` with a true `if`, copies included. It also offers a pass, which
  is always possible. In its `do`, `item` still means the picked item after it moves.
- An `end` in the start graph ends the run. In a called graph it returns to the caller.
- `next` can map outcomes only if every `end` in the called graph has an `outcome`.
- Every node must be reachable from `entry`.

## Policies file

A policy is one kind of player. Each run follows one policy.

- `type: random` picks evenly among the available options. At a `pick` node, each item is one option
  and a pass is another.
- `type: weighted` picks the highest score. The first one wins a tie. `scores` maps `graph.node` to
  a formula for each option, or `pick` and `pass`. It must cover every choice node. The policy
  calculates `pick` for each item. `pass` comes last, so an item wins a tie with it. The policy does
  not score options that are not available.

## Metrics file

Each metric has a `value` formula, `at` (an event or `run_end`) and optionally `by`, a formula that
groups the results. `value` is a number or a boolean. `by` can also be a text.

- The engine records a metric at an event each time that event happens, after all reactions to it.
  It records a metric at `run_end` once, after the `do` of the last node.
- The reports also give `run_end` metrics for each outcome. So `"score - target"` at `run_end` shows
  the size of the loss in the lost runs.

[RESULTS.md](RESULTS.md) describes the reports.

## Formulas

Numbers, `true`, `false`, `'text'`, variables, `item.attr`, `table[key]`, `+ - * /`,
`== != < <= > >=`, `and or not`, parentheses, and these functions:

| Function | Result |
| --- | --- |
| `count(owned)`, `count(owned, 'crit')` | Items in a collection, or those with a tag |
| `sum(owned, 'cost')` | Total of an attribute or counter |
| `highest(owned, 'cost')`, `lowest(owned, 'cost')` | The largest or smallest value of a number attribute or counter among the items that have it. It is 0 if no item has it |
| `tagged(item, 'crit')` | Whether the item has a tag |
| `if(condition, a, b)` | `a` when true, otherwise `b` |
| `min(a, b)`, `max(a, b)`, `floor(a)` | As usual |

- **Order of operations**, tightest first: `-x`, `* /`, `+ -`, comparisons, `not`, `and`,
  `or`. Comparisons do not chain: write `1 < x and x < 5`.
- **The load checks the types.** `==` and `!=` compare two values of the same type. The other
  comparisons and arithmetic need numbers.
- **Misspelt texts are errors at load.** An example is a tag that no item has. Another is a
  comparison that is never true. One such comparison is `item.rarity == 'comon'`.
- `if`, `and` and `or` work out only the parts they need, so they can guard the rest:
  `"swings > 0 and score / swings > 2"`.
- `item` is available in the modifiers and abilities of an item, and in the `weight` of a draw. You
  can also use it in the `if` and `do` of a `pick` node. The `if` of a `move: all` and the `pick`
  score of a policy have it too.
- `item.attr` is an error if that item lacks the attribute. `sum` counts it as 0, and `highest` and
  `lowest` leave it out.
- It is an error to divide by zero, or to get a result that is too large for a number.

## Modules

A module is Rust logic with a name, for rules that formulas cannot express. Some modules are built
in, and a project can add its own. You use both kinds in the same way:

| Where | How | The module returns |
| --- | --- | --- |
| Any `do` list | `{ module: name, with: { ... } }` | Effects to apply, in order |
| `chance` node | `module: name`, `with: { ... }` | The weight of each outcome |
| Status | `stacking: { module: name, with: { ... } }` | Which stacks end, and what remains of each countdown |
| Any formula | `"name(a, b)"` | A value |

- `with` is optional. The module says which entries it takes, and which ones it needs. An entry is a
  value, a formula or the name of a node outcome. It can also be a list or map of these. Each time
  the module runs, the engine calculates all its formulas. `with` takes no `note`.
- A `do` module reads the state as it was at its start. The engine applies its effects after it
  finishes. They can be `set`, `add`, `emit` and `gain`.
- The engine can solve a `chance` module exactly if it gives weights without random numbers. A
  module may need random numbers, for example to deal cards. It can then roll them and give a weight
  to one outcome only.
- Only `do` and `chance` modules may use randomness, and only from the engine.
- A `do` or `chance` module can leave notes, such as the cards it dealt. A [trace](RESULTS.md) shows
  them, and they change nothing else.

### `table`: odds for each target

For `chance` nodes. Each target has its own weights. An outcome that it leaves out never happens.

```yaml
play:
  type: chance
  module: table
  with:
    target: "plan"
    odds:
      flush: { made: 7, missed: 93 }
      pair: { made: "50 + luck", missed: 40 }
  outcomes: { made: { next: win }, missed: { next: lose } }
```

`target` is a text formula. A target without odds is an error.

### `spatial`: an aim point with random spread

For `chance` nodes. It picks a point near the aim point of the player. The region that holds that
point gives the outcome. It uses random numbers, so you cannot solve it exactly unless `size` is 0.
You can only simulate it.

```yaml
shoot:
  type: chance
  module: spatial
  with:
    aim: { x: "aim_x + wind", y: "aim_y" }
    spread:
      size: "2 - 0.2 * skill"
      outline: [1, 0.8, 1.2, 0.8]
      hits: { focus: 2 }
    regions:
      gold: [{ circle: { x: 0, y: 0, radius: 1 } }]
      red: [{ circle: { x: 0, y: 0, radius: 3 } }]
    outside: miss
  outcomes: { gold: { next: win }, red: { next: again }, miss: { next: lose } }
```

- `aim` is the centre of the spread. Add any drift to it, as with `wind` above.
- `size` is how far from the aim a shot can land. At 0 it always lands on the aim point.
- `outline` is optional and makes the spread irregular. It lists the reach of the spread, as
  multiples of `size`, in several directions. These directions have equal angles between them,
  anticlockwise from the direction of `x`. Between two directions the reach changes evenly with the
  angle. Without `outline`, the spread is a circle.
- `hits` says where in the spread shots land, and has exactly one of:
  - `focus`: denser towards the centre. At 0 shots land evenly over the spread, and
    higher numbers bring them closer in. At a fraction `r` of the way to the edge, the
    density is proportional to `(1 - r * r) ^ focus`.
  - `bands`: nested rings from the inside out, such as
    `[{ to: 0.4, weight: 60 }, { to: 1, weight: 40 }]`. `to` is the fraction of the way to
    the edge where the ring ends. Shots land evenly within a ring.
- `regions` lists the shapes of each outcome. The first region that holds the point wins,
  so put small regions before the larger ones around them. `outside` is the outcome if
  none does. Edges belong to a shape.

| Shape | Fields |
| --- | --- |
| `circle` | `x`, `y`, `radius` |
| `polygon` | A list of three or more corners, each `{ x, y }` |
| `ring` | `x`, `y`, `inner`, `outer`, and optionally `from` and `to`. These are angles, in degrees, of a sector that runs anticlockwise from one to the other. Measure each angle anticlockwise from the direction of `x`, with `y` up |

A sector can pass through 0: `from: 350, to: 10` is 20 degrees wide.

## Editor drop-downs

`mcb schema <project>` writes JSON Schemas to `.mcb/schema/` in the project. They include
the project's own names, so VS Code offers its events, statuses, nodes and so on. This
needs the Red Hat YAML extension, with the project folder itself open. Once the schemas
exist, `mcb validate` refreshes them.

- Formulas get no suggestions, but `mcb validate` checks them.
- Inside `{ ... }`, a drop-down may stay empty until you type the first letter.
