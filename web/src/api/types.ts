// Generated from the Rust types by crates/server/src/types.rs. Do not edit.
// To update it:
//   MCB_UPDATE_TYPES=1 cargo test -p mcbuilder-server --locked types

/**
 * The shares of the recordings in bins of equal width. A bin holds the values
 * from its lower edge up to, but not including, its upper edge.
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
 * The 95% interval of the mean; `None` if only one player recorded any.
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
 * `None` if every policy has at most 50 different values here, if this one
 * recorded nothing, or if the numbers are too extreme for finite edges.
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
 * The 95% interval of the mean; `None` if only one player recorded any.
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
 * `None` if every policy has at most 50 different values here, if this one
 * recorded nothing, or if the numbers are too extreme for finite edges.
 */
bins: Bins | null, };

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
errors?: Array<ProjectMistake>, };

/**
 * How long players take to see an outcome.
 */
export type First = { outcome: string | null, players: number, 
/**
 * The share of players who saw it at all.
 */
reached: number, low: number, high: number, 
/**
 * Runs until the first, counting the one that has it; `None` if beyond
 * the campaign.
 */
quantiles: Quantiles<number | null>, };

/**
 * The differences between two policies: the first less the second.
 */
export type Gap = { policy: string | null, other: string | null, 
/**
 * In the share of runs won; `None` without `win`.
 */
win: Difference | null, 
/**
 * In the mean of `progress`; `None` without it.
 */
progress: Difference | null, };

/**
 * The value of a variable or metric, in its own type.
 */
export type GroupValue = number | boolean | string;

/**
 * A job as it is sent.
 */
export type Job = { id: number, fingerprint: string, request: JobSettings, state: "running" | "done" | "failed" | "cancelled", done: number, total: number, seconds: number, message: string | null, 
/**
 * Left out of lists.
 */
report?: Report | null, };

export type JobKind = "run";

/**
 * The body of a request to start a job.
 */
export type JobRequest = { kind: JobKind, policies?: Array<string>, seed?: number, campaign?: number, runs?: number, };

/**
 * What a job was asked to do, with everything filled in.
 */
export type JobSettings = { kind: JobKind, policies: Array<string>, seed: number, campaign: number, 
/**
 * Of each policy, in whole campaigns.
 */
runs: number, };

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

export type ProjectOverview = { fingerprint: string, name: string | null, errors: Array<ProjectMistake>, policies: Array<string>, metrics: Array<ProjectMetric>, };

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
 * Between each pair of policies; empty if there are none to give.
 */
gaps: Array<Gap>, policies: Array<PolicyReport>, };

/**
 * The `signals` of `game.yaml`, with `None` for what is left out.
 */
export type Signals = { win: string | null, progress: string | null, margin: string | null, near: number | null, power: string | null, };

/**
 * Sampled recordings. Without any, only `count` and `values` say something.
 */
export type Summary = { count: number, mean: number | null, 
/**
 * The 95% interval of the mean; `None` if only one player recorded any.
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
 * `None` if every policy has at most 50 different values here, if this one
 * recorded nothing, or if the numbers are too extreme for finite edges.
 */
bins: Bins | null, };

/**
 * How often a value was recorded.
 */
export type ValueShare = { value: number, 
/**
 * Of the recordings summarized.
 */
share: number, };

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
 * The longest of them, cut off or not; 0 if there are none.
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
 * `stopped` of `reached`; `None`, as are `low` and `high`, if none
 * reached it.
 */
share: number | null, low: number | null, high: number | null, };
