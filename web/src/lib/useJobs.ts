import { useQuery } from '@tanstack/react-query';
import { useCallback, useEffect, useRef, useState } from 'react';
import { ApiError, cancelJob, getJob, getJobs, startJob } from '../api/client.ts';
import type { Job, JobRequest, JobSettings } from '../api/types.ts';

/** How often a running job is asked after, in milliseconds. */
const POLL = 250;

/** What happened to the last job or request, if not a result. */
export type Trouble =
  | { kind: 'failed'; message: string }
  | { kind: 'cancelled' }
  | { kind: 'refused'; error: ApiError };

/** The result shown, the job that is running, and starting and stopping one. */
export function useJobs() {
  /** The newest job that is done, with its report. */
  const [shown, setShown] = useState<Job | null>(null);
  const [activeId, setActiveId] = useState<number | null>(null);
  const [trouble, setTrouble] = useState<Trouble | null>(null);
  /** The settings of what was found on loading; `undefined` until then. */
  const [found, setFound] = useState<JobSettings | null | undefined>(undefined);
  const [starting, setStarting] = useState(false);
  const loading = useRef(false);

  const refused = useCallback((error: unknown) => {
    const known = error instanceof ApiError ? error : new ApiError(0, String(error));
    setTrouble({ kind: 'refused', error: known });
  }, []);

  /** Takes in what a job has come to. */
  const take = useCallback((job: Job) => {
    if (job.state === 'running') {
      setActiveId(job.id);
      return;
    }
    setActiveId((id) => (id === job.id ? null : id));
    if (job.state === 'done') {
      setShown(job);
      setTrouble(null);
    } else if (job.state === 'failed') {
      setTrouble({ kind: 'failed', message: job.message ?? 'for an unknown reason' });
    } else {
      setTrouble({ kind: 'cancelled' });
    }
  }, []);

  const jobs = useQuery({
    queryKey: ['jobs'],
    queryFn: getJobs,
    refetchInterval: (query) => (query.state.data === undefined ? 2000 : false),
    staleTime: Infinity,
  });

  // On loading, take up where things are.
  useEffect(() => {
    if (jobs.data === undefined || loading.current) return;
    loading.current = true;
    const newest = jobs.data[0];
    const done = jobs.data.find((job) => job.state === 'done');
    const running = newest?.state === 'running' ? newest : undefined;
    void (async () => {
      try {
        if (done) setShown(await getJob(done.id));
      } catch (error) {
        refused(error);
      }
      if (running) setActiveId(running.id);
      // Say that the last one gave no result.
      else if (newest && newest.state !== 'done') take(newest);
      setFound((done ?? running ?? newest)?.request ?? null);
    })();
  }, [jobs.data, refused, take]);

  const active = useQuery({
    queryKey: ['job', activeId],
    queryFn: () => getJob(activeId!),
    enabled: activeId !== null,
    refetchInterval: POLL,
    gcTime: 0,
  });

  useEffect(() => {
    if (activeId === null) return;
    if (active.data?.id === activeId && active.data.state !== 'running') take(active.data);
    // The server was restarted.
    if (active.error instanceof ApiError && active.error.status === 404) {
      setActiveId(null);
      refused(active.error);
    }
  }, [activeId, active.data, active.error, take, refused]);

  const start = useCallback(
    async (request: JobRequest) => {
      setStarting(true);
      setTrouble(null);
      try {
        take(await startJob(request));
      } catch (error) {
        refused(error);
        // Another page may have started the job that is running.
        if (error instanceof ApiError && error.status === 409) {
          const [newest] = await getJobs().catch(() => []);
          if (newest?.state === 'running') setActiveId(newest.id);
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
    /** `null` if none is running. */
    running: activeId === null ? null : active.data?.id === activeId ? active.data : undefined,
    trouble,
    found,
    starting,
    start,
    cancel,
  };
}
