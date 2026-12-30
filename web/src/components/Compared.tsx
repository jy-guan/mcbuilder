import { Button, Table } from '@mantine/core';
import { useState } from 'react';
import type { Summary } from '../api/types.ts';
import * as format from '../lib/format.ts';
import type { Part } from '../lib/model.ts';
import { domain, linear, ticks } from '../lib/scale.ts';
import { ShareRow } from './ShareRow.tsx';
import { useTip } from './Tip.tsx';

/** How many parts are shown until all are asked for. */
export const SHOWN = 50;

interface Props {
  /** The names of the policies. A name is `null` for a project without policies. */
  names: (string | null)[];
  /** For each policy, the summaries of its parts by key. */
  summaries: Map<string, Summary>[];
  /** The groups and outcomes. */
  parts: Part[];
  boolean: boolean;
  chosen: string;
  onChoose: (key: string) => void;
}

function heading(part: Part): string {
  return part.kind === 'group'
    ? `group ${part.label}`
    : part.kind === 'outcome'
      ? `outcome ${part.label}`
      : part.label;
}

function numbers(s: Summary): string {
  const q = s.quantiles;
  return (
    `count ${format.count(s.count)}, mean ${format.number(s.mean)}\n` +
    `5% ${format.number(q['0.05'])}, 25% ${format.number(q['0.25'])}, ` +
    `median ${format.number(q['0.5'])}, 75% ${format.number(q['0.75'])}, ` +
    `95% ${format.number(q['0.95'])}`
  );
}

/** The parts of a metric side by side, for each policy. */
export function Compared({ names, summaries, parts, boolean, chosen, onChoose }: Props) {
  const [all, setAll] = useState(false);
  const [table, setTable] = useState(false);
  const tip = useTip();
  const shown = all ? parts : parts.slice(0, SHOWN);
  const rows: Part[] = [{ key: 'all', kind: 'all', label: 'All' }, ...shown];

  // One scale, over every part and not only those shown.
  const values = summaries.flatMap((found) =>
    [...found.values()].flatMap((s) =>
      [s.quantiles['0.05'], s.quantiles['0.95'], s.mean].filter((v) => v !== null),
    ),
  );
  const range = domain(values);
  const x = linear(range[0], range[1], 1, 99);
  const at = (value: number) => `${x(value)}%`;
  const axis = ticks(range[0], range[1], 5);

  return (
    <section aria-labelledby="compared">
      <h3 id="compared">Compared</h3>
      {!boolean && (
        <ul className="legend" aria-label="What the marks show">
          <li>
            <span className="key thin" aria-hidden="true" /> 5% to 95%
          </li>
          <li>
            <span className="key thick" aria-hidden="true" /> 25% to 75%
          </li>
          <li>
            <span className="key tick-mark" aria-hidden="true" /> median
          </li>
          <li>
            <span className="key dot" aria-hidden="true" /> mean
          </li>
        </ul>
      )}
      {names.map((name, p) => (
        <div key={p} className="compared-panel">
          {name !== null && <h4>{name}</h4>}
          <ul className="rows" aria-label={name ?? 'Parts'}>
            {rows.map((part) => {
              const s = summaries[p]!.get(part.key);
              const recorded = s !== undefined && s.count > 0;
              if (boolean && recorded && s.mean !== null) {
                return (
                  <ShareRow
                    key={part.key}
                    label={part.label}
                    share={s.mean}
                    low={s.low}
                    high={s.high}
                    about={heading(part)}
                    chosen={part.key === chosen}
                    onChoose={() => onChoose(part.key)}
                  />
                );
              }
              const text = `${heading(part)}: ${recorded ? numbers(s) : 'not recorded'}`;
              const q = s?.quantiles;
              return (
                <li key={part.key}>
                  <button
                    type="button"
                    className="range-row"
                    aria-label={text}
                    aria-pressed={part.key === chosen}
                    onClick={() => onChoose(part.key)}
                    {...tip(text)}
                  >
                    <span className="range-label">{part.label}</span>
                    {recorded && !boolean ? (
                      <svg className="range" width="100%" height="18" aria-hidden="true">
                        {q!['0.05'] !== null && q!['0.95'] !== null && (
                          <line className="thin" x1={at(q!['0.05'])} x2={at(q!['0.95'])} y1="9" y2="9" />
                        )}
                        {q!['0.25'] !== null && q!['0.75'] !== null && (
                          <line className="thick" x1={at(q!['0.25'])} x2={at(q!['0.75'])} y1="9" y2="9" />
                        )}
                        {q!['0.5'] !== null && (
                          <line className="median" x1={at(q!['0.5'])} x2={at(q!['0.5'])} y1="2" y2="16" />
                        )}
                        {s.mean !== null && <circle className="mean" cx={at(s.mean)} cy="9" r="4" />}
                      </svg>
                    ) : (
                      <span className="quiet">not recorded</span>
                    )}
                  </button>
                </li>
              );
            })}
          </ul>
          {!boolean && (
            <div className="range-axis" aria-hidden="true">
              <span />
              <span className="range-ticks">
                {axis.map((t) => (
                  <span
                    key={t}
                    style={{
                      left: at(t),
                      transform: `translateX(-${x(t) < 8 ? 0 : x(t) > 92 ? 100 : 50}%)`,
                    }}
                  >
                    {format.number(t)}
                  </span>
                ))}
              </span>
            </div>
          )}
        </div>
      ))}
      <div className="actions">
        {parts.length > SHOWN && (
          <Button variant="default" size="xs" onClick={() => setAll(!all)}>
            {all ? `Show ${SHOWN}` : `Show all ${format.count(parts.length)}`}
          </Button>
        )}
        <Button variant="default" size="xs" aria-expanded={table} onClick={() => setTable(!table)}>
          {table ? 'Hide table' : 'Show table'}
        </Button>
      </div>
      {table && (
        <Table.ScrollContainer minWidth={520}>
          <Table className="numbers" aria-label="Compared">
            <Table.Thead>
              <Table.Tr>
                <Table.Th>Part</Table.Th>
                {names.some((n) => n !== null) && <Table.Th>Policy</Table.Th>}
                {['count', 'mean', '5%', '25%', '50%', '75%', '95%'].map((head) => (
                  <Table.Th key={head}>{head}</Table.Th>
                ))}
              </Table.Tr>
            </Table.Thead>
            <Table.Tbody>
              {rows.flatMap((part) =>
                names.map((name, p) => {
                  const s = summaries[p]!.get(part.key);
                  const q = s?.quantiles;
                  return (
                    <Table.Tr key={`${part.key} ${p}`}>
                      <Table.Th scope="row">{part.label}</Table.Th>
                      {name !== null && <Table.Td>{name}</Table.Td>}
                      <Table.Td>{format.count(s?.count ?? 0)}</Table.Td>
                      <Table.Td>
                        {format.mean(s?.mean ?? null, s?.low ?? null, s?.high ?? null, boolean)}
                      </Table.Td>
                      <Table.Td>{format.number(q?.['0.05'])}</Table.Td>
                      <Table.Td>{format.number(q?.['0.25'])}</Table.Td>
                      <Table.Td>{format.number(q?.['0.5'])}</Table.Td>
                      <Table.Td>{format.number(q?.['0.75'])}</Table.Td>
                      <Table.Td>{format.number(q?.['0.95'])}</Table.Td>
                    </Table.Tr>
                  );
                }),
              )}
            </Table.Tbody>
          </Table>
        </Table.ScrollContainer>
      )}
    </section>
  );
}
