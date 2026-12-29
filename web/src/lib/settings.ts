import type { JobRequest, JobSettings } from '../api/types.ts';

/** The settings as typed. */
export interface Form {
  runs: string;
  campaign: string;
  seed: string;
}

export const DEFAULTS: Form = { runs: '100000', campaign: '1', seed: '1' };

export function formOf(request: JobSettings): Form {
  return {
    runs: String(request.runs),
    campaign: String(request.campaign),
    seed: String(request.seed),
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

export function check(form: Form, policies: string[]): Checked {
  const errors: Checked['errors'] = {};
  const read = (field: keyof Form, least: number) => {
    const value = whole(form[field]);
    if (value === null || value < least) {
      errors[field] = `A whole number from ${least} to 9007199254740991`;
      return 0;
    }
    return value;
  };
  const runs = read('runs', 1);
  const campaign = read('campaign', 1);
  const seed = read('seed', 0);
  const ok = Object.keys(errors).length === 0;
  return { errors, request: ok ? { kind: 'run', policies, seed, campaign, runs } : null };
}

/** The policies to show as chosen for a job's: none if it had them all. */
export function chosenOf(request: string[], all: string[]): string[] {
  return all.every((name) => request.includes(name)) ? [] : request;
}
