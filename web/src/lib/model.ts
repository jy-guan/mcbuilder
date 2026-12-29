// Finding things in a report. No statistics are worked out here.

import type {
  ByGroup,
  CombosReport,
  GroupValue,
  Job,
  MetricReport,
  OptionsReport,
  PolicyReport,
  Report,
  Summary,
  TreeReport,
} from '../api/types.ts';
import { number, outcomeName } from './format.ts';

// A job's kind says which report it has.

export function runReport(job: Job | undefined): Report | null {
  return job?.request.kind === 'run' ? ((job.report ?? null) as Report | null) : null;
}

export function optionsReport(job: Job | undefined): OptionsReport | null {
  return job?.request.kind === 'options' ? ((job.report ?? null) as OptionsReport | null) : null;
}

export function combosReport(job: Job | undefined): CombosReport | null {
  return job?.request.kind === 'combos' ? ((job.report ?? null) as CombosReport | null) : null;
}

export function treeReport(job: Job | undefined): TreeReport | null {
  return job?.request.kind === 'tree' ? ((job.report ?? null) as TreeReport | null) : null;
}

export type PartKind = 'all' | 'group' | 'outcome';

/** A part of a metric's recordings: all of them, a group or an outcome. */
export interface Part {
  key: string;
  kind: PartKind;
  label: string;
}

export const ALL: Part = { key: 'all', kind: 'all', label: 'All' };

export function partKey(kind: 'group' | 'outcome', value: GroupValue | null): string {
  return `${kind}:${JSON.stringify(value)}`;
}

export function groupLabel(value: GroupValue): string {
  return typeof value === 'number' ? number(value) : String(value);
}

/** The order of groups: numbers and booleans by value, text by code points. */
function compare(a: GroupValue, b: GroupValue): number {
  if (typeof a === 'string' && typeof b === 'string') {
    const left = Array.from(a);
    const right = Array.from(b);
    for (let i = 0; i < Math.min(left.length, right.length); i++) {
      const difference = left[i]!.codePointAt(0)! - right[i]!.codePointAt(0)!;
      if (difference !== 0) return difference;
    }
    return left.length - right.length;
  }
  return Number(a) - Number(b);
}

/** Each policy's report of a metric. */
export function metricsNamed(report: Report, name: string): (MetricReport | undefined)[] {
  return report.policies.map((policy) => policy.metrics.find((m) => m.metric === name));
}

/** The groups that any policy has, in order. */
export function groupParts(metrics: (MetricReport | undefined)[]): Part[] {
  const seen = new Map<string, GroupValue>();
  for (const metric of metrics) {
    for (const by of metric?.by ?? []) seen.set(partKey('group', by.group), by.group);
  }
  return [...seen]
    .sort(([, a], [, b]) => compare(a, b))
    .map(([key, value]) => ({ key, kind: 'group', label: groupLabel(value) }));
}

export function outcomeParts(metrics: (MetricReport | undefined)[]): Part[] {
  const outcomes = metrics.find((m) => m !== undefined)?.outcomes ?? [];
  return outcomes.map((part) => ({
    key: partKey('outcome', part.outcome),
    kind: 'outcome',
    label: outcomeName(part.outcome),
  }));
}

/**
 * The summary of each part of one policy's metric, by key. Made once, since a
 * metric can have 1,000 groups.
 */
export function summaries(metric: MetricReport | undefined): Map<string, Summary> {
  const found = new Map<string, Summary>();
  if (metric === undefined) return found;
  found.set('all', metric.all);
  for (const by of metric.by as ByGroup[]) found.set(partKey('group', by.group), by);
  for (const part of metric.outcomes) found.set(partKey('outcome', part.outcome), part);
  return found;
}

export function policyKey(policy: PolicyReport): string {
  return policy.policy ?? '';
}
