// The outline of a tree: one line for each chain of steps, opened like the
// folders of a file explorer.

import { Loader } from '@mantine/core';
import { useRef, useState, type CSSProperties, type KeyboardEvent, type MouseEvent } from 'react';
import type { Chance, Opened, TreeStep } from '../api/types.ts';
import * as format from '../lib/format.ts';
import {
  close,
  described,
  LISTED,
  pathText,
  possible,
  stepText,
  takes,
  tooltip,
  type Path,
  type Row,
  type Unfolding,
} from '../lib/tree.ts';
import { useTip } from './Tip.tsx';

/** A row that can be focused. */
type Item = Exclude<Row, { type: 'waiting' }>;

/** A policy as it is drawn. */
export interface Shown {
  policy: string | null;
  /** Its place in the report. */
  index: number;
  /** Its colour, from 1 to 8. */
  slot: number | null;
}

/** The style that gives a mark its policy's colour. */
export const coloured = (slot: number | null) =>
  ({ '--series': slot === null ? 'var(--quiet)' : `var(--series-${slot})` }) as CSSProperties;

export function Swatch({ slot }: { slot: number | null }) {
  return <span className="swatch" style={coloured(slot)} aria-hidden="true" />;
}

export function Legend({ shown }: { shown: Shown[] }) {
  if (shown.every((one) => one.policy === null)) return null;
  return (
    <ul className="legend" aria-label="Policies">
      {shown.map((one) => (
        <li key={one.index}>
          <Swatch slot={one.slot} /> {one.policy}
        </li>
      ))}
    </ul>
  );
}

/** One policy's share: a bar, the share and what else is said of it. */
function Cell({
  one,
  share,
  note,
  exact,
  tip: text,
}: {
  one: Shown;
  /** `null` where the policy has no run. */
  share: number | null;
  note?: string;
  /** The exact chance of the step, where there is one. */
  exact?: number;
  tip: string;
}) {
  const tip = useTip();
  return (
    <span className="node-cell" style={coloured(one.slot)} {...tip(text)}>
      {share === null ? (
        <>
          <span className="quiet">not taken</span>
          {exact !== undefined && <span className="node-exact">= {format.exact(exact)}</span>}
        </>
      ) : (
        <>
          <span className="node-share">
            <span className="node-track">
              <span className="node-bar" style={{ width: `${share * 100}%` }} />
              {exact !== undefined && (
                <span className="node-tick" style={{ left: `${exact * 100}%` }} />
              )}
            </span>
            {format.percent(share)}
          </span>
          {note !== undefined && <span className="node-note">{note}</span>}
        </>
      )}
    </span>
  );
}

function Step({ step }: { step: TreeStep }) {
  const at = step.node.indexOf('.') + 1;
  return (
    <span className="step">
      {step.forced && <span className="quiet">force </span>}
      <span className="quiet">{step.node.slice(0, at)}</span>
      {step.node.slice(at)}: {step.way}
    </span>
  );
}

function Steps({ steps }: { steps: TreeStep[] }) {
  return steps.map((step, i) => (
    <span key={i}>
      {i > 0 && <span className="quiet"> › </span>}
      <Step step={step} />
    </span>
  ));
}

interface Props {
  root: Opened;
  runs: number;
  shown: Shown[];
  rows: Row[];
  view: Unfolding;
  /** The key of the line that holds the viewed path. */
  selected: string | undefined;
  /** The pinned paths, as text. */
  pins: string[];
  onPin: (path: Path) => void;
  onChange: (view: Unfolding) => void;
  onUnfold: (graph: string) => void;
}

export function Outline(props: Props) {
  const { root, runs, shown, rows, view, selected, pins, onPin, onChange, onUnfold } = props;
  const [focused, setFocused] = useState('');
  const list = useRef<HTMLDivElement>(null);
  const items = rows.filter((row): row is Item => row.type !== 'waiting');
  // The one that the Tab key goes to.
  const current = items.some((row) => row.key === focused) ? focused : '';

  const expanded = (row: Item): boolean | undefined => {
    if (row.type === 'line') return row.child.leaf ? undefined : row.open;
    if (row.type === 'untaken') return row.open;
    return row.type === 'others' ? row.expanded : undefined;
  };

  const toggle = (row: Item) => {
    if ((row.type === 'line' && !row.child.leaf) || row.type === 'untaken') {
      if (row.open) return onChange(close(view, row.path));
      onChange({ ...view, open: new Map(view.open).set(row.key, row.path) });
    } else if (row.type === 'others') {
      const others = new Map(view.others);
      if (row.expanded) others.delete(row.of);
      else others.set(row.of, LISTED);
      onChange({ ...view, others });
    }
  };

  const choose = (row: Item) => {
    if (row.type === 'start') onChange({ ...view, selected: [], exact: false });
    else if (row.type === 'line') onChange({ ...view, selected: row.path, exact: false });
    else if (row.type === 'untaken') {
      // The forced node is opened too, to show what follows it.
      const open = new Map(view.open).set(row.key, row.path);
      onChange({ ...view, open, selected: row.path, exact: false });
    }
    else if (row.type === 'others') toggle(row);
    else if (row.type === 'more') {
      const listed = view.others.get(row.of) ?? 0;
      onChange({ ...view, others: new Map(view.others).set(row.of, listed + 1000) });
    }
  };

  const focus = (row: Item | undefined) => {
    if (!row) return;
    setFocused(row.key);
    const all = list.current?.querySelectorAll<HTMLElement>('[role="treeitem"]');
    all?.[items.indexOf(row)]?.focus();
  };

  const key = (event: KeyboardEvent, row: Item) => {
    // The buttons in a line have keys of their own.
    if (event.target !== event.currentTarget) return;
    const at = items.indexOf(row);
    const open = expanded(row);
    switch (event.key) {
      case 'ArrowDown':
        focus(items[at + 1]);
        break;
      case 'ArrowUp':
        focus(items[at - 1]);
        break;
      case 'ArrowRight':
        if (open === false) toggle(row);
        else if (open && (items[at + 1]?.level ?? 0) > row.level) focus(items[at + 1]);
        break;
      case 'ArrowLeft':
        if (open) toggle(row);
        else focus(items.slice(0, at).findLast((other) => other.level < row.level));
        break;
      case 'Home':
        focus(items[0]);
        break;
      case 'End':
        focus(items.at(-1));
        break;
      case 'Enter':
      case ' ':
        choose(row);
        break;
      default:
        return;
    }
    event.preventDefault();
  };

  /** A click on a button in a line does not choose the line. */
  const only = (act: () => void) => (event: MouseEvent) => {
    event.stopPropagation();
    act();
  };

  const item = (row: Item, label: string) => ({
    role: 'treeitem',
    'aria-level': row.level,
    'aria-expanded': expanded(row),
    'aria-selected':
      (row.type === 'start' || row.type === 'line' || row.type === 'untaken') && row.key === selected,
    'aria-label': label,
    tabIndex: row.key === current ? 0 : -1,
    style: { '--level': row.level - 1 } as CSSProperties,
    onFocus: () => setFocused(row.key),
    onClick: () => choose(row),
    onKeyDown: (event: KeyboardEvent) => key(event, row),
  });

  const chevron = (row: Item) => {
    const open = expanded(row);
    if (open === undefined) return <span className="chevron" />;
    return (
      <button
        type="button"
        className="chevron"
        tabIndex={-1}
        aria-label={open ? 'Close' : 'Open'}
        onClick={only(() => toggle(row))}
      >
        {open ? '▾' : '▸'}
      </button>
    );
  };

  const pinButton = (row: { key: string; path: Path }, tab: number) => (
    <button
      type="button"
      className={pins.includes(row.key) ? 'small pin pinned' : 'small pin'}
      tabIndex={tab}
      aria-label={pins.includes(row.key) ? 'Unpin' : 'Pin'}
      onClick={only(() => onPin(row.path))}
    >
      {pins.includes(row.key) ? 'pinned' : 'pin'}
    </button>
  );

  return (
    <div
      className="outline"
      role="tree"
      aria-label="Paths"
      ref={list}
      style={{ '--policies': shown.length } as CSSProperties}
    >
      {rows.map((row) => {
        if (row.type === 'start') {
          const chain = root.chain;
          const label = chain.length === 0 ? 'Start' : `Every run first takes ${pathText(chain)}`;
          return (
            <div key={row.key} className="node-row start" {...item(row, label)}>
              <span className="node-label quiet">
                {chain.length === 0 ? (
                  'Start'
                ) : (
                  <>
                    Every run first takes: <Steps steps={chain} />
                  </>
                )}
              </span>
            </div>
          );
        }
        if (row.type === 'waiting') {
          return (
            <div key={row.key} className="node-row" style={{ '--level': row.level - 1 } as CSSProperties}>
              <span className="node-label quiet">
                {row.error ?? <Loader size="xs" aria-label="Opening" />}
              </span>
            </div>
          );
        }
        if (row.type === 'more') {
          const label = `Show more of the ${format.count(row.hidden)} left`;
          return (
            <div key={row.key} className="node-row" {...item(row, label)}>
              <span className="node-label quiet">
                <span className="chevron" />
                {label}
              </span>
            </div>
          );
        }
        if (row.type === 'others') {
          const others = row.parent.others;
          const noun = others.children === 1 ? 'other' : 'others';
          const label = `${format.count(others.children)} ${noun}`;
          const each = shown.map((one) => {
            const share = others.policies[one.index]!.share;
            const about = one.policy === null ? '' : `${one.policy}: `;
            const exact = others.policies[one.index]!.exact;
            const text = share === null ? 'none' : format.percent(share);
            const also = exact === undefined ? '' : `, exact ${format.exact(exact)}`;
            return { one, share, exact, text: `${about}${text}${also}` };
          });
          return (
            <div
              key={row.key}
              className="node-row"
              {...item(row, [label, ...each.map((o) => o.text)].join(', '))}
            >
              <span className="node-label">
                {chevron(row)}
                {label}
              </span>
              <span className="node-cells">
                {each.map(({ one, share, exact, text }) => (
                  <Cell key={one.index} one={one} share={share} exact={exact} tip={text} />
                ))}
              </span>
            </div>
          );
        }
        if (row.type === 'untaken') {
          const could = (index: number) => {
            const runs = row.line.policies[index]!;
            return runs > 0 ? `could ${format.count(runs)}` : '-';
          };
          const label = [
            `${pathText(row.steps)}, what if`,
            ...shown.map((one) => {
              const about = one.policy === null ? '' : `${one.policy}: `;
              return `${about}${could(one.index)}`;
            }),
          ].join('; ');
          return (
            <div key={row.key} className="node-row untaken" {...item(row, label)}>
              <span className="node-label quiet">
                {chevron(row)}
                <span className="chain">
                  <Steps steps={row.steps} />
                  <span className="what-if">what if</span>
                  {pinButton(row, row.key === current ? 0 : -1)}
                </span>
              </span>
              <span className="node-cells">
                {shown.map((one) => (
                  <span key={one.index} className="node-cell quiet">
                    {could(one.index)}
                  </span>
                ))}
              </span>
            </div>
          );
        }
        const chain = row.child.chain;
        const cells = shown.map((one) => {
          const numbers = row.child.policies[one.index]!;
          const parent = row.parent.policies[one.index]!.here.runs;
          return { one, parent, ...numbers };
        });
        const label = [
          pathText(chain),
          ...cells.map((c) => described(c.one.policy, c.step, c.here, c.parent, c.exact)),
        ].join('; ');
        const whole = view.chains.has(row.key) || chain.length <= 3;
        const graphs = [...new Set(chain.flatMap((step) => step.graph ?? []))];
        const tab = row.key === current ? 0 : -1;
        return (
          <div key={row.key} className="node-row" {...item(row, label)}>
            <span className="node-label">
              {chevron(row)}
              <span className="chain">
                {whole ? (
                  <Steps steps={chain} />
                ) : (
                  <>
                    <Step step={chain[0]!} />
                    <span className="quiet"> › </span>
                    <button
                      type="button"
                      className="small"
                      tabIndex={tab}
                      title={chain.slice(1, -1).map(stepText).join('\n')}
                      onClick={only(() =>
                        onChange({ ...view, chains: new Set(view.chains).add(row.key) }),
                      )}
                    >
                      … {chain.length - 2} more
                    </button>
                    <span className="quiet"> › </span>
                    <Step step={chain.at(-1)!} />
                  </>
                )}
                {graphs.map((graph) => (
                  <button
                    key={graph}
                    type="button"
                    className="small unfold"
                    tabIndex={tab}
                    aria-label={`Unfold ${graph}`}
                    onClick={only(() => onUnfold(graph))}
                  >
                    unfold{graphs.length > 1 ? ` ${graph}` : ''}
                  </button>
                ))}
                {pinButton(row, tab)}
              </span>
            </span>
            <span className="node-cells">
              {cells.map(({ one, step, here, parent, exact }) => (
                <Cell
                  key={one.index}
                  one={one}
                  share={takes(step) ? step.share : null}
                  note={ofAll(here)}
                  exact={takes(step) ? exact?.step : possible(exact) ? exact.step : undefined}
                  tip={tooltip(one.policy, step, here, parent, runs, exact)}
                />
              ))}
            </span>
          </div>
        );
      })}
    </div>
  );
}

const ofAll = (here: Chance) => `${format.percent(here.share)} of all`;
