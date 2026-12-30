// The numbers of the line looked at.

import { Button, Code, CopyButton, Loader, Table } from '@mantine/core';
import { useState, type ReactNode } from 'react';
import type {
  Chance,
  Difference,
  ExactFollows,
  Follows,
  Opened,
  Spread,
  TreeInfo,
} from '../api/types.ts';
import * as format from '../lib/format.ts';
import {
  basisText,
  interval,
  pathText,
  takes,
  unsolvedText,
  type Path,
  type Row,
} from '../lib/tree.ts';
import { Swatch, type Shown } from './Outline.tsx';
import { TwoLines } from './TwoLines.tsx';

/** How many of the items held are shown until all are asked for. */
const HELD = 10;

function Name({ one }: { one: Shown }) {
  if (one.policy === null) return null;
  return (
    <span className="policy-name">
      <Swatch slot={one.slot} /> {one.policy}
    </span>
  );
}

/** A chance with its interval and its count, on lines of their own. */
function Counted({ chance, of }: { chance: Chance; of: number }) {
  return (
    <>
      <TwoLines text={interval(chance)} />
      <span className="bounds">
        {format.count(chance.runs)} of {format.count(of)}
      </span>
    </>
  );
}

interface Thing {
  name: string;
  /** What one policy has of it, by its place in the report. */
  cell: (index: number) => ReactNode;
  /** The exact value that one policy has of it, where there is one. */
  exact?: (index: number) => ReactNode;
}

/**
 * A table of things, each with what every policy has of it. A column for each
 * policy would not fit, so with several each thing has a row of its name and
 * then one for each policy.
 */
function ByPolicy({
  label,
  head,
  shown,
  rows,
}: {
  label: string;
  head: string;
  shown: Shown[];
  rows: Thing[];
}) {
  const only = shown.length === 1 ? shown[0]! : null;
  const exact = rows.some((row) => shown.some((one) => row.exact?.(one.index) !== undefined));
  const found = (row: Thing, index: number) =>
    exact && <Table.Td className="exact">{row.exact?.(index) ?? '-'}</Table.Td>;
  return (
    <Table className="numbers" aria-label={label} horizontalSpacing="xs">
      <colgroup>
        <col className="first" />
        <col />
        {exact && <col className="exact" />}
      </colgroup>
      <Table.Thead>
        <Table.Tr>
          {only ? (
            <>
              <Table.Th>{head}</Table.Th>
              <Table.Th>{only.policy === null ? 'Value' : <Name one={only} />}</Table.Th>
            </>
          ) : (
            <Table.Th colSpan={2}>{head}</Table.Th>
          )}
          {exact && <Table.Th>Exact</Table.Th>}
        </Table.Tr>
      </Table.Thead>
      {only ? (
        <Table.Tbody>
          {rows.map((row, i) => (
            <Table.Tr key={i}>
              <Table.Th scope="row">{row.name}</Table.Th>
              <Table.Td>{row.cell(only.index)}</Table.Td>
              {found(row, only.index)}
            </Table.Tr>
          ))}
        </Table.Tbody>
      ) : (
        rows.map((row, i) => (
          <Table.Tbody key={i}>
            <Table.Tr className="group">
              <Table.Th scope="rowgroup" colSpan={exact ? 3 : 2}>
                {row.name}
              </Table.Th>
            </Table.Tr>
            {shown.map((one) => (
              <Table.Tr key={one.index}>
                <Table.Th scope="row">
                  <Name one={one} />
                </Table.Th>
                <Table.Td>{row.cell(one.index)}</Table.Td>
                {found(row, one.index)}
              </Table.Tr>
            ))}
          </Table.Tbody>
        ))
      )}
    </Table>
  );
}

function Part({ title, children }: { title: string; children: ReactNode }) {
  return (
    <section aria-label={title}>
      <h3>{title}</h3>
      {children}
    </section>
  );
}

function outcomes(shown: Shown[], node: Opened, progress: string | null) {
  // Every policy that gets here has the same outcomes, metrics and ends.
  const sampled = node.policies.find((p) => p.follows)?.follows;
  const solved = node.policies.find((p) => p.exact.follows)?.exact.follows;
  const all = sampled ?? solved;
  if (!all) return null;
  const of = (read: (follows: Follows) => string) => (index: number) => {
    const follows = node.policies[index]!.follows;
    return follows ? <TwoLines text={read(follows)} /> : '-';
  };
  const exact = (read: (follows: ExactFollows) => string) => (index: number) => {
    const follows = node.policies[index]!.exact.follows;
    return follows ? read(follows) : undefined;
  };
  const metrics = all.metrics
    .map((metric, index) => ({ metric, index }))
    .sort((a, b) => Number(b.metric.metric === progress) - Number(a.metric.metric === progress));
  return (
    <>
      <ByPolicy
        label="Outcomes"
        head="Outcome"
        shown={shown}
        rows={all.outcomes.map((outcome, i) => ({
          name: format.outcomeName(outcome.outcome),
          cell: of((f) => {
            const o = f.outcomes[i]!;
            return format.share(o.share, o.low, o.high);
          }),
          exact: exact((f) => format.exact(f.outcomes[i]!.share)),
        }))}
      />
      {metrics.length > 0 && (
        <ByPolicy
          label="Metrics"
          head="Mean"
          shown={shown}
          rows={metrics.map(({ metric, index }) => ({
            name: metric.metric,
            cell: of((f) => {
              const m = f.metrics[index]!;
              return format.mean(m.mean, m.low, m.high, m.type === 'boolean');
            }),
            exact: exact((f) => {
              const m = f.metrics[index]!;
              if (m.mean === null) return '-';
              return m.type === 'boolean' ? format.exact(m.mean) : format.figured(m.mean, 5);
            }),
          }))}
        />
      )}
      <ByPolicy
        label="Ends"
        head="End"
        shown={shown}
        rows={all.ends.map((end, i) => ({
          name: end.node,
          cell: of((f) => {
            const e = f.ends[i]!;
            return format.share(e.share, e.low, e.high);
          }),
          exact: exact((f) => format.exact(f.ends[i]!.share)),
        }))}
      />
    </>
  );
}

/** What the exact numbers follow from, a line for each policy. */
function Basis({ node, shown }: { node: Opened; shown: Shown[] }) {
  return (
    <div className="basis" role="note" aria-label="Exact numbers">
      {shown.map((one) => (
        <p key={one.index}>
          <Name one={one} />
          {one.policy !== null && ': '}
          {basisText(node.policies[one.index]!.exact)}
        </p>
      ))}
      {unsolvedText(node.policies).map((line) => (
        <p key={line} className="quiet">
          {line}
        </p>
      ))}
    </div>
  );
}

function spread(found: Spread): string {
  switch (found.kind) {
    case 'same':
      return typeof found.value === 'number' ? format.number(found.value) : String(found.value);
    case 'numbers':
      return `${format.number(found.mean)} (${format.number(found.min)}–${format.number(found.max)})`;
    case 'booleans':
      return `true in ${format.percent(found.share)}`;
    case 'texts':
      return found.values.map((v) => `${v.value} ${format.percent(v.share)}`).join(', ');
  }
}

/** The items of a collection, those most held by any policy first. */
function Items({ node, shown, index }: { node: Opened; shown: Shown[]; index: number }) {
  const [all, setAll] = useState(false);
  const held = shown.map((one) => node.policies[one.index]!.state?.collections[index]);
  const name = held.find((found) => found)!.collection;
  const most = new Map<string, number>();
  for (const found of held) {
    for (const { item, share } of found?.items ?? []) {
      most.set(item, Math.max(most.get(item) ?? 0, share));
    }
  }
  // Stable, so that items held alike stay in the engine's order.
  const items = [...most].sort((a, b) => b[1] - a[1]).map(([item]) => item);
  if (items.length === 0) {
    return (
      <p>
        {name}: <span className="quiet">nothing</span>
      </p>
    );
  }
  return (
    <>
      <ByPolicy
        label={name}
        head={name}
        shown={shown}
        rows={(all ? items : items.slice(0, HELD)).map((item) => ({
          name: item,
          cell: (policy) => {
            const state = node.policies[policy]!.state;
            if (!state) return '-';
            const found = state.collections[index]!.items.find((i) => i.item === item);
            return format.percent(found?.share ?? 0);
          },
        }))}
      />
      {items.length > HELD && (
        <Button variant="default" size="compact-sm" onClick={() => setAll(!all)}>
          {all ? 'Show fewer' : `Show all ${format.count(items.length)}`}
        </Button>
      )}
    </>
  );
}

function State({ node, shown }: { node: Opened; shown: Shown[] }) {
  const all = node.policies.find((p) => p.state)?.state;
  if (!all) return <p className="quiet">No run gets here.</p>;
  const statuses = [
    ...new Set(node.policies.flatMap((p) => p.state?.statuses.map((s) => s.status) ?? [])),
  ];
  return (
    <>
      {all.variables.length > 0 && (
        <ByPolicy
          label="Variables"
          head="Variable"
          shown={shown}
          rows={all.variables.map((variable, i) => ({
            name: variable.variable,
            cell: (index) => {
              const state = node.policies[index]!.state;
              return state ? spread(state.variables[i]!.spread) : '-';
            },
          }))}
        />
      )}
      {all.collections.map((collection, i) => (
        <Items key={collection.collection} node={node} shown={shown} index={i} />
      ))}
      {statuses.length > 0 && (
        <ByPolicy
          label="Statuses"
          head="Status"
          shown={shown}
          rows={statuses.map((status) => ({
            name: status,
            cell: (index) => {
              const state = node.policies[index]!.state;
              if (!state) return '-';
              const found = state.statuses.find((s) => s.status === status);
              return format.percent(found?.share ?? 0);
            },
          }))}
        />
      )}
    </>
  );
}

/** A table of named groups of changes, each row a name and its value. */
function Grouped({
  label,
  groups,
}: {
  label: string;
  groups: { title: ReactNode; rows: [string, ReactNode][] }[];
}) {
  return (
    <Table className="numbers" aria-label={label} horizontalSpacing="xs">
      <colgroup>
        <col className="first" />
        <col />
      </colgroup>
      {groups.map(({ title, rows }, i) => (
        <Table.Tbody key={i}>
          {title !== null && (
            <Table.Tr className="group">
              <Table.Th scope="rowgroup" colSpan={2}>
                {title}
              </Table.Th>
            </Table.Tr>
          )}
          {rows.map(([name, value]) => (
            <Table.Tr key={name}>
              <Table.Th scope="row">{name}</Table.Th>
              <Table.Td>{value}</Table.Td>
            </Table.Tr>
          ))}
        </Table.Tbody>
      ))}
    </Table>
  );
}

/** The rows of the changes in win and in `progress`. */
function changes(
  info: TreeInfo,
  win: Difference | null,
  progress: Difference | null,
): [string, ReactNode][] {
  const rows: [string, ReactNode][] = [];
  if (win) rows.push(['Win, points', <TwoLines text={format.difference(win, 100)} />]);
  if (progress) {
    rows.push([info.progress!, <TwoLines text={format.difference(progress, 1)} />]);
  }
  return rows;
}

/** Each policy after the first, less the first. */
function Gaps({ node, info }: { node: Opened; info: TreeInfo }) {
  const points = (found: Difference) => <TwoLines text={format.difference(found, 100)} />;
  return (
    <Grouped
      label="Gaps between policies"
      groups={node.gaps.map((gap) => {
        const rows: [string, ReactNode][] = [];
        if (gap.here) rows.push(['Getting here, points', points(gap.here)]);
        rows.push(...changes(info, gap.win, gap.progress));
        return { title: `${gap.policy} less ${gap.other}`, rows };
      })}
    />
  );
}

/** What the force of a forced node changes, for each policy with runs there. */
function WhatIf({ node, shown, info }: { node: Opened; shown: Shown[]; info: TreeInfo }) {
  return (
    <Grouped
      label="What the force changes"
      groups={shown.flatMap((one) => {
        const what = node.policies[one.index]!.what_if;
        if (!what) return [];
        const took = `${format.count(what.runs)} of ${format.count(what.stood)}`;
        const rows: [string, ReactNode][] = [['Could take it', took]];
        rows.push(...changes(info, what.win, what.progress));
        return [{ title: one.policy === null ? null : <Name one={one} />, rows }];
      })}
    />
  );
}

interface Props {
  info: TreeInfo;
  shown: Shown[];
  path: Path;
  /** `undefined` until it has been opened. */
  node: Opened | undefined;
  error: string | undefined;
  /** The line of the outline, which the start has none of. */
  line: Row | undefined;
  /** The pinned paths, as text. */
  pins: string[];
  onPin: (path: Path) => void;
  /** Of one of several pins shown side by side. */
  title?: string;
}

export function NodePanel({ info, shown, path, node, error, line, pins, onPin, title }: Props) {
  const text = pathText(path);
  const row = line?.type === 'line' ? line : null;
  const chances: Thing[] = [];
  if (row) {
    chances.push({
      name: 'This step',
      cell: (index) => {
        const step = row.child.policies[index]!.step;
        const parent = row.parent.policies[index]!.here.runs;
        return takes(step) ? <Counted chance={step} of={parent} /> : 'not taken';
      },
      exact: (index) => {
        const found = row.child.policies[index]!.exact;
        return found && format.exact(found.step);
      },
    });
  }
  chances.push({
    name: 'Getting here',
    cell: (index) => {
      const here = row?.child.policies[index]!.here ?? node?.policies[index]!.here;
      return here ? <Counted chance={here} of={info.runs} /> : '-';
    },
    exact: (index) => {
      const found = row ? row.child.policies[index]!.exact?.here : node?.policies[index]!.exact.here;
      return found === undefined ? undefined : format.exact(found);
    },
  });
  return (
    <aside
      className="node-panel"
      aria-label={title === undefined ? 'The line looked at' : `Pinned: ${title}`}
    >
      <h2>{title ?? (path.length === 0 ? 'The start' : 'The line looked at')}</h2>
      {path.length > 0 && (
        <div className="path">
          <Code block aria-label="Path">
            {text}
          </Code>
          <div className="path-actions">
            <CopyButton value={text}>
              {({ copied, copy }) => (
                <Button variant="default" size="compact-sm" onClick={copy}>
                  {copied ? 'Copied' : 'Copy the path'}
                </Button>
              )}
            </CopyButton>
            <Button variant="default" size="compact-sm" onClick={() => onPin(path)}>
              {pins.includes(text) ? 'Unpin' : 'Pin'}
            </Button>
          </div>
        </div>
      )}
      {error !== undefined && <p role="alert">{error}</p>}
      {!node && error === undefined && <Loader size="sm" aria-label="Opening" />}
      {node?.policies.some((p) => p.what_if) && (
        <Part title="What if">
          <p className="quiet">The same runs with this choice forced, less the runs without it.</p>
          <WhatIf node={node} shown={shown} info={info} />
        </Part>
      )}
      {node && <Basis node={node} shown={shown} />}
      {(node || row) && (
        <Part title="How likely">
          <ByPolicy label="How likely" head="Chance" shown={shown} rows={chances} />
        </Part>
      )}
      {node && (
        <>
          {node.gaps.length > 0 && (
            <Part title="Gaps">
              <Gaps node={node} info={info} />
            </Part>
          )}
          <Part title="What follows">{outcomes(shown, node, info.progress)}</Part>
          <Part title="State here">
            <State node={node} shown={shown} />
          </Part>
        </>
      )}
    </aside>
  );
}
