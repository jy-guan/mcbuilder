# Project format

A project is a folder with a `project.yaml`, which links to the other files.
[examples/tower](../examples/tower) is a complete example of everything here, and
[examples/coinflip](../examples/coinflip) is the smallest one.

## Rules that apply everywhere

- **Names are keys.** `whetstone:` defines an item called `whetstone`. Defining a
  name twice is an error, including across files.
- **Names** use lowercase letters, digits and `_`, and start with a letter.
- **Unknown fields are errors**, so a typo is never silently ignored.
- **Order is kept.** Items, outcomes, options and modifiers run in file order.
- Any definition may have a `note:`. Use it instead of a comment: the web app will
  rewrite these files, and comments would be lost.
- Only `true` and `false` are booleans. Avoid `on`, `yes` and `no` as names; some YAML
  tools read them as booleans.
- Variables, collections and tables share one set of names. None of them, and no module,
  can be called `item`, `and`, `or`, `not`, `true` or `false`. Modules also cannot take
  the name of a formula function. A collection cannot be called `items`, and an item cannot be
  called `pass` or `nothing`, which the tree uses for a pick or draw that takes no item.

**Values and formulas.** Where a formula is allowed, a YAML number or boolean is a
plain value and a YAML string is always a formula: `by: 1`, `by: "2 + floor"`.
Text inside a formula takes single quotes: `"tagged(item, 'crit')"`.

## project.yaml

| Field | Meaning |
|---|---|
| `version` | Format version. Must be `1` |
| `name`, `note` | Optional text |
| `start` | Graph where a run begins |
| `include` | Files, relative to this one. Keys: `state`, `items`, `statuses`, `graphs`, `policies`, `metrics`. Each takes one path or a list. `state` and `graphs` are required |
| `events` | Names of every event the project raises. `run_end` is built in, cannot be declared, and can only be used as a metric's `at` |
| `limits` | Optional. `steps` per run (default 10000) and `event_depth` (default 10). Exceeding either is an error, and `event_depth` cannot be set above 100. Each node visited is one step, in called graphs too. An event raised by a node is 1 deep, and one raised by a reaction to it is 2 deep |
| `signals` | Optional. Says which outcome and metrics tell whether the game is enticing; see below |
| `combos` | Optional. Says which items `mcb combos` tries in pairs, and where they go; see below |

### Signals

The engine cannot know which outcome is a success, or which metric is how far a run got. With
this, `mcb run` and the web app report how close losses are, where runs end, how long the wait
between wins is, and how much the policy matters. [RESULTS.md](RESULTS.md#signals) says how.

```yaml
signals:
  win: win                  # an outcome of the start graph
  progress: floor_reached   # how far the run got
  margin: final_margin      # by how much it was won or lost: the further below 0, the worse
  near: 3                   # a loss with a margin of -3 or more is a near miss
  power: fight_margin       # how strong the player is at each level, which is its `by`
```

Every field is optional, and what needs a field that is left out is not reported. `progress` and
`margin` are metrics recorded at `run_end` whose value is a number. `power` is any metric with a
`by`. `near` is a number, 0 or more, and needs `margin`.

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

- Only `into` is required. At least two items must be left to try.
- With `at`, a run gets the items on its first visit to that node at which `into` has room for two
  more. Without it, `into` must have room for two when a run begins, beside the items it starts with.
- `measure: win` needs `signals` with `win`. If `measure` is left out it is `win`, or without that the
  `progress` of the signals; with neither it is required. `win` never means a metric of that name.

## State file

- `variables`: each has `type`, `start` and optionally `lasts`.
  - `type` is `number`, `boolean` or `text`. `text` also needs `values`, the full list
    of allowed texts.
  - `lasts` is `run` (default) or `campaign`. A [campaign](RESULTS.md#campaigns) is a series
    of runs by one player.
- `collections`: ordered lists of items. Options: `active` (default false),
  `capacity`, `lasts` and `start`. **Only items in an active collection react to events.** Moving
  an item into a full collection is an error, so guard it with an `if`.
  - `start` gives the items it holds at first, as a map from item to number, such as
    `{ jab: 4, block: 4 }`, up to 10,000 in all. If it lasts a `campaign`, only a new player gets them.
  - A collection can hold several copies of an item. Copies with the same counters are
    interchangeable, so taking one takes the first.
- `tables`: named lookups from a number or text key to a number, read as
  `floor_target[floor]`. A missing key is an error.

## Items file

Each item has optional `tags` (list), `attrs` (number, boolean or text values),
`counters`, `modifiers` and `abilities`. An attribute must have the same type on every item that has it.

A modifier has an `event`, an optional `if`, and a `do` list of effects. Inside it,
`item` is the item that owns the modifier.

Counters are numbers that belong to one copy of an item, each given with its starting
value. Formulas read them as `item.hits`, and `set` and `add` change them. This charm deals 10
extra damage on every third attack:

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

- Two copies count separately, and a copy keeps its counters when it moves. One drawn from
  `items` is new, so its counters are at their starting values.
- Counters can be changed wherever `item` is available in a `do` list: in the item's own
  modifiers and abilities, and for the picked item at a `pick` node.
- An item cannot have a counter and an attribute of the same name. `sum(charms, 'hits')` adds
  up a counter as it does an attribute.

An ability is what an item does when the player uses it, as when playing a card. Each is
named, and has an optional `if` and a `do` list, where `item` is the item itself:

```yaml
jab:
  attrs: { cost: 1 }
  abilities:
    play: { if: "item.cost <= energy", do: [{ add: energy, by: "-item.cost" }, { add: foe, by: -6 }] }
```

A `pick` node with `{ use: play }` in its `do` offers only the items that have a `play`
ability whose `if` is true, and runs it for the one picked. An ability works in any
collection, active or not.

## Statuses file

Each status has `modifiers` and `expires: { after: 2, event: fight_end }`.

- **Statuses stack.** Each gain adds a stack with its own countdown. Gaining a
  three-round status in round 1 and again in round 2 gives two stacks in rounds 2 and 3,
  and one in rounds 1 and 4.
- Modifiers run once per stack, oldest first. Two stacks of `add: damage, by: 1` add 2,
  but two stacks of `set: mult, to: "mult * 2"` multiply by 4.
- Only stacks held when an event is raised react to it and count it. A stack reacts
  before the event counts towards its expiry, so its last event still has its effect.
- A reaction can raise another event, which is finished first. A stack that ends there no
  longer reacts to the outer event.
- `after` may be a formula, worked out once for each stack when it is gained. Anything but
  a whole number of 1 or more is an error; use `floor` to round.
- `stacking` is optional and names a [module](#modules) that decides how stacks end. It
  runs when a stack of that status is gained, and after an event has counted towards the
  expiry of at least one.

| Built-in stacking module | Rule |
|---|---|
| `separate` (default) | Each stack ends when its own countdown runs out |
| `together` | Stacks that have run out stay active until every stack has run out, then all end at once. With a `when` condition, it applies only while that is true; otherwise it acts as `separate` |

Items can therefore change how a status stacks. Here, owning any item tagged `steady`
keeps the highest stack until the last one runs out, and each `lasting` item adds a fight:

```yaml
focused:
  expires: { after: "2 + count(owned, 'lasting')", event: fight_end }
  stacking: { module: together, with: { when: "count(owned, 'steady') > 0" } }
```

## Effects

| Effect | Meaning |
|---|---|
| `{ set: mult, to: "mult * 2" }` | Replace a variable |
| `{ add: gold, by: 2 }` | Add to a number variable |
| `{ add: item.hits, by: 1 }`, `{ set: item.hits, to: 0 }` | Change a [counter](#items-file) of the item |
| `{ emit: strike }` | Raise an event |
| `{ gain: focused }` | Add one stack of a status |
| `{ use: play }` | Run the picked item's ability of that name. Only allowed in a `pick` node's `do`, and only once |
| `{ move: item, to: owned }` | Move the picked item to the end of a collection. Only allowed in a `pick` node's `do` and in an ability, once in each |
| `{ move: all, from: discard, to: deck }` | Move every item of a collection to the end of another, keeping their order. Only allowed in a node's `do` and in an ability |
| `{ move: all, from: owned, to: owned, if: "tagged(item, 'multiplier')" }` | With an `if`, move only the items for which it is true. `item` means each item of `from` in turn, its counters included, and the condition is worked out for all of them before any moves. Both those moved and those left keep their order and their counters. `from` and `to` may then be the same, which moves those items to its end |
| `{ module: my_rule, with: { size: 2 } }` | Run a [module](#modules), then apply the effects it returns |

The effects in a list run in order, and each sees the changes made before it.

An ability's `move: item` moves the item from wherever it is by then. So a node can put a
played card in the discard pile first, and a card that is used up can then move itself on:
`do: [{ move: item, to: discard }, { use: play }]`.

When an event is raised, items react first (collections in declared order, then item
order, then modifier order), then statuses (oldest stack first, whatever its status), then
metrics are recorded, and last the event counts towards expiry. A modifier's `if` is worked
out when its turn comes, so it sees what earlier modifiers changed.

## Graph files

One graph per file: `id`, `entry` and `nodes`. Nodes only link within their own graph.

| `type` | Fields |
|---|---|
| `effect` | `do`, `next` |
| `check` | `cases`: list of `{ if, next }`; `else`. First match wins |
| `chance` with `outcomes` | Named outcomes with `weight` and optional `do` and `next`; `next` on the node is the default |
| `chance` with `module` | `module`, optional `with`, and named `outcomes` with optional `do` and `next` but no `weight`; the [module](#modules) picks the outcome. `next` on the node is the default |
| `chance` with `draw` | `from` (`items` or a collection), `count`, `into`, optional `exclude` (collections), `weight` and `keep`; `next` |
| `choice` with `options` | Named options with optional `if`, `do` and `next`; `next` on the node is the default |
| `choice` with `pick` | `pick: { from, if }`, `do`, `next`, and `pass`, the node to go to if nothing is picked |
| `call` | `graph`; `next`, either one node or a map from each outcome of that graph to a node |
| `end` | Optional `outcome` and `do` |

- Weights are relative and need not add up to 100. A weight of 0 means never. A negative
  weight is an error, and so is a node whose weights are all zero.
- `draw` empties `into`, then works out every weight once and draws without replacement.
  Items end up in the order drawn. If fewer items are available, it draws what there is; an
  item of weight 0 is not available. `count` cannot be more than the capacity of `into`.
- `from: items` draws from every item in the project, one copy of each. `from: deck` takes
  items out of that collection, and each copy in it has its own weight. The pile itself
  need not be shuffled, as each draw is random.
- With `keep`, a condition, a draw adds to what is in `into` whenever it is true, and stops
  if `into` becomes full. This refills a hand, or stocks a shop one slot at a time. Items
  already there can be drawn again unless `exclude` lists `into` too.
- At a `choice` node, the player's [policy](#policies-file) decides. An option is available
  if its `if` is true or left out. Having no available option is an error.
- `pick` offers each item of `from` whose `if` is true, copies included, and passing, which is always
  possible. In its `do`, `item` still means the picked item after it has moved.
- An `end` in the start graph ends the run. In a called graph it returns to the caller.
- `next` can map outcomes only if every `end` in the called graph has an `outcome`.
- Every node must be reachable from `entry`.

## Policies file

A policy is one kind of player. Each run follows one policy.

- `type: random` picks evenly among the available options. At a `pick` node, each item is
  one option and passing is another.
- `type: weighted` picks the highest score; the first wins a tie. `scores` maps
  `graph.node` to a formula for each option, or `pick` and `pass`. Every choice node
  must be covered. `pick` is worked out for each item; `pass` comes last, so an item wins a
  tie with it. Options that are not available are not scored.

## Metrics file

Each metric has a `value` formula, `at` (an event or `run_end`) and optionally `by`, a
formula to group results. `value` is a number or a boolean; `by` can also be a text.

- A metric at an event is recorded each time the event is raised, after everything has
  reacted to it. One at `run_end` is recorded once, after the last node's `do`.
- `run_end` metrics are also reported for each outcome, so `"score - target"` at `run_end`
  shows by how much losing runs lost.

[RESULTS.md](RESULTS.md) describes what is reported.

## Formulas

Numbers, `true`, `false`, `'text'`, variables, `item.attr`, `table[key]`, `+ - * /`,
`== != < <= > >=`, `and or not`, parentheses, and these functions:

| Function | Result |
|---|---|
| `count(owned)`, `count(owned, 'crit')` | Items in a collection, or those with a tag |
| `sum(owned, 'cost')` | Total of an attribute or counter |
| `highest(owned, 'cost')`, `lowest(owned, 'cost')` | The largest or smallest value of a number attribute or counter among the items that have it; 0 if none has it |
| `tagged(item, 'crit')` | Whether the item has a tag |
| `if(condition, a, b)` | `a` when true, otherwise `b` |
| `min(a, b)`, `max(a, b)`, `floor(a)` | As usual |

- **Order of operations**, tightest first: `-x`, `* /`, `+ -`, comparisons, `not`, `and`,
  `or`. Comparisons do not chain: write `1 < x and x < 5`.
- **Types are checked at load.** `==` and `!=` compare two values of the same type; the
  other comparisons and arithmetic need numbers.
- **Misspelt texts are errors at load:** a tag no item has, or a comparison that could
  never be true, such as `item.rarity == 'comon'`.
- `if`, `and` and `or` work out only the parts they need, so they can guard the rest:
  `"swings > 0 and score / swings > 2"`.
- `item` is available in an item's modifiers and abilities, a draw's `weight`, a `pick` node's `if` and
  `do`, a `move: all`'s `if`, and a policy's `pick` score.
- `item.attr` is an error if that item lacks the attribute. `sum` counts it as 0, and `highest` and `lowest`
  leave it out.
- Dividing by zero, and results too large to represent, are errors.

## Modules

A module is named Rust logic, for rules that formulas cannot express. Some are built in;
a project can add its own. Both kinds are used in the same way:

| Where | How | The module returns |
|---|---|---|
| Any `do` list | `{ module: name, with: { ... } }` | Effects to apply, in order |
| `chance` node | `module: name`, `with: { ... }` | The weight of each outcome |
| Status | `stacking: { module: name, with: { ... } }` | Which stacks end, and what is left of each countdown |
| Any formula | `"name(a, b)"` | A value |

- `with` is optional. The module says which entries it takes, and which it needs. An entry
  is a value or a formula, the name of one of the node's outcomes, or a list or map of
  these. All its formulas are worked out each time the module runs. `with` takes no `note`.
- A `do` module reads the state as it was when it started. Its effects are applied after it
  finishes; they can be `set`, `add`, `emit` and `gain`.
- A `chance` module that gives weights without using randomness can be solved exactly. One
  that needs random numbers, such as to deal cards, can roll them and then give a weight to
  one outcome only.
- Only `do` and `chance` modules may use randomness, and only from the engine.
- A `do` or `chance` module can leave notes, such as the cards it dealt. They are shown in a
  [trace](RESULTS.md) and change nothing else.

### `table`: odds for each target

For `chance` nodes. Each target has its own weights; an outcome it leaves out never happens.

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

For `chance` nodes. It picks a point near where the player aims, and the region holding
that point gives the outcome. It uses random numbers, so unless `size` is 0 it can only be
simulated, not solved exactly.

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
- `outline` is optional and makes the spread irregular. It lists how far the spread reaches,
  as multiples of `size`, in directions spaced evenly and anticlockwise from that of `x`.
  Between two directions the reach changes evenly with the angle. Without it, the spread
  is a circle.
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
|---|---|
| `circle` | `x`, `y`, `radius` |
| `polygon` | A list of three or more corners, each `{ x, y }` |
| `ring` | `x`, `y`, `inner`, `outer`, and optionally `from` and `to`: the angles, in degrees, of a sector that runs anticlockwise from one to the other. An angle is measured anticlockwise from the direction of `x`, with `y` pointing up |

A sector can pass through 0: `from: 350, to: 10` is 20 degrees wide.

## Editor drop-downs

`mcb schema <project>` writes JSON Schemas to `.mcb/schema/` in the project. They include
the project's own names, so VS Code offers its events, statuses, nodes and so on. This
needs the Red Hat YAML extension, with the project folder itself open. Once the schemas
exist, `mcb validate` refreshes them.

- Formulas get no suggestions, but `mcb validate` checks them.
- Inside `{ ... }`, a drop-down may stay empty until you type the first letter.
