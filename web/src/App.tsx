import { Alert } from '@mantine/core';
import { useQuery } from '@tanstack/react-query';
import { useEffect, useState } from 'react';
import { ApiError, getProject } from './api/client.ts';
import type { Job, JobKind, ProjectMistake } from './api/types.ts';
import { Header } from './components/Header.tsx';
import { Running, SettingsRow } from './components/SettingsRow.tsx';
import { TipProvider } from './components/Tip.tsx';
import * as format from './lib/format.ts';
import { optionsReport, runReport } from './lib/model.ts';
import { check, chosenOf, DEFAULTS, formOf, type Form } from './lib/settings.ts';
import { useJobs, type Trouble } from './lib/useJobs.ts';
import { useView } from './lib/useView.ts';
import { Choices } from './pages/Choices.tsx';
import { Metrics } from './pages/Metrics.tsx';
import { Overview } from './pages/Overview.tsx';

export function App() {
  const { view, show } = useView();
  const project = useQuery({
    queryKey: ['project'],
    queryFn: getProject,
    // Not while the page is hidden.
    refetchInterval: 2000,
  });
  const jobs = useJobs();
  const [typed, setTyped] = useState<Form | null>(null);

  const choices = view.page === 'choices';
  const kind: JobKind = choices ? 'options' : 'run';
  const form = typed ?? (jobs.found ? formOf(jobs.found) : DEFAULTS);
  const names = project.data?.policies ?? [];
  const chosen = view.policies ?? (jobs.found ? chosenOf(jobs.found.last.policies, names) : []);
  const checked = check(form, chosen, kind);
  const mistakes = project.data?.errors ?? [];
  const unreachable = project.error instanceof ApiError && project.error.status === 0;
  const name = project.data?.name ?? 'mcbuilder';

  useEffect(() => {
    document.title = name === 'mcbuilder' ? name : `${name} · mcbuilder`;
  }, [name]);

  const report = runReport(jobs.shown.run);
  const tested = optionsReport(jobs.shown.options);
  // Before any test, the Choices page shows the counts of a run.
  const used = choices ? (jobs.shown.options ?? jobs.shown.run) : jobs.shown.run;
  const stale =
    used !== undefined &&
    project.data !== undefined &&
    used.fingerprint !== project.data.fingerprint;
  // Whether a result from before stays on the page under a note of trouble.
  const kept =
    jobs.trouble?.kind === 'refused'
      ? used !== undefined
      : jobs.trouble?.job === kind && jobs.shown[kind] !== undefined;
  const running = jobs.runningKind !== null;
  const progress = running ? (
    <Running job={jobs.running ?? undefined} onCancel={jobs.cancel} />
  ) : null;

  const page = () => {
    if (choices) {
      return (
        <>
          {jobs.found !== undefined && !report && !tested && !running && (
            <p>
              Nothing has been tested yet. Choose the settings and press Test the options: every
              option is tried at moments of many runs, to see what each is worth.
            </p>
          )}
          {(report || tested) && (
            <Choices
              options={tested}
              run={report}
              node={view.node}
              measure={view.measure}
              onShow={(change) => show(change)}
            />
          )}
        </>
      );
    }
    if (!report) {
      return (
        jobs.found !== undefined &&
        !running && <p>Nothing has been run yet. Choose the settings and press Run.</p>
      );
    }
    return view.page === 'metrics' ? (
      <Metrics
        report={report}
        metric={view.metric}
        part={view.part}
        onShow={(metric, part) => show({ metric, part })}
      />
    ) : (
      <Overview report={report} />
    );
  };

  return (
    <TipProvider>
      <div className="app">
        <Header name={name} view={view} />
        <main>
          {project.error && (
            <Alert color="red" role="alert">
              {unreachable ? 'Cannot reach the server. Trying again…' : project.error.message}
            </Alert>
          )}
          {mistakes.length > 0 ? (
            <>
              {progress}
              <Mistakes errors={mistakes} />
            </>
          ) : (
            <SettingsRow
              form={form}
              kind={kind}
              errors={checked.errors}
              onChange={setTyped}
              policies={names}
              chosen={chosen}
              onChoose={(policies) => show({ policies }, true)}
              canRun={
                !running &&
                checked.request !== null &&
                project.data !== undefined &&
                !project.error &&
                jobs.found !== undefined &&
                !jobs.starting
              }
              onRun={() => checked.request && void jobs.start(checked.request)}
              running={progress}
            />
          )}
          {jobs.trouble && <TroubleNote trouble={jobs.trouble} kept={kept} />}
          {used && (
            <Used job={used} stale={stale} previous={jobs.runningKind === used.request.kind} />
          )}
          {page()}
        </main>
      </div>
    </TipProvider>
  );
}

function Mistakes({ errors }: { errors: ProjectMistake[] }) {
  return (
    <Alert color="red" title="The project has mistakes, so it cannot be run" role="alert">
      <ul className="mistakes">
        {errors.map((error, i) => (
          <li key={i}>
            <code>
              {error.file}
              {error.line === null ? '' : `:${error.line}`}
            </code>{' '}
            {error.path !== '' && <code>{error.path}</code>} {error.message}
          </li>
        ))}
      </ul>
    </Alert>
  );
}

function TroubleNote({ trouble, kept }: { trouble: Trouble; kept: boolean }) {
  const before = kept ? ' The result below is from before.' : '';
  const last = (job: JobKind) => (job === 'options' ? 'test of the options' : 'run');
  if (trouble.kind === 'cancelled') {
    return (
      <Alert role="status">
        The last {last(trouble.job)} was cancelled.{before}
      </Alert>
    );
  }
  if (trouble.kind === 'failed') {
    return (
      <Alert color="red" role="alert">
        The last {last(trouble.job)} failed: {trouble.message}.{before}
      </Alert>
    );
  }
  return (
    <Alert color="red" role="alert">
      {trouble.error.message}
      {trouble.error.errors.length > 0 && (
        <ul className="mistakes">
          {trouble.error.errors.map((error, i) => (
            <li key={i}>
              {error.file}
              {error.line === null ? '' : `:${error.line}`} {error.path} {error.message}
            </li>
          ))}
        </ul>
      )}
    </Alert>
  );
}

/** Which settings the result shown used. */
function Used({ job, stale, previous }: { job: Job; stale: boolean; previous: boolean }) {
  const { runs, campaign, seed, policies } = job.request;
  return (
    <div className="used">
      <p className="quiet">
        {previous ? 'Previous result, while a new one is worked out: ' : 'Result: '}
        {format.count(runs)} runs{policies.length > 1 ? ' of each policy' : ''}
        {campaign > 1 ? `, campaigns of ${format.count(campaign)}` : ''}, seed {seed}
        {policies.length > 0 ? `, ${policies.join(', ')}` : ''} · took {format.seconds(job.seconds)}
      </p>
      {stale && (
        <Alert color="yellow" role="status">
          Out of date: the files have changed.
        </Alert>
      )}
    </div>
  );
}
