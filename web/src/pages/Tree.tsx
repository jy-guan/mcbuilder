import { useQueries, useQuery, useQueryClient } from '@tanstack/react-query';
import { useEffect, useState } from 'react';
import { ApiError, openNode } from '../api/client.ts';
import type { Job, Opened, TreeReport } from '../api/types.ts';
import { NodePanel } from '../components/NodePanel.tsx';
import { Legend, Outline, type Shown } from '../components/Outline.tsx';
import {
  CLOSED,
  pathText,
  reopen,
  rows,
  slots,
  type Path,
  type Unfolding,
} from '../lib/tree.ts';

interface Held {
  /** The tree of the view. `null` before there is one. */
  tree: string | null;
  view: Unfolding;
  /** How many lines were open in the tree before and are not in this one. */
  lost: number;
}

/** What names one tree of the server, whose nodes do not change. */
function treeKey(job: Job): string {
  return `${job.id} ${job.fingerprint} ${JSON.stringify(job.request)}`;
}

/** Whether an error says that the server no longer has the tree. */
const lostTree = (error: unknown) =>
  error instanceof ApiError && (error.status === 410 || error.status === 404);

/** What the Tree page keeps while another is shown. */
export function useTreeState() {
  const [held, setHeld] = useState<Held>({ tree: null, view: CLOSED, lost: 0 });
  const [gone, setGone] = useState<string | null>(null);
  return {
    held,
    setHeld,
    setGone,
    isGone: (job: Job | undefined) => job !== undefined && gone === treeKey(job),
  };
}

/**
 * The colour of each policy of the tree shown, which carries to the next tree. The component that
 * calls this owns the colours, so call it there. `drawn` is `undefined` while no tree is shown.
 */
export function useColours(
  project: string[],
  drawn: (string | null)[] | undefined,
  chosen: string[],
): ReadonlyMap<string, number> {
  const [held, setHeld] = useState<ReadonlyMap<string, number>>(new Map());
  if (drawn === undefined) return held;
  const found = slots(project, drawn, chosen, held);
  const same = found.size === held.size && [...found].every(([k, v]) => held.get(k) === v);
  if (!same) setHeld(found);
  return found;
}

interface Props {
  job: Job;
  report: TreeReport;
  /** The project's policies. */
  names: string[];
  state: ReturnType<typeof useTreeState>;
  /** The colour of each policy, from `useColours`. */
  colour: ReadonlyMap<string, number>;
  onUnfold: (graph: string) => void;
}

export function Tree({ job, report, names, state, colour, onUnfold }: Props) {
  const { held, setHeld, setGone } = state;
  const client = useQueryClient();
  const { info, root } = report;
  const tree = treeKey(job);
  const current = held.tree === tree;

  const query = (path: Path) => ({
    queryKey: ['open', tree, pathText(path)],
    queryFn: () => openNode(job.id, path),
    staleTime: Infinity,
  });

  // A tree that takes the place of another has its lines opened again.
  useEffect(() => {
    if (current) return;
    let dropped = false;
    void (async () => {
      let next: Held = { tree, view: CLOSED, lost: 0 };
      if (held.tree !== null) {
        try {
          const found = await reopen(root, held.view, (path) => client.fetchQuery(query(path)));
          next = { tree, ...found };
        } catch (error) {
          if (lostTree(error)) setGone(tree);
        }
      }
      if (dropped) return;
      client.removeQueries({ predicate: (q) => q.queryKey[0] === 'open' && q.queryKey[1] !== tree });
      setHeld(next);
    })();
    return () => {
      dropped = true;
    };
    // Only another tree starts this.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [tree, current]);

  const view = current ? held.view : CLOSED;
  const open = [...view.open.values()];
  const results = useQueries({ queries: open.map(query) });
  const fetched = new Map(open.map((path, i) => [pathText(path), results[i]!]));
  const selectedKey = pathText(view.selected);
  const selected = useQuery({ ...query(view.selected), enabled: view.selected.length > 0 });
  const node: Opened | undefined = view.selected.length > 0 ? selected.data : root;

  const gone = state.isGone(job) || [...results, selected].some((r) => lostTree(r.error));
  useEffect(() => {
    if (gone) setGone(tree);
  }, [gone, tree, setGone]);

  // In the project's order, whatever order the job had.
  const shown: Shown[] = info.policies
    .map((policy, index) => ({ policy, index, slot: colour.get(policy ?? '') ?? null }))
    .sort((a, b) => {
      const place = (name: string | null) => names.indexOf(name ?? '');
      return place(a.policy) - place(b.policy);
    });

  if (gone) {
    return <p role="status">This tree is no longer kept. Make it again.</p>;
  }

  const lines = rows(root, view, (key) => {
    const result = fetched.get(key);
    return { node: result?.data, error: result?.error?.message };
  });
  const change = (next: Unfolding) => setHeld({ ...held, view: next });

  return (
    <>
      <Legend shown={shown} />
      {current && held.lost > 0 && (
        <p className="quiet" role="status">
          {held.lost === 1
            ? '1 open line no longer occurs.'
            : `${held.lost} open lines no longer occur.`}
        </p>
      )}
      <div className="tree-layout">
        <Outline
          root={root}
          runs={info.runs}
          shown={shown}
          rows={lines}
          view={view}
          onChange={change}
          onUnfold={onUnfold}
        />
        <NodePanel
          info={info}
          shown={shown}
          path={view.selected}
          node={node}
          error={view.selected.length > 0 ? selected.error?.message : undefined}
          line={lines.find((row) => row.type === 'line' && row.key === selectedKey)}
          key={`${tree} ${selectedKey}`}
        />
      </div>
    </>
  );
}
