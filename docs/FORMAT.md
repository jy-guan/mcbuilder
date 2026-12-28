# Project format

A project is a folder with a `game.yaml`, which links to the other files.
[examples/tower](../examples/tower) is a complete example of everything here.

## Rules that apply everywhere

- **Names are keys.** `whetstone:` defines an item called `whetstone`. Defining a
  name twice is an error, including across files.
- **Names** use lowercase letters, digits and `_`, and start with a letter.
- **Unknown fields are errors**, so a typo is never silently ignored.
- **Order is kept.** Items, outcomes, options and modifiers run in file order.
- Any definition may have a `note:`. Use it instead of a comment: the web app will
  rewrite these files, and comments would be lost.
- Avoid `on`, `yes` and `no` as names; some YAML tools read them as booleans.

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
| `events` | Names of every event the project raises. `run_end` is built in and cannot be declared |
| `limits` | Optional. `steps` per run (default 10000) and `event_depth` (default 10). Exceeding either is an error |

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

## Effects

| Effect | Meaning |
|---|---|
| `{ set: mult, to: "mult * 2" }` | Replace a variable |
| `{ add: gold, by: 2 }` | Add to a number variable |
| `{ emit: strike }` | Raise an event |
| `{ gain: focused }` | Add one stack of a status |
| `{ move: item, to: owned }` | Move the picked item. Only allowed in a `pick` node's `do` |

When an event is raised, items react first (collections in declared order, then item
order, then modifier order), then statuses (oldest stack first), then metrics are recorded.

## Graph files

One graph per file: `id`, `entry` and `nodes`. Nodes only link within their own graph.

| `type` | Fields |
|---|---|
| `effect` | `do`, `next` |
| `check` | `cases`: list of `{ if, next }`; `else`. First match wins |
| `chance` with `outcomes` | Named outcomes with `weight` and optional `do` and `next`; `next` on the node is the default |
| `chance` with `draw` | `from: items`, `count`, `into`, optional `exclude` (collections) and `weight`; `next` |
| `choice` with `options` | Named options with optional `if`, `do` and `next`; `next` on the node is the default |
| `choice` with `pick` | `pick: { from, if }`, `do`, `next`, and `pass`, the node to go to if nothing is picked |
| `call` | `graph`; `next`, either one node or a map from each outcome of that graph to a node |
| `end` | Optional `outcome` and `do` |

- Weights are relative and need not add up to 100.
- `draw` empties `into`, then draws without replacement. If fewer items are available,
  it draws what there is.
- An `end` in the start graph ends the run. In a called graph it returns to the caller.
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

## Editor drop-downs

`mcb schema <project>` writes JSON Schemas to `.mcb/schema/` in the project. They include
the project's own names, so VS Code offers its events, statuses, nodes and so on.
`mcb validate` refreshes them. This needs the Red Hat YAML extension. Formulas get no
suggestions, but `mcb validate` checks them.
