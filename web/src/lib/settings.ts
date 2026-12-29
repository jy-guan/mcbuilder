import type { JobKind, JobRequest, JobSettings } from '../api/types.ts';

/** The settings as typed. Each kind of job has its own number of runs. */
export interface Form {
  runs: string;
  optionRuns: string;
  campaign: string;
  seed: string;
}

export const DEFAULTS: Form = { runs: '100000', optionRuns: '10000', campaign: '1', seed: '1' };

/** The field that holds the runs of a kind of job. */
export function runsField(kind: JobKind): 'runs' | 'optionRuns' {
  return kind === 'options' ? 'optionRuns' : 'runs';
}

/** What was last asked for: by any job, and by the newest of each kind. */
export interface Found {
  last: JobSettings;
  run?: JobSettings;
  options?: JobSettings;
}

export function formOf({ last, run, options }: Found): Form {
  return {
    runs: run ? String(run.runs) : DEFAULTS.runs,
    optionRuns: options ? String(options.runs) : DEFAULTS.optionRuns,
    campaign: String(last.campaign),
    seed: String(last.seed),
  };
}

/** A whole number as typed, with or without separators; `null` if it is not one. */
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

export function check(form: Form, policies: string[], kind: JobKind = 'run'): Checked {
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
  const campaign = read('campaign', 1);
  const seed = read('seed', 0);
  const ok = Object.keys(errors).length === 0;
  return { errors, request: ok ? { kind, policies, seed, campaign, runs } : null };
}

/** The policies to show as chosen for a job's: none if it had them all. */
export function chosenOf(request: string[], all: string[]): string[] {
  return all.every((name) => request.includes(name)) ? [] : request;
}
