import type { JobKind, JobRequest, JobSettings } from '../api/types.ts';

/** The settings as typed. Each kind of job has its own number of runs. */
export interface Form {
  runs: string;
  optionRuns: string;
  comboRuns: string;
  treeRuns: string;
  /** The measure for the rank of the combos. It is empty for the default of the project. */
  measure: string;
  campaign: string;
  seed: string;
}

export const DEFAULTS: Form = {
  runs: '100000',
  optionRuns: '10000',
  comboRuns: '20000',
  treeRuns: '10000',
  measure: '',
  campaign: '1',
  seed: '1',
};

/** The field that holds the runs of a kind of job. */
export function runsField(kind: JobKind) {
  return (
    { run: 'runs', options: 'optionRuns', combos: 'comboRuns', tree: 'treeRuns' } as const
  )[kind];
}

/** What was last asked for: by any job, and by the newest of each kind. */
export interface Found {
  last: JobSettings;
  /** The last that was not a tree, whose policies the other pages take up. */
  other?: JobSettings;
  run?: JobSettings;
  options?: JobSettings;
  combos?: JobSettings;
  tree?: JobSettings;
}

export function formOf({ last, run, options, combos, tree }: Found): Form {
  // Combos and trees have no campaigns, so theirs say nothing of the others'.
  const campaigns = last.kind === 'combos' || last.kind === 'tree' ? (run ?? options) : last;
  return {
    runs: run ? String(run.runs) : DEFAULTS.runs,
    optionRuns: options ? String(options.runs) : DEFAULTS.optionRuns,
    comboRuns: combos ? String(combos.runs) : DEFAULTS.comboRuns,
    treeRuns: tree ? String(tree.runs) : DEFAULTS.treeRuns,
    measure: combos?.measure ?? DEFAULTS.measure,
    campaign: String(campaigns?.campaign ?? 1),
    seed: String(last.seed),
  };
}

/** A whole number as typed, with or without separators. `null` if it is not one. */
function whole(text: string): number | null {
  const digits = text.replace(/[\s,_]/g, '');
  if (!/^\d+$/.test(digits)) return null;
  const value = Number(digits);
  return Number.isSafeInteger(value) ? value : null;
}

export interface Checked {
  errors: Partial<Record<keyof Form, string>>;
  /** `null` if anything is wrong. */
  request: JobRequest | null;
}

/** `measure` is the one combos are ranked by, `unfold` the graphs of a tree. */
export function check(
  form: Form,
  policies: string[],
  kind: JobKind = 'run',
  measure?: string,
  unfold: string[] = [],
): Checked {
  const errors: Checked['errors'] = {};
  const read = (field: keyof Form, least: number) => {
    const value = whole(form[field]);
    if (value === null || value < least) {
      errors[field] = `A whole number from ${least} to 9007199254740991`;
      return 0;
    }
    return value;
  };
  // Only the field that is shown can be wrong.
  const runs = read(runsField(kind), 1);
  const campaign = kind === 'combos' || kind === 'tree' ? 1 : read('campaign', 1);
  const seed = read('seed', 0);
  const ok = Object.keys(errors).length === 0;
  const request: JobRequest = { kind, policies, seed, campaign, runs };
  if (kind === 'combos' && measure !== undefined) request.measure = measure;
  if (kind === 'tree') request.unfold = unfold;
  return { errors, request: ok ? request : null };
}

/** The policies to show as chosen for a job's: none if it had them all. */
export function chosenOf(request: string[], all: string[]): string[] {
  return all.every((name) => request.includes(name)) ? [] : request;
}
