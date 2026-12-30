// @vitest-environment jsdom
import { MantineProvider } from '@mantine/core';
import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { App } from '../src/App.tsx';
import type { Chance, Child, Found, Job, Opened, TreeStep } from '../src/api/types.ts';
import { formatHash, parseHash } from '../src/lib/hash.ts';
import { check, DEFAULTS, formOf } from '../src/lib/settings.ts';
import {
  basisText,
  childPath,
  CLOSED,
  close,
  described,
  interval,
  holding,
  parsePath,
  pathText,
  reopen,
  rows,
  slots,
  tooltip,
  unsolvedText,
} from '../src/lib/tree.ts';

// What Mantine asks of a browser and jsdom lacks.
window.matchMedia ??= (query: string) =>
  ({
    matches: false,
    media: query,
    onchange: null,
    addEventListener: () => {},
    removeEventListener: () => {},
    addListener: () => {},
    removeListener: () => {},
    dispatchEvent: () => false,
  }) as MediaQueryList;
window.ResizeObserver ??= class {
  observe() {}
  unobserve() {}
  disconnect() {}
};
window.HTMLElement.prototype.scrollIntoView ??= () => {};

const chance = (runs: number, of: number): Chance => ({
  runs,
  share: runs / of,
  low: runs / of,
  high: runs / of,
});

const step = (way: string, graph?: string): TreeStep =>
  graph === undefined ? { node: 'main.a', way } : { node: 'main.a', way, graph };

/** A node of `policies` players, each with 100 runs there. */
function opened(
  policies: (string | null)[],
  path: TreeStep[],
  children: { chain: TreeStep[]; runs: number[]; leaf?: boolean; shown?: boolean }[],
): Opened {
  const hidden = children.filter((c) => c.shown === false);
  return {
    path,
    chain: [],
    policies: policies.map((policy) => ({
      policy,
      here: chance(100, 100),
      follows: { ends: [], outcomes: [], metrics: [] },
      state: { variables: [], collections: [], statuses: [] },
      exact: { basis: { kind: 'none', why: 'it rolls dice' }, unfinished: 0 },
    })),
    children: children.map(
      (c): Child => ({
        chain: c.chain,
        leaf: c.leaf ?? false,
        shown: c.shown ?? true,
        policies: c.runs.map((runs) => ({ step: chance(runs, 100), here: chance(runs, 100) })),
      }),
    ),
    others: {
      children: hidden.length,
      policies: policies.map((_, i) => {
        const runs = hidden.reduce((sum, c) => sum + c.runs[i]!, 0);
        return { runs, share: runs / 100 };
      }),
    },
    gaps: [],
    untaken: [],
  };
}

describe('the colours', () => {
  const few = ['a', 'b', 'c'];

  it('are those of the places in the project, whatever is chosen', () => {
    const all = slots(few, few, [], new Map());
    expect([...all.values()]).toEqual([1, 2, 3]);
    expect(slots(few, ['c'], ['c'], new Map()).get('c')).toBe(3);
    expect([...slots(few, ['a', 'c'], ['c', 'a'], all)]).toEqual([['a', 1], ['c', 3]]);
    expect(slots([], [null], [], new Map()).get('')).toBe(1);
  });

  const many = Array.from({ length: 12 }, (_, i) => `p${i}`);

  it('with more than eight go to the first free, and stay', () => {
    const first = slots(many, ['p9', 'p11'], ['p11', 'p9'], new Map());
    expect([first.get('p11'), first.get('p9')]).toEqual([1, 2]);
    // One added keeps the others', and one dropped frees its own.
    const added = slots(many, ['p0', 'p9', 'p11'], ['p11', 'p9', 'p0'], first);
    expect(['p0', 'p9', 'p11'].map((p) => added.get(p))).toEqual([3, 2, 1]);
    const dropped = slots(many, ['p0', 'p9'], ['p9', 'p0'], added);
    expect(['p0', 'p9'].map((p) => dropped.get(p))).toEqual([3, 2]);
    expect(slots(many, ['p0', 'p5', 'p9'], ['p9', 'p0', 'p5'], dropped).get('p5')).toBe(1);
  });

  it('never go past eight', () => {
    const found = slots(many, many, [], new Map());
    expect(found.size).toBe(8);
    expect(Math.max(...found.values())).toBe(8);
  });
});

describe('the address and settings of a tree', () => {
  it('keep the page and what is unfolded', () => {
    const view = parseHash('#/tree?policy=a&unfold=shop&unfold=fight');
    expect([view.page, view.unfold]).toEqual(['tree', ['shop', 'fight']]);
    expect(parseHash(formatHash(view))).toEqual(view);
    expect(parseHash('#/tree').unfold).toBeNull();
    expect(parseHash(formatHash({ ...view, unfold: [] })).unfold).toEqual([]);
  });

  it('ask for runs of their own, without campaigns', () => {
    const { request } = check({ ...DEFAULTS, campaign: 'x' }, ['a'], 'tree', undefined, ['shop']);
    expect(request).toEqual({
      kind: 'tree',
      policies: ['a'],
      seed: 1,
      campaign: 1,
      runs: 10_000,
      unfold: ['shop'],
    });
    const tree = { kind: 'tree' as const, policies: [], seed: 2, campaign: 1, runs: 70 };
    const run = { ...tree, kind: 'run' as const, campaign: 5, runs: 40 };
    expect(formOf({ last: tree, tree, run })).toMatchObject({ treeRuns: '70', campaign: '5' });
  });
});

describe('a line', () => {
  it('has a path of the chains above it and its own', () => {
    const node = opened(['a'], [step('x')], [{ chain: [step('y'), step('z')], runs: [1] }]);
    expect(pathText(childPath(node, node.children[0]!))).toBe('main.a: x > main.a: y > main.a: z');
    const root = { ...node, path: [], chain: [step('every')] };
    expect(pathText(childPath(root, root.children[0]!))).toBe(
      'main.a: every > main.a: y > main.a: z',
    );
  });

  it('says its numbers, or that it is not taken', () => {
    const found = { runs: 6210, share: 0.621, low: 0.611, high: 0.6305 };
    expect(interval(found)).toBe('62.1% (61.1–63.05)');
    expect(described('p', found, chance(31, 100), 10_000)).toBe(
      'p: step 62.1% (61.1–63.05), 6,210 of 10,000; here 31% (31–31)',
    );
    expect(described('p', chance(0, 100), chance(0, 100), 100)).toBe('p: not taken');
    expect(described(null, null, chance(0, 100), 0)).toBe('not taken');
    expect(tooltip('p', null, chance(0, 100), 0, 100)).toBe(
      'p\nThis step: not taken\nGetting here: 0% (0–0), 0 of 100',
    );
  });

  it('says the exact chances beside the sampled ones', () => {
    const exact = { step: 0.7984, here: 0.312 };
    expect(described('p', chance(50, 100), chance(31, 100), 100, exact)).toBe(
      'p: step 50% (50–50), 50 of 100; here 31% (31–31), exact 79.84%, exact here 31.2%',
    );
    expect(described('p', chance(0, 100), chance(0, 100), 100, { step: 1e-4 })).toBe(
      'p: not taken, exact 0.01%',
    );
    expect(described('p', chance(0, 100), chance(0, 100), 100, { step: 0 })).toBe('p: not taken');
    expect(tooltip('p', null, chance(0, 100), 0, 100, { step: 0.25 })).toContain('\nexact 25%');
  });

  it('says what the exact numbers follow from', () => {
    const none = { unfinished: 0 };
    const start = { ...none, basis: { kind: 'start', states: 1 } } as const;
    expect(basisText(start)).toBe('Exact from the start, 1 state');
    const shared = {
      ...none,
      basis: { kind: 'shared' as const, at: [step('x')], why: 'dice', runs: 7980, states: 3 },
    };
    expect(basisText(shared)).toBe(
      'Exact from main.a: x, where all 7,980 runs were in one state: dice',
    );
    expect(basisText({ ...none, basis: { kind: 'none', why: 'dice' } })).toBe('Not exact: dice');
  });

  it('says why what follows is not exact once if it is so for all', () => {
    const of = (policy: string, unsolved?: string) => ({
      policy,
      exact: { unfinished: 0, unsolved, basis: { kind: 'start', states: 1 } } as const,
    });
    expect(unsolvedText([of('a', 'big'), of('b', 'big')])).toEqual([
      'What follows is not exact: big',
    ]);
    expect(unsolvedText([of('a', 'big'), of('b')])).toEqual(['a: What follows is not exact: big']);
  });
});

describe('lines opened again', () => {
  const [a, b, c, d] = ['a', 'b', 'c', 'd'].map((way) => step(way)) as TreeStep[];
  const open = (...paths: TreeStep[][]) => new Map(paths.map((p) => [pathText(p), p]));
  const nodes = new Map<string, Opened>();
  const node = (path: TreeStep[], children: Parameters<typeof opened>[2]) => {
    nodes.set(pathText(path), opened(['p'], path, children));
    return nodes.get(pathText(path))!;
  };
  const fetch = async (path: TreeStep[]) => nodes.get(pathText(path))!;

  it('where a chain has split or grown, and not where it is gone', async () => {
    const root = node([], [{ chain: [a!], runs: [100] }]);
    node([a!], [{ chain: [b!], runs: [50] }]);
    node([a!, b!], [{ chain: [c!], runs: [50], leaf: true }]);
    // `a > b` was one line, which is now two. No run takes `d` any more.
    const before = { ...CLOSED, open: open([a!, b!], [d!], [d!, a!]), selected: [a!, b!, c!] };
    const found = await reopen(root, before, fetch);
    expect([...found.view.open.keys()]).toEqual(['main.a: a', 'main.a: a > main.a: b']);
    expect(found.lost).toBe(2);
    expect(pathText(found.view.selected)).toBe('main.a: a > main.a: b > main.a: c');
    // Now two lines are one.
    const joined = opened(['p'], [], [{ chain: [a!, b!], runs: [100] }]);
    const merged = await reopen(joined, { ...CLOSED, open: open([a!]) }, fetch);
    expect([...merged.view.open.keys()]).toEqual(['main.a: a > main.a: b']);
    expect(merged.lost).toBe(0);
  });

  it('lists the others that a line is among, and counts a leaf as lost', async () => {
    const root = node([], [
      { chain: [a!], runs: [90] },
      { chain: [b!], runs: [5], shown: false, leaf: true },
    ]);
    const found = await reopen(root, { ...CLOSED, open: open([b!]), selected: [b!] }, fetch);
    expect(found.lost).toBe(1);
    expect(found.view.others.get('')).toBe(200);
    expect(pathText(found.view.selected)).toBe('main.a: b');
  });

  it('opens the ways to paths, and views a path that ends inside a chain', async () => {
    const root = node([], [{ chain: [a!, b!], runs: [100] }]);
    node([a!, b!], [
      { chain: [c!, d!], runs: [60] },
      { chain: [d!], runs: [40], leaf: true },
    ]);
    node([a!, b!, c!, d!], [{ chain: [a!], runs: [60], leaf: true }]);
    const found = await reopen(root, CLOSED, fetch, [
      [a!, b!, c!],
      [a!, b!, c!, d!, a!],
      // No line goes that way.
      [b!],
    ]);
    expect([...found.view.open.keys()]).toEqual([
      'main.a: a > main.a: b',
      'main.a: a > main.a: b > main.a: c > main.a: d',
    ]);
    expect(found.lost).toBe(0);
    expect(found.view.selected).toEqual([]);

    const lines = rows(root, found.view, (key) => ({ node: nodes.get(key) }));
    const at = (...path: TreeStep[]) => holding(root, lines, path);
    expect(at(a!)).toBe('main.a: a > main.a: b');
    expect(at(a!, b!, c!)).toBe('main.a: a > main.a: b > main.a: c > main.a: d');
    expect(at()).toBe('');
    expect(at(b!)).toBeUndefined();
  });

  it('keeps a path that ends inside a chain as the viewed one', async () => {
    const root = node([], [{ chain: [a!, b!], runs: [100] }]);
    const found = await reopen(root, { ...CLOSED, selected: [a!], exact: true }, fetch);
    expect(found.view.selected).toEqual([a!]);
    // A line that was chosen follows what it has become.
    const line = await reopen(root, { ...CLOSED, selected: [a!] }, fetch);
    expect(line.view.selected).toEqual([a!, b!]);
  });

  it('views and holds a path among the steps that every run begins with', async () => {
    const root = { ...opened(['p'], [], [{ chain: [c!], runs: [100] }]), chain: [a!, b!] };
    const found = await reopen(root, { ...CLOSED, selected: [a!], exact: true }, fetch, [[a!]]);
    expect(found.view.selected).toEqual([a!]);
    expect(holding(root, rows(root, found.view, () => ({})), [a!])).toBe('');
  });

  it('reads and writes a forced step', () => {
    const path = [step('x'), { ...step('y'), forced: true }];
    expect(pathText(path)).toBe('main.a: x > force main.a: y');
    expect(parsePath(pathText(path))).toEqual(path);
  });

  it('opens the way not taken that a forced path goes by', async () => {
    const forced = { ...step('y'), forced: true };
    const way = [a!, forced];
    const root = node([], [{ chain: [a!, b!], runs: [100], shown: false }]);
    root.untaken = [{ path: way, child: 0, policies: [100] }];
    node(way, [{ chain: [c!], runs: [100], leaf: true }]);
    const found = await reopen(root, { ...CLOSED, selected: way, exact: true }, fetch, [
      [...way, c!],
    ]);
    expect([...found.view.open.keys()]).toEqual([pathText(way)]);
    expect(found.view.selected).toEqual(way);
    expect(found.view.others.get('')).toBe(200);
    expect(found.lost).toBe(0);
    const lines = rows(root, found.view, (key) => ({ node: nodes.get(key) }));
    expect(holding(root, lines, way)).toBe(pathText(way));
    expect(lines.map((row) => row.type)).toEqual(['start', 'others', 'line', 'untaken', 'line']);
    // A way that is gone is lost.
    const gone = node([], [{ chain: [a!], runs: [100] }]);
    const lost = await reopen(gone, { ...CLOSED, open: open(way) }, fetch);
    expect(lost.lost).toBe(1);
  });

  it('reads a path as it writes it', () => {
    const path = [
      { node: 'main.a', way: 'x: y' },
      { node: 'sub.b', way: 'apple, pear' },
    ];
    expect(parsePath(pathText(path))).toEqual(path);
    expect(parsePath('')).toEqual([]);
    expect(parsePath('main.a')).toBeNull();
  });

  it('are closed with all below them', () => {
    const view = { ...CLOSED, open: open([a!], [a!, b!], [c!]), selected: [a!, b!, d!] };
    const closed = close(view, [a!]);
    expect([...closed.open.keys()]).toEqual(['main.a: c']);
    expect(closed.selected).toEqual([a!]);
  });
});

describe('the page', () => {
  let jobs: Job[];
  let asked: string[];
  let answer: (path: string, body: string) => [number, unknown];
  const overview = (policies: string[]) => ({
    fingerprint: 'f',
    name: 'Project',
    errors: [],
    policies,
    metrics: [],
    combos: null,
    graphs: ['sub'],
  });

  let project: ReturnType<typeof overview>;

  beforeEach(() => {
    jobs = [];
    asked = [];
    project = overview(['a', 'b', 'c']);
    answer = () => [410, { message: 'gone' }];
    window.location.hash = '#/tree';
    vi.stubGlobal('fetch', async (url: string, init?: RequestInit) => {
      asked.push(url);
      const [status, body] = url.endsWith('/open') || url.endsWith('/search')
        ? answer(url, init!.body as string)
        : url === '/api/project'
          ? [200, project]
          : url === '/api/jobs'
            ? [200, jobs]
            : [200, jobs.find((job) => url === `/api/jobs/${job.id}`)];
      return new Response(JSON.stringify(body), { status });
    });
  });

  afterEach(() => {
    cleanup();
    vi.unstubAllGlobals();
    window.location.hash = '';
  });

  function show() {
    const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
    render(
      <MantineProvider>
        <QueryClientProvider client={client}>
          <App />
        </QueryClientProvider>
      </MantineProvider>,
    );
  }

  function made(policies: (string | null)[], root: Opened): Job {
    const names = policies.filter((p) => p !== null);
    return {
      id: 1,
      fingerprint: 'f',
      request: { kind: 'tree', policies: names, seed: 1, campaign: 1, runs: 100, unfold: [] },
      state: 'done',
      done: 100,
      total: 100,
      seconds: 1,
      message: null,
      report: {
        info: {
          project: 'Project',
          seed: 1,
          runs: 100,
          policies,
          unfolded: [],
          progress: null,
        },
        root,
      },
    };
  }

  const lines = () => screen.getAllByRole('treeitem').map((l) => l.getAttribute('aria-label'));

  it('with no tree yet says so, and chooses the first policy', async () => {
    show();
    expect(await screen.findByText(/No tree has been made yet/)).toBeDefined();
    await screen.findByRole('combobox', { name: 'Unfold' });
    const chosen = document.querySelectorAll('.mantine-Pill-label');
    expect([...chosen].map((pill) => pill.textContent)).toEqual(['a']);
    expect(screen.queryByRole('textbox', { name: 'Runs per player' })).toBeNull();
    expect(screen.queryByRole('tree')).toBeNull();
  });

  it('of one policy without a name has no legend', async () => {
    project = overview([]);
    jobs = [made([null], opened([null], [], [{ chain: [step('x')], runs: [100], leaf: true }]))];
    show();
    await screen.findByRole('tree');
    expect(lines()).toEqual(['Start', 'main.a: x; step 100% (100–100), 100 of 100; here 100% (100–100)']);
    expect(screen.queryByRole('list', { name: 'Policies' })).toBeNull();
    const leaf = screen.getAllByRole('treeitem')[1]!;
    expect(leaf.getAttribute('aria-expanded')).toBeNull();
    expect(within(leaf).queryByRole('button', { name: 'Open' })).toBeNull();
  });

  it('of three policies shows each, one not taking a line, and the others', async () => {
    const names = ['a', 'b', 'c'];
    const root = opened(names, [], [
      { chain: [step('x', 'sub')], runs: [90, 100, 0] },
      { chain: [step('y')], runs: [6, 0, 60], shown: false, leaf: true },
      { chain: [step('z')], runs: [4, 0, 40], shown: false, leaf: true },
    ]);
    jobs = [made(names, root)];
    show();
    await screen.findByRole('tree');
    const legend = screen.getByRole('list', { name: 'Policies' });
    expect(within(legend).getAllByRole('listitem').map((i) => i.textContent?.trim())).toEqual(names);
    const [, first, others] = screen.getAllByRole('treeitem');
    expect([...first!.querySelectorAll('.node-cell')].map((cell) => cell.textContent)).toEqual([
      '90%90% of all',
      '100%100% of all',
      'not taken',
    ]);
    expect(within(first!).getByRole('button', { name: 'Unfold sub' })).toBeDefined();
    expect(others!.getAttribute('aria-label')).toBe('2 others, a: 10%, b: 0%, c: 100%');
    fireEvent.click(others!);
    expect(lines()).toHaveLength(5);
    expect(others!.getAttribute('aria-expanded')).toBe('true');
  });

  it('says that a tree is no longer kept, and shows nothing of it', async () => {
    const root = opened(['a'], [], [{ chain: [step('x')], runs: [100] }]);
    jobs = [made(['a'], root)];
    show();
    fireEvent.click(await screen.findByRole('button', { name: 'Open' }));
    expect(await screen.findByText('This tree is no longer kept. Make it again.')).toBeDefined();
    expect(screen.queryByRole('tree')).toBeNull();
    expect(screen.queryByText(/^Result:/)).toBeNull();
    expect(screen.getByRole('button', { name: 'Make the tree' })).toBeDefined();
  });

  /** The text of each row of the body of a table of the side panel. */
  const rowsOf = (name: string) =>
    [...screen.getByRole('table', { name }).querySelectorAll('tbody tr')].map((row) =>
      [...row.children].map((cell) => cell.textContent.trim()),
    );

  const measured = (policies: string[]) => {
    const root = opened(policies, [], [{ chain: [step('x')], runs: policies.map(() => 100) }]);
    for (const [i, policy] of root.policies.entries()) {
      policy.follows!.outcomes = [{ outcome: 'win', runs: i, share: i / 100, low: 0, high: 1 }];
      policy.state!.variables = [{ variable: 'v', spread: { kind: 'same', value: i + 1 } }];
    }
    root.gaps = policies.slice(1).map((policy) => ({
      policy,
      other: policies[0]!,
      here: { difference: 0, low: 0, high: 0 },
      win: { difference: 0.01, low: -0.01, high: 0.03 },
      progress: null,
    }));
    return root;
  };

  it('has in its panel one column for one policy', async () => {
    jobs = [made(['a'], measured(['a']))];
    show();
    await screen.findByRole('tree');
    expect(rowsOf('How likely')).toEqual([['Getting here', '100% (100–100)100 of 100']]);
    expect(rowsOf('Outcomes')).toEqual([['win', '0% (0 to 100)']]);
    expect(rowsOf('Variables')).toEqual([['v', '1']]);
    expect(screen.queryByRole('table', { name: 'Gaps between policies' })).toBeNull();
  });

  it('has in its panel a row for each of several policies', async () => {
    jobs = [made(['a', 'b'], measured(['a', 'b']))];
    show();
    await screen.findByRole('tree');
    expect(rowsOf('How likely')).toEqual([
      ['Getting here'],
      ['a', '100% (100–100)100 of 100'],
      ['b', '100% (100–100)100 of 100'],
    ]);
    expect(rowsOf('Outcomes')).toEqual([
      ['win'],
      ['a', '0% (0 to 100)'],
      ['b', '1% (0 to 100)'],
    ]);
    expect(rowsOf('Variables')).toEqual([['v'], ['a', '1'], ['b', '2']]);
    expect(rowsOf('Gaps between policies')).toEqual([
      ['b less a'],
      ['Getting here, points', '0 (0 to 0)'],
      ['Win, points', '+1 (-1 to +3)'],
    ]);
  });

  it('says of each pin whether it still occurs, and drops one on request', async () => {
    const root = opened(['a'], [], [{ chain: [step('x')], runs: [100] }]);
    jobs = [made(['a'], root)];
    const untaken = opened(['a'], [step('z')], []);
    untaken.policies[0]!.here = chance(0, 100);
    answer = (_, body) => {
      const path = (JSON.parse(body) as { path: TreeStep[] }).path;
      const last = path.at(-1)!;
      if (last.way === 'x') return [200, opened(['a'], path, [])];
      if (last.way === 'z') return [200, untaken];
      if (last.way === 'gone') {
        return [422, { message: 'no run takes this path', taken: [step('x')] }];
      }
      return [422, { message: `no node called '${last.node}'` }];
    };
    window.location.hash = formatHash({
      ...parseHash('#/tree'),
      pins: ['main.a: x', 'main.a: z', 'main.a: gone', 'main.a: x > main.b: q'],
    });
    show();
    const pins = await screen.findByRole('region', { name: 'Pins' });
    const items = () => within(pins).getAllByRole('listitem').map((li) => li.textContent);
    await waitFor(() =>
      expect(items()).toEqual([
        'main.a: x×',
        'main.a: z×no run takes it',
        'main.a: gone×no longer occurs; still reached: main.a: x',
        // The server does not say for an unknown node, so the start of the path is opened.
        'main.b: q×no longer occurs; still reached: main.a: x',
      ]),
    );
    fireEvent.click(within(pins).getByRole('button', { name: 'Remove the pin main.a: gone' }));
    expect(items()).toHaveLength(3);
    expect(parseHash(window.location.hash).pins).toEqual([
      'main.a: x',
      'main.a: z',
      'main.a: x > main.b: q',
    ]);
  });

  it('pins the viewed path, and shows the pins side by side', async () => {
    const root = opened(['a'], [], [
      { chain: [step('x')], runs: [60], leaf: true },
      { chain: [step('y')], runs: [40], leaf: true },
    ]);
    jobs = [made(['a'], root)];
    answer = (_, body) => [200, opened(['a'], (JSON.parse(body) as { path: TreeStep[] }).path, [])];
    show();
    await screen.findByRole('tree');
    const panel = () => screen.getByRole('complementary', { name: 'The line looked at' });
    for (const way of ['x', 'y']) {
      fireEvent.click(screen.getByRole('treeitem', { name: new RegExp(`^main.a: ${way};`) }));
      fireEvent.click(within(panel()).getByRole('button', { name: 'Pin' }));
    }
    expect(parseHash(window.location.hash).pins).toEqual(['main.a: x', 'main.a: y']);
    fireEvent.click(screen.getByRole('button', { name: 'Side by side' }));
    await screen.findByRole('complementary', { name: 'Pinned: main.a: x' });
    expect(screen.getByRole('complementary', { name: 'Pinned: main.a: y' })).toBeDefined();
    expect(screen.queryByRole('complementary', { name: 'The line looked at' })).toBeNull();
  });

  it('shows a share for each collection, and the paths of the one chosen', async () => {
    jobs = [made(['a'], opened(['a'], [], [{ chain: [step('x')], runs: [100] }]))];
    const part = (runs: number, way: string) => ({
      policies: [chance(runs, 100)],
      paths: [{ path: [step(way)], policies: [chance(runs, 100)] }],
      others: { paths: 0, runs: [0] },
    });
    const found: Found = {
      search: { kind: 'name', name: 'coin', matched: ['item'] },
      notes: [],
      ...part(60, 'x'),
      held: [
        { collection: 'pile', ...part(40, 'y') },
        { collection: 'hand', ...part(25, 'z') },
      ],
    };
    answer = (path) =>
      path.endsWith('/search') ? [200, found] : [200, opened(['a'], [step('x')], [])];
    show();
    const field = await screen.findByRole('textbox', { name: 'Search' });
    const find = screen.getByRole('button', { name: 'Find' }) as HTMLButtonElement;
    fireEvent.change(field, { target: { value: 'coin' } });
    await waitFor(() => expect(find.disabled).toBe(false));
    fireEvent.click(find);
    const table = await screen.findByRole('table', { name: 'Runs that found it' });
    const texts = (role: string) =>
      within(table)
        .getAllByRole(role)
        .map((cell) => cell.textContent);
    expect(texts('columnheader')).toEqual(['Anywhere', 'pile', 'hand']);
    expect(texts('cell').slice(-3)).toEqual(['60%', '40%', '25%']);
    const listed = () => screen.getByRole('list', { name: 'Paths found' }).textContent;
    expect(listed()).toContain('main.a: x');
    fireEvent.click(screen.getByRole('radio', { name: 'hand' }));
    expect(listed()).toContain('main.a: z');
    expect(listed()).toContain('25%');
  });

  it('shows a way not taken in grey, opens it, says what it changes, and pins it', async () => {
    const forced = { ...step('y'), forced: true };
    const root = opened(['a'], [], [{ chain: [step('x')], runs: [100] }]);
    root.untaken = [{ path: [forced], child: null, policies: [7980] }];
    const node = opened(['a'], [forced], [{ chain: [step('z')], runs: [100], leaf: true }]);
    node.policies[0]!.what_if = {
      runs: 100,
      stood: 100,
      win: { difference: -0.05, low: -0.06, high: -0.04 },
      progress: null,
    };
    jobs = [made(['a'], root)];
    const paths: TreeStep[][] = [];
    answer = (_, body) => {
      paths.push((JSON.parse(body) as { path: TreeStep[] }).path);
      return [200, node];
    };
    show();
    const line = await screen.findByRole('treeitem', { name: /what if/ });
    expect(line.getAttribute('aria-label')).toBe('force main.a: y, what if; a: could 7,980');
    expect(line.querySelector('.node-cells')!.textContent).toBe('could 7,980');
    expect(line.querySelector('.node-bar')).toBeNull();
    expect(line.querySelector('.node-label')!.className).toContain('quiet');
    fireEvent.click(line);
    await waitFor(() => expect(lines()).toHaveLength(4));
    expect(paths[0]).toEqual([{ node: 'main.a', way: 'y', forced: true }]);
    const panel = screen.getByRole('complementary', { name: 'The line looked at' });
    await within(panel).findByRole('table', { name: 'What the force changes' });
    expect(rowsOf('What the force changes')).toEqual([
      ['a'],
      ['Could take it', '100 of 100'],
      ['Win, points', expect.stringContaining('-5')],
    ]);
    fireEvent.click(within(panel).getByRole('button', { name: 'Pin' }));
    expect(parseHash(window.location.hash).pins).toEqual(['force main.a: y']);
    // A reload with the pin in the address.
    cleanup();
    show();
    const pins = await screen.findByRole('region', { name: 'Pins' });
    await waitFor(() => expect(paths.length).toBeGreaterThan(1));
    expect(within(pins).getByRole('button', { name: 'force main.a: y' })).toBeDefined();
    // The line is pinned, and the pin opens it again.
    expect(await screen.findByRole('button', { name: 'Unpin' })).toBeDefined();
    expect(within(pins).queryByText(/no longer occurs/)).toBeNull();
    fireEvent.click(within(pins).getByRole('button', { name: 'force main.a: y' }));
    await waitFor(() =>
      expect(screen.getByRole('treeitem', { name: /what if/ }).getAttribute('aria-selected')).toBe(
        'true',
      ),
    );
  });

  it('opens a line by its path, once', async () => {
    const root = opened(['a'], [], [{ chain: [step('x')], runs: [100] }]);
    jobs = [made(['a'], root)];
    const below = opened(['a'], [step('x')], [{ chain: [step('y')], runs: [100], leaf: true }]);
    answer = () => [200, below];
    show();
    fireEvent.click(await screen.findByRole('button', { name: 'Open' }));
    await waitFor(() => expect(lines()).toHaveLength(3));
    fireEvent.click(screen.getByRole('button', { name: 'Close' }));
    expect(lines()).toHaveLength(2);
    fireEvent.click(screen.getByRole('button', { name: 'Open' }));
    expect(lines()).toHaveLength(3);
    expect(asked.filter((url) => url.endsWith('/open'))).toHaveLength(1);
  });
});
