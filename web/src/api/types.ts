// Generated from the Rust types by crates/server/src/types.rs. Do not edit.
// To update it:
//   MCB_UPDATE_TYPES=1 cargo test -p mcbuilder-server --locked types

/**
 * The shares of the records in bins of equal width. A bin holds the values from its lower edge to,
 * but not at, its upper edge.
 */
export type Bins = { 
/**
 * One more than there are bins.
 */
edges: Array<number>, shares: Array<number>, 
/**
 * The share below the first edge.
 */
below: number, 
/**
 * The share at or above the last edge.
 */
above: number, };

/**
 * The recordings with one value of `by`.
 */
export type ByGroup = { group: GroupValue, 
/**
 * In an exact report, the chance it covers.
 */
share?: number, count: number, mean: number | null, 
/**
 * The 95% interval of the mean. `None` if only one player has records.
 */
low: number | null, high: number | null, 
/**
 * The sample standard deviation.
 */
sd: number | null, min: number | null, max: number | null, quantiles: Quantiles<number | null>, 
/**
 * `None` if there are more than 50 different values.
 */
values: Array<ValueShare> | null, 
/**
 * `None` if every policy has at most 50 different values here, or if this one has no records.
 * Also `None` if the numbers are too extreme for finite edges.
 */
bins: Bins | null, };

/**
 * The recordings of runs with one outcome.
 */
export type ByOutcome = { outcome: string | null, 
/**
 * In an exact report, the chance it covers.
 */
share?: number, count: number, mean: number | null, 
/**
 * The 95% interval of the mean. `None` if only one player has records.
 */
low: number | null, high: number | null, 
/**
 * The sample standard deviation.
 */
sd: number | null, min: number | null, max: number | null, quantiles: Quantiles<number | null>, 
/**
 * `None` if there are more than 50 different values.
 */
values: Array<ValueShare> | null, 
/**
 * `None` if every policy has at most 50 different values here, or if this one has no records.
 * Also `None` if the numbers are too extreme for finite edges.
 */
bins: Bins | null, };

/**
 * A number of runs, its share of a whole, and the 95% interval of that.
 */
export type Chance = { runs: number, share: number, low: number, high: number, };

/**
 * The runs that take one more step, or chain of steps, from a node.
 */
export type Child = { 
/**
 * The steps from the node to this one.
 */
chain: Array<TreeStep>, 
/**
 * Whether all its runs have ended.
 */
leaf: boolean, 
/**
 * Whether it is among those shown, rather than the others.
 */
shown: boolean, policies: Array<ChildPolicy>, };

export type ChildPolicy = { 
/**
 * The chance of the step: of the parent's runs. `None` if the policy has
 * none there.
 */
step: Chance | null, 
/**
 * The chance of arrival there: of all runs. Its `runs` are those of the child.
 */
here: Chance, 
/**
 * The exact chances, where the policy has a spread at the parent.
 */
exact?: ExactStep, };

/**
 * What a policy did at one `choice` node.
 */
export type ChoiceReport = { 
/**
 * The graph and name of the node.
 */
node: string, 
/**
 * Runs that reached it.
 */
runs: number, visits: number, 
/**
 * Visits with at least two different options.
 */
open: number, 
/**
 * In file order: items in the order of the items file, then a pass. It leaves out items that
 * were never available.
 */
options: Array<OptionCount>, };

/**
 * A collection, and for each item that any run holds, the share of runs that hold at least one
 * copy. The most held come first.
 */
export type CollectionHere = { collection: string, items: Array<ItemShare>, };

/**
 * What a pair of items did.
 */
export type Combo = { 
/**
 * In file order.
 */
items: [string, string], 
/**
 * `both - A - B + neither`. It is `None`, as are `both` and `alone`, if no run got the items.
 */
combo: Difference | null, 
/**
 * From a run with neither.
 */
both: Difference | null, 
/**
 * From a run with neither, in the order of `items`.
 */
alone: [Difference, Difference] | null, held: Held, };

/**
 * The pairs of one policy.
 */
export type CombosPolicy = { policy: string | null, 
/**
 * Runs that got the items, in the measure stage.
 */
granted: number, 
/**
 * The measure in those runs with neither item. `None` if there were none.
 */
normal: Mean | null, 
/**
 * `None` without a screen, or if no pair that it left out made a difference in it.
 */
could_miss: CouldMiss | null, 
/**
 * The highest combo first. It is empty if no run got the items in the screen.
 */
pairs: Array<Combo>, };

/**
 * Which pairs of items add the most to each other, or the least.
 */
export type CombosReport = { 
/**
 * The project's name, if it has one.
 */
project: string | null, seed: number, 
/**
 * Runs of each policy with which the reported pairs are measured.
 */
runs: number, 
/**
 * Runs for the first try of every pair. 0 without a screen.
 */
screen: number, top: number, measure: Measure, 
/**
 * The collection that receives the items.
 */
into: string, 
/**
 * The node they are given before, or `None` for the start of a run.
 */
at: string | null, 
/**
 * The items tried, in file order.
 */
items: Array<string>, 
/**
 * The number of pairs of them.
 */
tried: number, policies: Array<CombosPolicy>, };

/**
 * The smallest combos that the screen would probably keep. The pairs may lack weaker ones.
 */
export type CouldMiss = { 
/**
 * The smallest above 0.
 */
above: number, 
/**
 * The smallest below 0. It is `None` if `top` is 1, which keeps none of the lowest.
 */
below: number | null, };

/**
 * A difference with its 95% interval.
 */
export type Difference = { difference: number, 
/**
 * `None`, as is `high`, if there is only one player.
 */
low: number | null, high: number | null, };

/**
 * The runs that ended at a node.
 */
export type EndShare = { node: string, outcome: string | null, runs: number, share: number, low: number, high: number, };

/**
 * An answer that says what is wrong.
 */
export type ErrorBody = { message: string, 
/**
 * The mistakes of the project, if it has any.
 */
errors?: Array<ProjectMistake>, 
/**
 * For a path that no run takes, the longest part of it that runs do.
 */
taken?: Array<TreeStep>, };

/**
 * What the exact numbers of a node follow from.
 */
export type ExactBasis = { "kind": "start", 
/**
 * How many states the spread here has.
 */
states: number, } | { "kind": "shared", 
/**
 * The path of that node.
 */
at: Array<TreeStep>, 
/**
 * Why the start does not work.
 */
why: string, 
/**
 * The runs of that node.
 */
runs: number, 
/**
 * How many states the spread here has.
 */
states: number, } | { "kind": "none", why: string, };

/**
 * The chance of an end at a node.
 */
export type ExactEnd = { node: string, outcome: string | null, share: number, };

/**
 * How the runs of a node end, worked out exactly from its spread. The chances are of the runs
 * there.
 */
export type ExactFollows = { 
/**
 * Every `end` node of the start graph, in file order.
 */
ends: Array<ExactEnd>, outcomes: Array<ExactOutcome>, 
/**
 * Each metric recorded at `run_end`.
 */
metrics: Array<ExactMetric>, 
/**
 * The chance of no finish within the step limit.
 */
unfinished: number, 
/**
 * How many states were followed.
 */
states: number, };

/**
 * The exact mean of a metric over the runs of a node.
 */
export type ExactMetric = { metric: string, 
/**
 * `number` or `boolean`.
 */
type: "number" | "boolean", 
/**
 * `None` if no run finishes.
 */
mean: number | null, };

/**
 * The exact numbers of one policy at a node.
 */
export type ExactNode = { basis: ExactBasis, 
/**
 * The chance of arrival here, of all runs. Only with a basis from the start.
 */
here?: number, 
/**
 * The chance, from here, of reaching the step limit before the next step. 0 without a spread.
 */
unfinished: number, 
/**
 * How the runs here end. `None` without a spread, or if it cannot be worked out.
 */
follows?: ExactFollows, 
/**
 * Why `follows` is missing, when there is a spread.
 */
unsolved?: string, };

/**
 * The chance of an outcome.
 */
export type ExactOutcome = { outcome: string | null, share: number, };

/**
 * The exact chance of a child, for one policy.
 */
export type ExactStep = { 
/**
 * The chance of the whole chain, of the parent's runs.
 */
step: number, 
/**
 * The chance of arrival there, of all runs. Only with a basis from the start.
 */
here?: number, };

/**
 * How long players take to see an outcome.
 */
export type First = { outcome: string | null, players: number, 
/**
 * The share of players who saw it at all.
 */
reached: number, low: number, high: number, 
/**
 * Runs until the first one, which the number includes. `None` if beyond the campaign.
 */
quantiles: Quantiles<number | null>, };

/**
 * How the runs of a node end.
 */
export type Follows = { 
/**
 * Every `end` node of the start graph, in file order.
 */
ends: Array<EndShare>, outcomes: Array<OutcomeShare>, 
/**
 * Each metric recorded at `run_end`.
 */
metrics: Array<MetricMean>, };

/**
 * What a search found. Every share is of all runs of a policy.
 */
export type Found = { search: Searched, 
/**
 * Why something named can never be a step.
 */
notes: Array<string>, 
/**
 * For each policy, the runs that found it anywhere.
 */
policies: Array<Chance>, 
/**
 * The paths to the first steps found, the most likely first.
 */
paths: Array<FoundPath>, 
/**
 * The paths that are not listed.
 */
others: OtherPaths, 
/**
 * For an item, each collection that held it in some run, in the order of the project.
 */
held: Array<HeldIn>, };

/**
 * The runs whose first step found is at the end of a path.
 */
export type FoundPath = { 
/**
 * From the start. It is empty for what the start has.
 */
path: Array<TreeStep>, 
/**
 * `None` for a policy with no run there.
 */
policies: Array<Chance | null>, };

/**
 * The differences between two policies: the first less the second.
 */
export type Gap = { policy: string | null, other: string | null, 
/**
 * In the share of won runs. `None` without `win`.
 */
win: Difference | null, 
/**
 * In the mean of `progress`. `None` without it.
 */
progress: Difference | null, };

/**
 * The value of a variable or metric, in its own type.
 */
export type GroupValue = number | boolean | string;

/**
 * How often normal runs held both items at once.
 */
export type Held = { runs: number, 
/**
 * Of all the runs.
 */
share: number, low: number, high: number, };

/**
 * For an item: the runs that had it in one collection.
 */
export type HeldIn = { collection: string, 
/**
 * For each policy, the runs whose collection held it after some step, or at the start.
 */
policies: Array<Chance>, 
/**
 * The paths to the first step after which the collection held it, the most likely first.
 */
paths: Array<FoundPath>, 
/**
 * The paths that are not listed.
 */
others: OtherPaths, };

export type ItemShare = { item: string, share: number, };

/**
 * A job as it is sent.
 */
export type Job = { id: number, fingerprint: string, request: JobSettings, state: "running" | "done" | "failed" | "cancelled", done: number, total: number, seconds: number, message: string | null, 
/**
 * Left out of lists.
 */
report?: JobReport | null, };

export type JobKind = "run" | "options" | "combos" | "tree";

/**
 * The report of a job, as its kind has it.
 */
export type JobReport = Report | OptionsReport | CombosReport | TreeReport;

/**
 * The body of a request to start a job.
 */
export type JobRequest = { kind: JobKind, policies?: Array<string>, seed?: number, campaign?: number, 
/**
 * The default is that of the command that `kind` names.
 */
runs?: number, 
/**
 * This and the next two are only for combos.
 */
screen?: number, top?: number, measure?: string, 
/**
 * Only for trees: the graphs whose steps are shown.
 */
unfold?: Array<string>, };

/**
 * What a job was asked to do, with everything filled in.
 */
export type JobSettings = { kind: JobKind, policies: Array<string>, seed: number, campaign: number, 
/**
 * Of each policy, in whole campaigns.
 */
runs: number, 
/**
 * This and the next two are only for combos.
 */
screen?: number, top?: number, measure?: string, 
/**
 * Only for trees.
 */
unfold?: Array<string>, };

/**
 * The runs that did not end with `win`.
 */
export type Losses = { 
/**
 * Their values of `margin`.
 */
margin: Summary, 
/**
 * `None` without `near` or a loss.
 */
near: Near | null, };

/**
 * What a name stood for.
 */
export type Matched = "node" | "way" | "item";

/**
 * A mean, or for `win` a share, with its 95% interval.
 */
export type Mean = { mean: number, 
/**
 * `None`, as is `high`, for a metric if only one player had a test.
 */
low: number | null, high: number | null, };

/**
 * Something that is measured of how a run ends.
 */
export type Measure = { 
/**
 * `win`, or the name of a metric.
 */
measure: string, 
/**
 * `outcome` for `win`, and `metric` for a metric.
 */
of: "outcome" | "metric", 
/**
 * `number` or `boolean`. `win` is boolean.
 */
type: "number" | "boolean", };

/**
 * The mean of a metric over the runs of a node.
 */
export type MetricMean = { metric: string, 
/**
 * `number` or `boolean`.
 */
type: "number" | "boolean", mean: number, 
/**
 * The 95% interval. `None` with one run.
 */
low: number | null, high: number | null, };

/**
 * One metric, summarized as a whole and in parts.
 */
export type MetricReport = { metric: string, 
/**
 * The event it is recorded at, or `run_end`.
 */
at: string, 
/**
 * `number` or `boolean`.
 */
type: "number" | "boolean", all: Summary, 
/**
 * For each value of `by`, in order.
 */
by: Array<ByGroup>, 
/**
 * For each outcome, if recorded at `run_end`.
 */
outcomes: Array<ByOutcome>, };

/**
 * The losses that were near misses.
 */
export type Near = { runs: number, 
/**
 * Of the losses.
 */
share: number, low: number, high: number, };

/**
 * A node's numbers for one policy.
 */
export type NodePolicy = { policy: string | null, 
/**
 * The chance of arrival here: of all runs.
 */
here: Chance, 
/**
 * `None` if no run of this policy gets here, as is `state`.
 */
follows: Follows | null, state: StateHere | null, exact: ExactNode, 
/**
 * What the force changes, at a node whose last step is forced, for a policy with runs there.
 */
what_if?: WhatIf, };

/**
 * The body of a request to open a node.
 */
export type OpenRequest = { 
/**
 * From the start. It is empty for the start itself.
 */
path: Array<PathStep>, };

/**
 * An opened node.
 */
export type Opened = { 
/**
 * The path asked for.
 */
path: Array<TreeStep>, 
/**
 * For the root only: the steps that every run begins with. The node is
 * the runs after them.
 */
chain: Array<TreeStep>, 
/**
 * The node's numbers, for each policy.
 */
policies: Array<NodePolicy>, 
/**
 * Every child, those with the highest chance first.
 */
children: Array<Child>, 
/**
 * The children that are not shown.
 */
others: Others, 
/**
 * One for each policy after the first, against the first.
 */
gaps: Array<TreeGap>, 
/**
 * The options and items of a choice that a policy did not take, on the way to each child or
 * at this node. Each is a node of its own, which a path can open. Those of the children come
 * first, in their order, and then those of this node.
 */
untaken: Array<Untaken>, };

/**
 * One option of a `choice` node.
 */
export type OptionCount = { 
/**
 * Its name, or that of the item. `None` for a pass.
 */
option: string | null, 
/**
 * Visits at which it was available.
 */
available: number, taken: number, };

/**
 * What an option gave of one measure.
 */
export type OptionResult = { mean: number, low: number | null, high: number | null, 
/**
 * From the policy's own choice at the same moments.
 */
difference: Difference, 
/**
 * The share of the tests in which this option alone gave the highest.
 */
highest: number, };

/**
 * The choices of one policy.
 */
export type OptionsPolicy = { policy: string | null, choices: Array<TestedChoice>, };

/**
 * What every option of the choices is worth.
 */
export type OptionsReport = { 
/**
 * The project's name, if it has one.
 */
project: string | null, seed: number, 
/**
 * Runs of each policy.
 */
runs: number, campaign: number, 
/**
 * The `progress` of the signals, if given. It is one of the measures.
 */
progress: string | null, 
/**
 * The order of every `results` and `own`.
 */
measures: Array<Measure>, policies: Array<OptionsPolicy>, };

export type OtherPaths = { paths: number, 
/**
 * Their runs, for each policy.
 */
runs: Array<number>, };

export type OtherPolicy = { runs: number, 
/**
 * Of the runs of the node. `None` if the policy has none there.
 */
share: number | null, 
/**
 * The exact share of those not shown, where the policy has a spread at the node.
 */
exact?: number, };

/**
 * The children that are not shown.
 */
export type Others = { children: number, policies: Array<OtherPolicy>, };

/**
 * The runs that ended with an outcome.
 */
export type OutcomeShare = { 
/**
 * `None` for `end` nodes without one.
 */
outcome: string | null, runs: number, share: number, 
/**
 * The 95% interval of the share.
 */
low: number, high: number, };

export type PathStep = { node: string, way: string, 
/**
 * Whether the way is forced on the runs, whatever their policy takes.
 */
forced?: boolean, };

/**
 * What one policy did.
 */
export type PolicyReport = { 
/**
 * `None` if the project has no policies.
 */
policy: string | null, 
/**
 * In the order of the start graph's file.
 */
outcomes: Array<OutcomeShare>, 
/**
 * Every `end` node of the start graph, in file order.
 */
ends: Array<EndShare>, 
/**
 * Empty without campaigns.
 */
first: Array<First>, metrics: Array<MetricReport>, 
/**
 * Each `choice` node, in the order of the files.
 */
choices: Array<ChoiceReport>, 
/**
 * `None` if the project has no signals.
 */
signals: PolicySignals | null, };

/**
 * The signals of one policy.
 */
export type PolicySignals = { 
/**
 * `None` without `win` and `margin`.
 */
losses: Losses | null, 
/**
 * `None` without `win` and `progress`, or with more than 50 values of
 * `progress` under all the policies together.
 */
wall: Array<WallRow> | null, 
/**
 * `None` without `win` or campaigns.
 */
waits: Waits | null, };

/**
 * What a job of combos can compare.
 */
export type ProjectCombos = { 
/**
 * The one used if a job names none.
 */
measure: string, 
/**
 * Those that can be used.
 */
measures: Array<string>, };

export type ProjectMetric = { metric: string, at: string, };

/**
 * One problem in a project file.
 */
export type ProjectMistake = { 
/**
 * Path of the file, relative to the project folder.
 */
file: string, 
/**
 * Field path inside the file, such as `nodes.reward.next`. May be empty.
 */
path: string, 
/**
 * 1-based line, where known.
 */
line: number | null, 
/**
 * What is wrong.
 */
message: string, };

export type ProjectOverview = { fingerprint: string, name: string | null, errors: Array<ProjectMistake>, policies: Array<string>, metrics: Array<ProjectMetric>, 
/**
 * `null` if the project has no `combos` block.
 */
combos: ProjectCombos | null, 
/**
 * Those that a tree can unfold.
 */
graphs: Array<string>, };

/**
 * The values at 5%, 25%, 50%, 75% and 95%.
 */
export type Quantiles<T> = { "0.05": T, "0.25": T, "0.5": T, "0.75": T, "0.95": T, };

/**
 * The statistics of a simulation.
 */
export type Report = { 
/**
 * The project's name, if it has one.
 */
project: string | null, seed: number, 
/**
 * Runs of each policy.
 */
runs: number, campaign: number, 
/**
 * `None` if the project has none.
 */
signals: Signals | null, 
/**
 * Between each pair of policies. It is empty if there are none to give.
 */
gaps: Array<Gap>, policies: Array<PolicyReport>, };

/**
 * The body of a request to search a tree: a name or a formula.
 */
export type SearchRequest = { name?: string, formula?: string, };

/**
 * What was asked.
 */
export type Searched = { "kind": "name", name: string, matched: Array<Matched>, } | { "kind": "formula", formula: string, };

/**
 * The `signals` of `project.yaml`, with `None` for what is left out.
 */
export type Signals = { win: string | null, progress: string | null, margin: string | null, near: number | null, power: string | null, };

/**
 * What the runs of a node have in a variable.
 */
export type Spread = { "kind": "same", value: GroupValue, } | { "kind": "numbers", mean: number, min: number, max: number, } | { "kind": "booleans", share: number, } | { "kind": "texts", values: Array<TextShare>, };

/**
 * The state of the runs of a node as each reaches the node of its next step,
 * or its end.
 */
export type StateHere = { variables: Array<VariableHere>, collections: Array<CollectionHere>, 
/**
 * The statuses that any run holds.
 */
statuses: Array<StatusHere>, };

export type StatusHere = { status: string, 
/**
 * The share of runs that hold it.
 */
share: number, };

/**
 * Sampled recordings. Without any, only `count` and `values` say something.
 */
export type Summary = { count: number, mean: number | null, 
/**
 * The 95% interval of the mean. `None` if only one player has records.
 */
low: number | null, high: number | null, 
/**
 * The sample standard deviation.
 */
sd: number | null, min: number | null, max: number | null, quantiles: Quantiles<number | null>, 
/**
 * `None` if there are more than 50 different values.
 */
values: Array<ValueShare> | null, 
/**
 * `None` if every policy has at most 50 different values here, or if this one has no records.
 * Also `None` if the numbers are too extreme for finite edges.
 */
bins: Bins | null, };

/**
 * A `choice` node, as in a [`ChoiceReport`](super::ChoiceReport), with its
 * tests.
 */
export type TestedChoice = { node: string, runs: number, visits: number, open: number, 
/**
 * Runs with an open visit, each of which was tested once.
 */
tests: number, 
/**
 * What the own choice of the policy gives, over all tests, for each measure. It is empty
 * without tests.
 */
own: Array<Mean>, options: Array<TestedOption>, };

/**
 * One option of a `choice` node, and what it gave.
 */
export type TestedOption = { 
/**
 * `None` for a pass.
 */
option: string | null, available: number, taken: number, 
/**
 * The tests in which it was available.
 */
tests: number, 
/**
 * The share of these in which it was the policy's own choice.
 */
own: number | null, 
/**
 * For each measure. It is empty if no test had it.
 */
results: Array<OptionResult>, };

export type TextShare = { value: string, share: number, };

/**
 * How a policy differs from the first at a node: its number minus the
 * first's, with a 95% interval.
 */
export type TreeGap = { policy: string | null, 
/**
 * The first policy.
 */
other: string | null, 
/**
 * In the chance of arrival here. `None` if neither has a run here.
 */
here: Difference | null, 
/**
 * In the share of won runs of the node. `None` without `win`, or if either has no runs here.
 */
win: Difference | null, 
/**
 * In the mean of `progress` over the runs of the node. `None` likewise. It has no bounds if
 * either has a single run here.
 */
progress: Difference | null, };

/**
 * What a tree is of.
 */
export type TreeInfo = { 
/**
 * The project's name, if it has one.
 */
project: string | null, seed: number, 
/**
 * Runs of each policy.
 */
runs: number, policies: Array<string | null>, unfolded: Array<string>, 
/**
 * The metric that the signals name as `progress`, to be listed first.
 */
progress: string | null, };

export type TreeReport = { info: TreeInfo, root: Opened, };

/**
 * One step of a path: a node and the way a run took out of it.
 *
 * Two steps are equal if their node and way are, and whether they are forced.
 */
export type TreeStep = { 
/**
 * The node, as `graph.node`.
 */
node: string, 
/**
 * The outcome, option, item or items, the node a `check` went on to, or
 * for the end of a run its outcome, or `end`.
 */
way: string, 
/**
 * The graph that a folded `call` step calls, which can be unfolded.
 * [`TreeStep::parse_path`] leaves it out.
 */
graph?: string, 
/**
 * Whether the way is forced on the runs, whatever their policy takes. A path writes it as
 * `force graph.node: way`.
 */
forced?: boolean, };

/**
 * A way of a choice that a policy did not take.
 */
export type Untaken = { 
/**
 * From the start: the steps to the choice, then the forced step.
 */
path: Array<TreeStep>, 
/**
 * The child whose chain it branches from, by its place in `children`. `None` where it
 * branches at this node, or for the root, in the chain before it.
 */
child: number | null, 
/**
 * For each policy: the runs that stood at the choice and could take it.
 */
policies: Array<number>, };

/**
 * How often a value was recorded.
 */
export type ValueShare = { value: number, 
/**
 * Of the recordings summarized.
 */
share: number, };

export type VariableHere = { variable: string, spread: Spread, };

/**
 * The waits from one win to a player's next.
 */
export type Waits = { 
/**
 * Wins with a run after them.
 */
count: number, 
/**
 * Those of them with no win after them.
 */
cut_off: number, 
/**
 * The longest of them, cut or not. 0 if there are none.
 */
longest: number, 
/**
 * `None` if not reached within `longest`.
 */
quantiles: Quantiles<number | null>, };

/**
 * What happened to the runs that reached a value of `progress`.
 */
export type WallRow = { value: number, 
/**
 * Runs that ended with this value or a higher one.
 */
reached: number, 
/**
 * Of all runs.
 */
reached_share: number, 
/**
 * Runs that ended with this value and did not win.
 */
stopped: number, 
/**
 * `stopped` of `reached`. It is `None`, as are `low` and `high`, if no run reached it.
 */
share: number | null, low: number | null, high: number | null, };

/**
 * How a forced step changes the runs that took it: each run forced, against the same run as the
 * ends before the force have it.
 */
export type WhatIf = { 
/**
 * The runs that could take it, of those that stood there.
 */
runs: number, stood: number, 
/**
 * In the share of won runs. `None` without `win`.
 */
win: Difference | null, 
/**
 * In the mean of `progress`. `None` without `progress`. It has no bounds with a single run,
 * unless no run changed.
 */
progress: Difference | null, };
