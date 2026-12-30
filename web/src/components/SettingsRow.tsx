import { Button, MultiSelect, NativeSelect, Progress, TextInput } from '@mantine/core';
import type { ReactNode } from 'react';
import type { Job, JobKind } from '../api/types.ts';
import * as format from '../lib/format.ts';
import { runsField, type Checked, type Form } from '../lib/settings.ts';

interface Props {
  form: Form;
  /** What the button starts. */
  kind: JobKind;
  errors: Checked['errors'];
  onChange: (form: Form) => void;
  /** Those of the project. It is empty if it has none. */
  policies: string[];
  chosen: string[];
  /** What combos can be ranked by, and the one chosen. */
  measures: string[];
  measure: string;
  onChoose: (policies: string[]) => void;
  /** The most that can be chosen, and why those chosen are too many. */
  mostPolicies?: number;
  policiesError?: string;
  /** The graphs a tree can unfold, and those chosen. */
  graphs: string[];
  unfold: string[];
  onUnfold: (graphs: string[]) => void;
  canRun: boolean;
  onRun: () => void;
  /** Shown in place of the button while a job runs. */
  running: ReactNode;
}

const BUTTON: Record<JobKind, string> = {
  run: 'Run',
  options: 'Test the options',
  combos: 'Rank the combos',
  tree: 'Make the tree',
};

export function SettingsRow(props: Props) {
  const { form, kind, errors, onChange, policies, chosen } = props;
  const field = (name: keyof Form, label: string) => (
    <TextInput
      className="setting"
      label={label}
      inputMode="numeric"
      value={form[name]}
      error={errors[name]}
      onChange={(event) => onChange({ ...form, [name]: event.currentTarget.value })}
    />
  );
  return (
    <form
      className="settings"
      onSubmit={(event) => {
        event.preventDefault();
        if (props.canRun) props.onRun();
      }}
    >
      {field(runsField(kind), 'Runs')}
      {(kind === 'run' || kind === 'options') && field('campaign', 'Runs per player')}
      {kind === 'combos' && (
        <NativeSelect
          className="setting"
          label="Measure"
          value={props.measure}
          data={props.measures}
          onChange={(event) => onChange({ ...form, measure: event.currentTarget.value })}
        />
      )}
      {field('seed', 'Seed')}
      {(policies.length > 0 || chosen.length > 0) && (
        <MultiSelect
          className="setting policies"
          label="Policies"
          placeholder={chosen.length === 0 ? 'All' : undefined}
          // One that the project no longer has stays, to be taken away.
          data={[...new Set([...policies, ...chosen])]}
          value={chosen}
          maxValues={props.mostPolicies}
          error={props.policiesError}
          onChange={props.onChoose}
        />
      )}
      {kind === 'tree' && (props.graphs.length > 0 || props.unfold.length > 0) && (
        <MultiSelect
          className="setting policies"
          label="Unfold"
          placeholder={props.unfold.length === 0 ? 'Nothing' : undefined}
          data={[...new Set([...props.graphs, ...props.unfold])]}
          value={props.unfold}
          onChange={props.onUnfold}
        />
      )}
      {props.running ?? (
        <Button type="submit" className="run" disabled={!props.canRun}>
          {BUTTON[kind]}
        </Button>
      )}
    </form>
  );
}

/** A job as it goes, which `job` is `undefined` for until it has been asked. */
export function Running({ job, onCancel }: { job: Job | undefined; onCancel: () => void }) {
  const done = job?.done ?? 0;
  const total = job?.total ?? 0;
  const value = total > 0 ? (done / total) * 100 : 0;
  return (
    <div className="running">
      <Progress.Root size="lg">
        <Progress.Section value={value} aria-label="Progress of the run" />
      </Progress.Root>
      <span className="numbers">
        {format.count(done)} of {format.count(total)} runs
      </span>
      <Button variant="default" onClick={onCancel}>
        Cancel
      </Button>
    </div>
  );
}
