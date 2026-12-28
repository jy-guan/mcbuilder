# Project format

A project is a folder with a `game.yaml`, which links to the other files.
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
  the name of a formula function.

**Values and formulas.** Where a formula is allowed, a YAML number or boolean is a
plain value and a YAML string is always a formula: `by: 1`, `by: "2 + floor"`.
Text inside a formula takes single quotes: `"tagged(item, 'crit')"`.

## game.yaml

| Field | Meaning |
|---|---|
| `version` | Format version. Must be `1` |
| `name`, `note` | Optional text |
| `start` | Graph where a run begins |
| `include` | Files, relative to this one. Keys: `state`, `items`, `statuses`, `graphs`, `policies`, `metrics`. Each takes one path or a list. `state` and `graphs` are required |
| `events` | Names of every event the project raises. `run_end` is built in, cannot be declared, and can only be used as a metric's `at` |
| `limits` | Optional. `steps` per run (default 10000) and `event_depth` (default 10). Exceeding either is an error, and `event_depth` cannot be set above 100. Each node visited is one step, in called graphs too. An event raised by a node is 1 deep, and one raised by a reaction to it is 2 deep |

## State file

- `variables`: each has `type`, `start` and optionally `lasts`.
  - `type` is `number`, `boolean` or `text`. `text` also needs `values`, the full list
    of allowed texts.
  - `lasts` is `run` (default) or `campaign`.
- `collections`: ordered lists of items. Options: `active` (default false),
  `capacity` and `lasts`. **Only items in an active collection react to events.** Moving
  an item into a full collection is an error, so guard it with an `if`.
- `tables`: named lookups from a number or text key to a number, read as
  `floor_target[floor]`. A missing key is an error.

## Items file

Each item has optional `tags` (list), `attrs` (number, boolean or text values) and
`modifiers`. An attribute must have the same type on every item that has it.

A modifier has an `event`, an optional `if`, and a `do` list of effects. Inside it,
`item` is the item that owns the modifier.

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
| `{ emit: strike }` | Raise an event |
| `{ gain: focused }` | Add one stack of a status |
| `{ move: item, to: owned }` | Move the picked item. Only allowed in a `pick` node's `do` |
| `{ module: my_rule, with: { size: 2 } }` | Run a [module](#modules), then apply the effects it returns |

The effects in a list run in order, and each sees the changes made before it.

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
| `chance` with `draw` | `from: items`, `count`, `into`, optional `exclude` (collections) and `weight`; `next` |
| `choice` with `options` | Named options with optional `if`, `do` and `next`; `next` on the node is the default |
| `choice` with `pick` | `pick: { from, if }`, `do`, `next`, and `pass`, the node to go to if nothing is picked |
| `call` | `graph`; `next`, either one node or a map from each outcome of that graph to a node |
| `end` | Optional `outcome` and `do` |

- Weights are relative and need not add up to 100. A weight of 0 means never. A negative
  weight is an error, and so is a node whose weights are all zero.
- `draw` empties `into`, then works out every weight once and draws without replacement.
  Items end up in the order drawn. If fewer items are available, it draws what there is; an
  item of weight 0 is not available. `count` cannot be more than the capacity of `into`.
- An `end` in the start graph ends the run. In a called graph it returns to the caller.
- `next` can map outcomes only if every `end` in the called graph has an `outcome`.
- Every node must be reachable from `entry`.

## Policies file

- `type: random` picks evenly among the available options, including `pass`.
- `type: weighted` picks the highest score; the first wins a tie. `scores` maps
  `graph.node` to a formula for each option, or `pick` and `pass`. Every choice node
  must be covered.

## Metrics file

Each metric has a `value` formula, `at` (an event or `run_end`) and optionally `by`, a
formula to group results.

## Formulas

Numbers, `true`, `false`, `'text'`, variables, `item.attr`, `table[key]`, `+ - * /`,
`== != < <= > >=`, `and or not`, parentheses, and these functions:

| Function | Result |
|---|---|
| `count(owned)`, `count(owned, 'crit')` | Items in a collection, or those with a tag |
| `sum(owned, 'cost')` | Total of an attribute |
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
- `item` is available in an item's modifiers, a draw's `weight`, a `pick` node's `if` and
  `do`, and a policy's `pick` score.
- `item.attr` is an error if that item lacks the attribute. `sum` counts it as 0.
- Dividing by zero, and results too large to represent, are errors.

## Modules

A module is named Rust logic, for rules that formulas cannot express. Some are built in;
a project can add its own. Both kinds are used in the same way:

| Where | How | The module returns |
|---|---|---|
| Any `do` list | `{ module: name, with: { ... } }` | Effects to apply, in order |
| `chance` node | `module: name`, `with: { ... }` | The name of an outcome |
| Status | `stacking: { module: name, with: { ... } }` | Which stacks end, and what is left of each countdown |
| Any formula | `"name(a, b)"` | A value |

- `with` is optional. Each entry is a value or a formula, worked out each time the module
  runs. The module says which entries it takes, of which type, and which it needs.
- A `do` module reads the state as it was when it started. Its effects are applied after it
  finishes; they can be `set`, `add`, `emit` and `gain`.
- Only `do` and `chance` modules may use randomness, and only from the engine.

## Editor drop-downs

`mcb schema <project>` writes JSON Schemas to `.mcb/schema/` in the project. They include
the project's own names, so VS Code offers its events, statuses, nodes and so on. This
needs the Red Hat YAML extension, with the project folder itself open. Once the schemas
exist, `mcb validate` refreshes them.

- Formulas get no suggestions, but `mcb validate` checks them.
- Inside `{ ... }`, a drop-down may stay empty until you type the first letter.
