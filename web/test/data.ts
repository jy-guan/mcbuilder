import type { MetricReport, PolicyReport, Report, Summary } from '../src/api/types.ts';

const none = { '0.05': null, '0.25': null, '0.5': null, '0.75': null, '0.95': null };

export function summary(change: Partial<Summary> = {}): Summary {
  return {
    count: 10,
    mean: 2,
    low: 1,
    high: 3,
    sd: 1,
    min: 0,
    max: 4,
    quantiles: { '0.05': 0, '0.25': 1, '0.5': 2, '0.75': 3, '0.95': 4 },
    values: [{ value: 2, share: 1 }],
    bins: null,
    ...change,
  };
}

export const nothing = summary({
  count: 0,
  mean: null,
  low: null,
  high: null,
  sd: null,
  min: null,
  max: null,
  quantiles: none,
  values: [],
});

export function metric(change: Partial<MetricReport> = {}): MetricReport {
  return {
    metric: 'score',
    at: 'run_end',
    type: 'number',
    all: summary(),
    by: [],
    outcomes: [],
    ...change,
  };
}

export function policy(name: string | null, metrics: MetricReport[] = []): PolicyReport {
  const share = { runs: 10, share: 1, low: 0.7, high: 1 };
  return {
    policy: name,
    outcomes: [{ outcome: null, ...share }],
    ends: [
      { node: 'done', outcome: null, ...share },
      { node: 'unused', outcome: null, runs: 0, share: 0, low: 0, high: 0.3 },
    ],
    first: [],
    metrics,
    choices: [],
    signals: null,
  };
}

export function report(policies: PolicyReport[]): Report {
  return { project: 'Test', seed: 1, runs: 10, campaign: 1, signals: null, gaps: [], policies };
}
