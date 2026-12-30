import { useQueries, useQuery, useQueryClient } from '@tanstack/react-query';
import { useEffect, useRef, useState } from 'react';
import { Loader } from '@mantine/core';
import { ApiError, openNode, searchTree } from '../api/client.ts';
import type { Job, Opened, SearchRequest, TreeReport } from '../api/types.ts';
import { NodePanel } from '../components/NodePanel.tsx';
import { Legend, Outline, type Shown } from '../components/Outline.tsx';
import { label, Pins, type Pin } from '../components/Pins.tsx';
import { request, Search, type SearchForm } from '../components/Search.tsx';
import {
  CLOSED,
  holding,
  parsePath,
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

/** The search and the layout, which carry from one tree to the next. */
interface Tools {
  form: SearchForm;
  asked: SearchRequest | null;
  side: boolean;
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
  const [tools, setTools] = useState<Tools>({
    form: { kind: 'name', text: '', within: '' },
    asked: null,
    side: false,
  });
  return {
    held,
    setHeld,
    tools,
    setTools,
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
  /** The pinned paths, as the address has them. */
  pins: string[];
  onPins: (pins: string[]) => void;
}

export function Tree({ job, report, names, state, colour, onUnfold, pins, onPins }: Props) {
  const { held, setHeld, setGone, tools, setTools } = state;
  const client = useQueryClient();
  const { info, root } = report;
  const tree = treeKey(job);
  const current = held.tree === tree;

  const query = (path: Path) => ({
    queryKey: ['open', tree, pathText(path)],
    queryFn: () => openNode(job.id, path),
    staleTime: Infinity,
  });

  const fetch = (path: Path) => client.fetchQuery(query(path));

  // A tree that takes the place of another has its lines opened again, and the ways to the pins.
  useEffect(() => {
    if (current) return;
    let dropped = false;
    void (async () => {
      let next: Held = { tree, view: CLOSED, lost: 0 };
      const reach = pins.flatMap((text) => {
        const path = parsePath(text);
        return path === null ? [] : [path];
      });
      try {
        const found = await reopen(root, held.view, fetch, reach);
        // Of a tree that had no view before, nothing is lost.
        next = { tree, ...found, lost: held.tree === null ? 0 : found.lost };
      } catch (error) {
        if (lostTree(error)) setGone(tree);
      }
      if (dropped) return;
      client.removeQueries({
        predicate: ({ queryKey: [kind, of] }) =>
          ['open', 'pin', 'search'].includes(kind as string) && of !== tree,
      });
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

  /** A pin's node, or the part of it that is reached if it is no longer there. */
  const pinQuery = (text: string) => ({
    queryKey: ['pin', tree, text],
    queryFn: async (): Promise<{ node?: Opened; lost?: Path }> => {
      const path = parsePath(text)!;
      try {
        return { node: await fetch(path) };
      } catch (error) {
        if (!refused(error)) throw error;
        return { lost: error.taken ?? (await reached(path, fetch)) };
      }
    },
    staleTime: Infinity,
    enabled: parsePath(text) !== null,
  });
  const pinned = useQueries({ queries: pins.map(pinQuery) });
  const pinList: Pin[] = pins.map((text, i) => {
    const { data, error } = pinned[i]!;
    return {
      text,
      path: parsePath(text),
      lost: data?.lost,
      untaken: data?.node?.policies.every((p) => p.here.runs === 0) ?? false,
      error: error?.message,
    };
  });

  const searching = {
    queryKey: ['search', tree, tools.asked],
    queryFn: () => searchTree(job.id, tools.asked!),
    staleTime: Infinity,
  };
  const search = useQuery({ ...searching, enabled: current && tools.asked !== null });

  const gone =
    state.isGone(job) || [...results, selected, ...pinned, search].some((r) => lostTree(r.error));
  useEffect(() => {
    if (gone) setGone(tree);
  }, [gone, tree, setGone]);

  // The newest choice of a path, so that an older one that is slower does not undo it.
  const latest = useRef(0);
  const [opening, setOpening] = useState(false);

  /** Opens the ways to the ends of `paths`, and views the end of `choose`. */
  const go = async (paths: Path[], choose: Path) => {
    const turn = ++latest.current;
    setOpening(true);
    try {
      const found = await reopen(root, { ...view, selected: [] }, fetch, paths);
      if (turn !== latest.current) return;
      setHeld((now) => {
        if (now.tree !== tree) return now;
        const open = new Map([...now.view.open, ...found.view.open]);
        const others = new Map([...now.view.others, ...found.view.others]);
        return { ...now, view: { ...now.view, open, others, selected: choose, exact: true } };
      });
    } catch (error) {
      if (lostTree(error)) setGone(tree);
    } finally {
      if (turn === latest.current) setOpening(false);
    }
  };

  // Every node with runs lists every collection, in the order of the files.
  const first = root.policies.find((policy) => policy.state)?.state;
  const collections = first?.collections.map((one) => one.collection) ?? [];
  // One that the project no longer has is not asked for.
  const form = {
    ...tools.form,
    within: collections.includes(tools.form.within) ? tools.form.within : '',
  };

  const find = async () => {
    const asked = request(form);
    setTools({ ...tools, asked });
    try {
      const found = await client.fetchQuery({
        ...searching,
        queryKey: ['search', tree, asked],
        queryFn: () => searchTree(job.id, asked),
      });
      const paths = found.paths.slice(0, 5).map((one) => one.path);
      if (paths.length > 0) await go(paths, paths[0]!);
    } catch {
      // The query shows it.
    }
  };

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
  const pin = (path: Path) => {
    const text = pathText(path);
    onPins(pins.includes(text) ? pins.filter((one) => one !== text) : [...pins, text]);
  };
  const closeOthers = async () => {
    const paths = pinList.flatMap((one) => (one.path === null ? [] : [one.path]));
    // Whether the viewed line is on the way to a pin.
    const kept = paths.some((path) => `${pathText(path)} > `.startsWith(`${selectedKey} > `));
    const before = { ...CLOSED, chains: view.chains, selected: kept ? view.selected : [] };
    try {
      const found = await reopen(root, { ...before, exact: view.exact }, fetch, paths);
      setHeld((now) => (now.tree === tree ? { ...now, view: found.view } : now));
    } catch (error) {
      if (lostTree(error)) setGone(tree);
    }
  };
  const lineOf = (key: string) => lines.find((row) => row.type === 'line' && row.key === key);
  const side = tools.side && pins.length > 0;
  const panel = {
    info,
    shown,
    pins,
    onPin: pin,
  };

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
      <div className={side ? 'tree-layout side' : 'tree-layout'}>
        <Outline
          root={root}
          runs={info.runs}
          shown={shown}
          rows={lines}
          view={view}
          selected={holding(root, lines, view.selected)}
          pins={pins}
          onPin={pin}
          onChange={change}
          onUnfold={onUnfold}
        />
        <div className="tree-side">
          <div className="tree-tools">
            {opening && <Loader size="sm" aria-label="Opening the paths" />}
            <Search
              form={form}
              collections={collections}
              onForm={(form) => setTools({ ...tools, form })}
              onFind={() => void find()}
              found={search.data}
              loading={search.isFetching}
              error={search.error?.message}
              info={info}
              shown={shown}
              selected={selectedKey}
              ready={current}
              onSelect={(path) => void go([path], path)}
            />
            <Pins
              pins={pinList}
              selected={selectedKey}
              side={side}
              ready={current}
              onSelect={(path) => void go([path], path)}
              onRemove={(text) => onPins(pins.filter((one) => one !== text))}
              onClose={() => void closeOthers()}
              onSide={() => setTools({ ...tools, side: !side })}
            />
          </div>
          {side ? (
            <div className="side-panels">
              {pinList.map((one, i) => (
                <NodePanel
                  {...panel}
                  title={label(one)}
                  path={one.path ?? []}
                  node={pinned[i]!.data?.node}
                  error={
                    one.lost !== undefined || one.path === null ? 'no longer occurs' : one.error
                  }
                  line={lineOf(one.text)}
                  key={`${tree} ${one.text}`}
                />
              ))}
            </div>
          ) : (
            <NodePanel
              {...panel}
              path={view.selected}
              node={node}
              error={view.selected.length > 0 ? selected.error?.message : undefined}
              line={lineOf(selectedKey)}
              key={`${tree} ${selectedKey}`}
            />
          )}
        </div>
      </div>
    </>
  );
}

/** Whether the server refused a path. */
const refused = (error: unknown): error is ApiError =>
  error instanceof ApiError && error.status === 422;

/**
 * The longest start of a path that can be opened, for a refusal that does not say, as for a node
 * that the model no longer has.
 */
async function reached(path: Path, open: (path: Path) => Promise<Opened>): Promise<Path> {
  for (let length = path.length - 1; length > 0; length--) {
    try {
      await open(path.slice(0, length));
      return path.slice(0, length);
    } catch (error) {
      if (!refused(error)) throw error;
      if (error.taken) return error.taken;
    }
  }
  return [];
}
