import { useQuery } from '@tanstack/react-query';
import { useCallback, useEffect, useRef, useState } from 'react';
import { ApiError, cancelJob, getJob, getJobs, startJob } from '../api/client.ts';
import type { Job, JobKind, JobRequest } from '../api/types.ts';
import type { Found } from './settings.ts';

/** How often the app asks after an active job, in milliseconds. */
const POLL = 250;

/** What happened to the last job or request, if not a result. */
export type Trouble =
  | { kind: 'failed'; job: JobKind; message: string }
  | { kind: 'cancelled'; job: JobKind }
  | { kind: 'refused'; error: ApiError };

/** The result of each shown kind, the active job, and the functions that start and stop a job. Only
 * one job runs at a time. */
export function useJobs() {
  /** The newest job of each kind that is done, with its report. */
  const [shown, setShown] = useState<Partial<Record<JobKind, Job>>>({});
  const [running, setRunning] = useState<{ id: number; kind: JobKind } | null>(null);
  const activeId = running?.id ?? null;
  const [trouble, setTrouble] = useState<Trouble | null>(null);
  /** The settings of what the first load found. `undefined` until then. */
  const [found, setFound] = useState<Found | null | undefined>(undefined);
  const [starting, setStarting] = useState(false);
  const loading = useRef(false);

  const keep = useCallback((job: Job) => {
    setShown((before) => ({ ...before, [job.request.kind]: job }));
  }, []);

  const refused = useCallback((error: unknown) => {
    const known = error instanceof ApiError ? error : new ApiError(0, String(error));
    setTrouble({ kind: 'refused', error: known });
  }, []);

  /** Takes in what a job has come to. */
  const take = useCallback(
    (job: Job) => {
      const kind = job.request.kind;
      if (job.state === 'running') {
        setRunning({ id: job.id, kind });
        return;
      }
      setRunning((before) => (before?.id === job.id ? null : before));
      if (job.state === 'done') {
        keep(job);
        setTrouble(null);
      } else if (job.state === 'failed') {
        setTrouble({ kind: 'failed', job: kind, message: job.message ?? 'for an unknown reason' });
      } else {
        setTrouble({ kind: 'cancelled', job: kind });
      }
    },
    [keep],
  );

  const jobs = useQuery({
    queryKey: ['jobs'],
    queryFn: getJobs,
    refetchInterval: (query) => (query.state.data === undefined ? 2000 : false),
    staleTime: Infinity,
  });

  // On the first load, take up where things are.
  useEffect(() => {
    if (jobs.data === undefined || loading.current) return;
    loading.current = true;
    const list = jobs.data;
    const newest = list[0];
    const running = newest?.state === 'running' ? newest : undefined;
    const done = (kind?: JobKind) =>
      list.find((job) => job.state === 'done' && (kind === undefined || job.request.kind === kind));
    /** The settings that stand for a kind, or for any. */
    const settings = (kind?: JobKind) => {
      const of = list.find((job) => kind === undefined || job.request.kind === kind);
      return (done(kind) ?? of)?.request;
    };
    void (async () => {
      for (const job of [done('run'), done('options'), done('combos'), done('tree')]) {
        if (job === undefined) continue;
        try {
          keep(await getJob(job.id));
        } catch (error) {
          refused(error);
        }
      }
      if (running) setRunning({ id: running.id, kind: running.request.kind });
      // Say that the last one gave no result.
      else if (newest && newest.state !== 'done') take(newest);
      const last = (done() ?? running ?? newest)?.request;
      const untree = (job: Job) => job.request.kind !== 'tree';
      const other = (list.find((job) => job.state === 'done' && untree(job)) ?? list.find(untree))
        ?.request;
      setFound(
        last
          ? {
              last,
              other,
              run: settings('run'),
              options: settings('options'),
              combos: settings('combos'),
              tree: settings('tree'),
            }
          : null,
      );
    })();
  }, [jobs.data, refused, take, keep]);

  const active = useQuery({
    queryKey: ['job', activeId],
    queryFn: () => getJob(activeId!),
    enabled: activeId !== null,
    refetchInterval: POLL,
    gcTime: 0,
  });

  // Take in the end of the active job. React applies these changes before it shows this render.
  if (activeId !== null) {
    if (active.data?.id === activeId && active.data.state !== 'running') take(active.data);
    // The server was restarted.
    if (active.error instanceof ApiError && active.error.status === 404) {
      setRunning(null);
      refused(active.error);
    }
  }

  const start = useCallback(
    async (request: JobRequest) => {
      setStarting(true);
      setTrouble(null);
      try {
        take(await startJob(request));
      } catch (error) {
        refused(error);
        // Another page may have started the active job.
        if (error instanceof ApiError && error.status === 409) {
          const [newest] = await getJobs().catch(() => []);
          if (newest?.state === 'running') take(newest);
        }
      } finally {
        setStarting(false);
      }
    },
    [take, refused],
  );

  const cancel = useCallback(async () => {
    if (activeId === null) return;
    try {
      take(await cancelJob(activeId));
    } catch (error) {
      refused(error);
    }
  }, [activeId, take, refused]);

  return {
    shown,
    /** The kind of the active job, or `null` if there is none. */
    runningKind: running?.kind ?? null,
    /** `null` if no job is active, and `undefined` until the app has asked. */
    running: activeId === null ? null : active.data?.id === activeId ? active.data : undefined,
    trouble,
    found,
    starting,
    start,
    cancel,
  };
}
