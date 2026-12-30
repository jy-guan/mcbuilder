// Finds things in a tree: paths, colours, and which lines are open. No statistics are calculated
// here.

import type {
  Chance,
  Child,
  ExactNode,
  ExactStep,
  Opened,
  TreeStep,
  Untaken,
} from '../api/types.ts';
import * as format from './format.ts';

export type Path = TreeStep[];

export const stepText = (step: TreeStep) =>
  `${step.forced ? 'force ' : ''}${step.node}: ${step.way}`;

/** A path as `mcb tree --open` takes it. */
export const pathText = (path: Path) => path.map(stepText).join(' > ');

/** Steps are the same if their node and way are, and whether they are forced. */
const same = (a: TreeStep, b: TreeStep) =>
  a.node === b.node && a.way === b.way && Boolean(a.forced) === Boolean(b.forced);

/** The path that those of a node's children begin with. */
export const base = (node: Opened): Path => [...node.path, ...node.chain];

export const childPath = (node: Opened, child: Child): Path => [...base(node), ...child.chain];

/** Reads a path as [`pathText`] writes it, or `null` if it is not one. */
export function parsePath(text: string): Path | null {
  if (text.trim() === '') return [];
  const steps: Path = [];
  for (const part of text.split(' > ')) {
    const at = part.indexOf(':');
    if (at < 0) return null;
    // Node names have no spaces.
    const node = part.slice(0, at).trim();
    const forced = node.startsWith('force ');
    const step = { node: forced ? node.slice(6).trim() : node, way: part.slice(at + 1).trim() };
    steps.push(forced ? { ...step, forced } : step);
  }
  return steps;
}

/** Whether `path` begins with all the steps of `start`. */
const begins = (path: Path, start: Path) =>
  start.length <= path.length && start.every((step, i) => same(step, path[i]!));

/** How many colours there are. */
export const SLOTS = 8;

/**
 * The colour, from 1 to 8, of each policy of a tree. A project of up to eight
 * policies gives each the colour of its place among them. With more, each takes
 * the first colour free, in the order chosen, and keeps the one `held` while it
 * stays in the tree. A policy without one is left out.
 */
export function slots(
  project: string[],
  drawn: (string | null)[],
  chosen: string[],
  held: ReadonlyMap<string, number>,
): Map<string, number> {
  const names = drawn.map((name) => name ?? '');
  const found = new Map<string, number>();
  for (const name of names) {
    const place = project.indexOf(name);
    const slot = project.length <= SLOTS ? (place < 0 ? undefined : place + 1) : held.get(name);
    if (slot !== undefined) found.set(name, slot);
  }
  const rank = (name: string) => {
    const at = chosen.indexOf(name);
    return at < 0 ? chosen.length : at;
  };
  for (const name of [...names].sort((a, b) => rank(a) - rank(b))) {
    if (found.has(name)) continue;
    const used = new Set(found.values());
    let slot = 1;
    while (used.has(slot)) slot += 1;
    if (slot <= SLOTS) found.set(name, slot);
  }
  return found;
}

/** A share with its interval, as `62% (61–63)`. */
export function interval({ share, low, high }: Chance): string {
  return `${format.percent(share)} (${format.number(low * 100)}–${format.number(high * 100)})`;
}

/** A chance of a step, or of arrival somewhere, with its count. */
export function counted(chance: Chance, of: number): string {
  return `${interval(chance)}, ${format.count(chance.runs)} of ${format.count(of)}`;
}

/** Whether a policy has any run that takes a step. */
export const takes = (step: Chance | null): step is Chance => step !== null && step.runs > 0;

/** What is said of the exact chances of a child, if it has any. */
function exactly(found: ExactStep | undefined): string[] {
  if (!found) return [];
  const step = `exact ${format.exact(found.step)}`;
  return found.here === undefined ? [step] : [step, `exact here ${format.exact(found.here)}`];
}

/** Whether a cell says that the policy took a step, or could. */
export const possible = (found: ExactStep | undefined): found is ExactStep =>
  found !== undefined && found.step > 0;

/** What the exact numbers of a node follow from, as `mcb tree` says it. */
export function basisText({ basis }: ExactNode): string {
  const states = (count: number) => `${format.count(count)} ${count === 1 ? 'state' : 'states'}`;
  // An empty spread: the policy never takes the path.
  if (basis.kind !== 'none' && basis.states === 0) return 'Exact: no run can get here';
  if (basis.kind === 'start') return `Exact from the start, ${states(basis.states)}`;
  if (basis.kind === 'none') return `Not exact: ${basis.why}`;
  const at = basis.at.length === 0 ? 'the start' : pathText(basis.at);
  const all =
    basis.runs === 1 ? 'the only run was' : `all ${format.count(basis.runs)} runs were`;
  return `Exact from ${at}, where ${all} in one state: ${basis.why}`;
}

/**
 * Why what follows is not exact, for each policy that has a reason. It is said once if it is the
 * same for all.
 */
export function unsolvedText(all: { policy: string | null; exact: ExactNode }[]): string[] {
  const line = (why: string) => `What follows is not exact: ${why}`;
  // Where no run can get, the basis says all there is.
  const policies = all.filter(({ exact }) => exact.basis.kind === 'none' || exact.basis.states > 0);
  const first = policies[0]?.exact.unsolved;
  if (first !== undefined && policies.every((p) => p.exact.unsolved === first)) return [line(first)];
  return policies.flatMap(({ policy, exact }) => {
    if (exact.unsolved === undefined) return [];
    return [policy === null ? line(exact.unsolved) : `${policy}: ${line(exact.unsolved)}`];
  });
}

/** What the accessible name of a line says of one policy. */
export function described(
  policy: string | null,
  step: Chance | null,
  here: Chance,
  parent: number,
  exact?: ExactStep,
): string {
  const about = policy === null ? '' : `${policy}: `;
  if (!takes(step)) {
    const found = possible(exact) ? exactly(exact) : [];
    return [`${about}not taken`, ...found].join(', ');
  }
  const found = [`step ${counted(step, parent)}; here ${interval(here)}`, ...exactly(exact)];
  return `${about}${found.join(', ')}`;
}

/** The tooltip of a line's cell. */
export function tooltip(
  policy: string | null,
  step: Chance | null,
  here: Chance,
  parent: number,
  runs: number,
  exact?: ExactStep,
): string {
  const taken = takes(step) ? `This step: ${counted(step, parent)}` : 'This step: not taken';
  const lines = [taken, `Getting here: ${counted(here, runs)}`, ...exactly(exact)];
  return (policy === null ? lines : [policy, ...lines]).join('\n');
}

/** What is open in the outline, by the paths of its lines. */
export interface Unfolding {
  /** The open lines, by [`pathText`]. */
  open: ReadonlyMap<string, Path>;
  /** By the path of a node, how many of its other children are listed. */
  others: ReadonlyMap<string, number>;
  /** The lines whose steps are all shown. */
  chains: ReadonlySet<string>;
  /** The viewed line. It is empty for the start. */
  selected: Path;
  /** The viewed path was chosen as a path, so it may end inside a line. */
  exact?: boolean;
}

export const CLOSED: Unfolding = {
  open: new Map(),
  others: new Map(),
  chains: new Set(),
  selected: [],
};

/** How many of the other children are listed at first. */
export const LISTED = 200;

/**
 * Opens in a new tree what was open in the old one, wherever its paths still
 * occur, and says how many open lines do not. A line that is now part of a
 * longer one, or split into two, is opened with what it has become. The ways
 * to the ends of the paths of `reach` are opened too.
 */
export async function reopen(
  root: Opened,
  before: Unfolding,
  opened: (path: Path) => Promise<Opened>,
  reach: Path[] = [],
): Promise<{ view: Unfolding; lost: number }> {
  const open = new Map<string, Path>();
  const others = new Map(before.others);
  let selected: Path = [];
  let lost = 0;

  interface Wanted {
    path: Path;
    open: boolean;
    select: boolean;
  }

  /** Lists the others of `node`, if need be, so that the line of its child is there. */
  function show(node: Opened, index: number) {
    if (node.children[index]!.shown) return;
    const key = pathText(base(node));
    const place = node.children.slice(0, index).filter((c) => !c.shown).length;
    others.set(key, Math.max(others.get(key) ?? LISTED, place + 1));
  }

  async function visit(node: Opened, wanted: Wanted[]) {
    const from = base(node);
    const found = new Map<number, Wanted[]>();
    // Those that go by a way not taken here, by the path of its line.
    const forced = new Map<string, { line: Untaken; here: Wanted[] }>();
    for (const one of wanted) {
      const line = node.untaken.find((u) => begins(one.path, u.path));
      if (line) {
        const key = pathText(line.path);
        forced.set(key, { line, here: [...(forced.get(key)?.here ?? []), one] });
        continue;
      }
      // It ends among the steps that every run begins with.
      if (!one.open && one.path.length <= from.length && begins(from, one.path)) {
        if (one.select) selected = one.path;
        continue;
      }
      const next = one.path[from.length];
      const index = node.children.findIndex((child) => next && same(child.chain[0]!, next));
      const path = index < 0 ? [] : childPath(node, node.children[index]!);
      const agrees = index >= 0 && path.every((step, i) => !one.path[i] || same(step, one.path[i]));
      if (!agrees) {
        lost += Number(one.open);
        // A forced path that has no line, such as one of a way that every policy takes.
        if (one.select && one.path.some((step) => step.forced)) selected = one.path;
      } else found.set(index, [...(found.get(index) ?? []), one]);
    }
    for (const [index, here] of found) {
      const child = node.children[index]!;
      const path = childPath(node, child);
      const deeper = here.filter((one) => one.path.length > path.length);
      const ends = here.filter((one) => one.path.length <= path.length);
      const viewed = ends.find((one) => one.select);
      if (viewed) selected = before.exact ? viewed.path : path;
      if (ends.length > 0 || deeper.length > 0) show(node, index);
      if (child.leaf) {
        lost += [...ends, ...deeper].filter((one) => one.open).length;
        continue;
      }
      if (deeper.length === 0 && !ends.some((one) => one.open)) continue;
      open.set(pathText(path), path);
      if (deeper.length > 0) await visit(await opened(path), deeper);
    }
    for (const [key, { line, here }] of forced) {
      if (line.child !== null) show(node, line.child);
      const deeper = here.filter((one) => one.path.length > line.path.length);
      if (here.some((one) => one.select)) {
        selected = here.find((one) => one.select)!.path;
      }
      if (deeper.length === 0 && !here.some((one) => one.open)) continue;
      open.set(key, line.path);
      if (deeper.length > 0) await visit(await opened(line.path), deeper);
    }
  }

  const wanted: Wanted[] = [...before.open.values()].map((path) => ({
    path,
    open: true,
    select: false,
  }));
  if (before.selected.length > 0) {
    wanted.push({ path: before.selected, open: false, select: true });
  }
  wanted.push(...reach.map((path) => ({ path, open: false, select: false })));
  await visit(root, wanted);
  const exact = before.exact === true && selected.length > 0;
  const view: Unfolding = { open, others, chains: before.chains, selected };
  return { view: exact ? { ...view, exact } : view, lost };
}

/** One line of the outline. */
export type Row = { key: string; level: number } & (
  | { type: 'start' }
  | {
      type: 'line';
      path: Path;
      child: Child;
      /** The node that it is a child of. */
      parent: Opened;
      open: boolean;
    }
  /** A way of a choice that a policy did not take, which is opened by forcing it. */
  | {
      type: 'untaken';
      path: Path;
      /** The steps from the node, as on the line of a child. */
      steps: Path;
      line: Untaken;
      open: boolean;
    }
  | { type: 'others'; of: string; parent: Opened; expanded: boolean }
  | { type: 'more'; of: string; hidden: number }
  | { type: 'waiting'; error: string | null }
);

/** An opened node, or why it is not there yet. */
export interface Fetched {
  node?: Opened;
  error?: string;
}

/** The lines of the outline, from the top. */
export function rows(
  root: Opened,
  view: Unfolding,
  fetched: (key: string) => Fetched,
): Row[] {
  const found: Row[] = [{ type: 'start', key: '', level: 1 }];
  function line(node: Opened, child: Child, level: number) {
    const path = childPath(node, child);
    const key = pathText(path);
    const open = view.open.has(key);
    found.push({ type: 'line', key, level, path, child, parent: node, open });
    if (open) below(key, level + 1);
    // A sibling of the child, since its path holds only the steps before the choice.
    untaken(node, node.children.indexOf(child), level);
  }
  function below(key: string, level: number) {
    const { node, error } = fetched(key);
    if (node) under(node, level);
    else found.push({ type: 'waiting', key: `waiting ${key}`, level, error: error ?? null });
  }
  /** The lines of the ways not taken at a child of `node`, or with `null`, at the node itself. */
  function untaken(node: Opened, child: number | null, level: number) {
    for (const one of node.untaken) {
      if (one.child !== child) continue;
      const key = pathText(one.path);
      const open = view.open.has(key);
      const from = base(node).length;
      const steps = one.path.length > from ? one.path.slice(from) : one.path;
      found.push({ type: 'untaken', key, level, path: one.path, steps, line: one, open });
      if (open) below(key, level + 1);
    }
  }
  function under(node: Opened, level: number) {
    for (const child of node.children) if (child.shown) line(node, child, level);
    untaken(node, null, level);
    const hidden = node.children.filter((child) => !child.shown);
    if (hidden.length === 0) return;
    const of = pathText(base(node));
    const listed = view.others.get(of);
    const expanded = listed !== undefined;
    found.push({ type: 'others', key: `others ${of}`, level, of, parent: node, expanded });
    if (!expanded) return;
    for (const child of hidden.slice(0, listed)) line(node, child, level + 1);
    if (hidden.length > listed) {
      const more = hidden.length - listed;
      found.push({ type: 'more', key: `more ${of}`, level: level + 1, of, hidden: more });
    }
  }
  under(root, 1);
  return found;
}

/** Closes a line, and with it all that is below it. */
export function close(view: Unfolding, path: Path): Unfolding {
  const inside = (other: Path) => begins(other, path);
  const open = new Map([...view.open].filter(([, other]) => !inside(other)));
  const selected = inside(view.selected) && view.selected.length > path.length ? path : view.selected;
  return { ...view, open, selected };
}

/**
 * The key of the line that holds the end of a path: the path itself, or the line that it ends
 * inside. `undefined` if no line shown does.
 */
export function holding(root: Opened, lines: Row[], path: Path): string | undefined {
  if (path.length <= root.chain.length && begins(root.chain, path)) return '';
  const key = pathText(path);
  if (lines.some((row) => row.type === 'untaken' && row.key === key)) return key;
  const found = lines.find(
    (row) =>
      row.type === 'line' &&
      path.length > row.path.length - row.child.chain.length &&
      begins(row.path, path),
  );
  return found?.key;
}
