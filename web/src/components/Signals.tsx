import { Button, Table } from '@mantine/core';
import { useState, type ReactNode } from 'react';
import type { Difference, PolicyReport, Report, Signals as Names, WallRow } from '../api/types.ts';
import * as format from '../lib/format.ts';
import { formatHash, parseHash } from '../lib/hash.ts';
import { groupParts, metricsNamed, policyKey, summaries } from '../lib/model.ts';
import { Distributions } from './Histogram.tsx';
import { ShareRow } from './ShareRow.tsx';
import { SHOWN } from './Compared.tsx';
import { useTip } from './Tip.tsx';

const QUANTILES = ['0.05', '0.25', '0.5', '0.75', '0.95'] as const;

/** The fields of `signals` that are left out, of those a part needs. */
function missing(names: Names, fields: (keyof Names)[]): string | null {
  const left = fields.filter((field) => names[field] === null).map((field) => `\`${field}\``);
  if (left.length === 0) return null;
  return `To see this, add ${left.join(' and ')} to \`signals\` in game.yaml.`;
}

/** Text with the names in backticks written as code. */
function Text({ children }: { children: string }) {
  return children.split('`').map((part, i) => (i % 2 ? <code key={i}>{part}</code> : part));
}

/** One question, with how to read the answer. */
function Part({
  id,
  question,
  how,
  lack,
  children,
}: {
  id: string;
  question: string;
  how: string;
  /** Why there is no answer. */
  lack: string | null;
  children?: ReactNode;
}) {
  return (
    <section aria-labelledby={id} className="signal">
      <h3 id={id}>{question}</h3>
      <p className="quiet">
        <Text>{lack ?? how}</Text>
      </p>
      {lack === null && children}
    </section>
  );
}

/** What says whether the game is enticing. */
export function Signals({ report }: { report: Report }) {
  const names = report.signals;
  return (
    <section aria-labelledby="signals">
      <h2 id="signals">Signals</h2>
      {names === null ? (
        <p className="quiet">
          <Text>
            Signals say how close losses are, where runs end, how long the wait between wins is, how
            much the policy matters and how strong the player is at each level. To see them, add a
            `signals` block to game.yaml with `win`, `progress`, `margin`, `near` and `power`.
          </Text>
        </p>
      ) : (
        <>
          <Losses report={report} names={names} />
          <Wall report={report} names={names} />
          <Waits report={report} names={names} />
          <Gaps report={report} names={names} />
          <Power report={report} names={names} />
        </>
      )}
    </section>
  );
}

interface Props {
  report: Report;
  names: Names;
}

function Losses({ report, names }: Props) {
  const lack = missing(names, ['win', 'margin']);
  const policies = report.policies;
  const losses = policies.map((policy) => policy.signals?.losses ?? null);
  const lost = losses.some((l) => l !== null && l.margin.count > 0);
  const how =
    `A run is lost if it does not end with ${names.win}. The further ${names.margin} is below 0, ` +
    `the worse the loss` +
    (names.near === null
      ? '.'
      : `; ${format.number(0 - names.near)} or more is a near miss.`);
  return (
    <Part id="losses" question="How close are the losses?" how={how} lack={lack}>
      {!lost ? (
        <p>No run was lost.</p>
      ) : (
        <>
          {names.near === null ? (
            <p className="quiet">
              <Text>To see the share of near misses, add `near` to `signals` in game.yaml.</Text>
            </p>
          ) : (
            <ul className="rows" aria-label="Near misses">
              {policies.map((policy, p) => {
                const near = losses[p]?.near;
                return near ? (
                  <ShareRow
                    key={policyKey(policy)}
                    label={policy.policy}
                    share={near.share}
                    low={near.low}
                    high={near.high}
                    about="Losses that were near misses"
                  />
                ) : (
                  <li key={policyKey(policy)} className="quiet">
                    {policy.policy}: no run was lost
                  </li>
                );
              })}
            </ul>
          )}
          <Distributions
            names={policies.map((p) => p.policy)}
            shown={losses.map((l) => l?.margin)}
          />
        </>
      )}
    </Part>
  );
}

function WallItem({
  row,
  about,
}: {
  row: WallRow;
  /** What the value is, and of which policy. */
  about: string;
}) {
  const tip = useTip();
  const value = format.number(row.value);
  const counts = `${format.count(row.reached)} reached it, ${format.count(row.stopped)} stopped there and lost`;
  if (row.share !== null) {
    return (
      <ShareRow
        label={value}
        share={row.share}
        low={row.low}
        high={row.high}
        about={about}
        detail={counts}
      />
    );
  }
  const described = `${about}, ${value}: none reached it`;
  return (
    <li>
      <div className="share-row" tabIndex={0} role="group" aria-label={described} {...tip(described)}>
        <span className="share-label">{value}</span>
        <span className="share-track" aria-hidden="true" />
        <span className="share-text">-</span>
      </div>
    </li>
  );
}

function Wall({ report, names }: Props) {
  const lack = missing(names, ['win', 'progress']);
  const how = `Of the runs that reached each value of ${names.progress}, the share that ended there without winning.`;
  return (
    <Part id="wall" question="Where do runs end?" how={how} lack={lack}>
      {report.policies[0]!.signals?.wall ? (
        <div className="wall">
          {report.policies.map((policy) => (
            <div key={policyKey(policy)}>
              {policy.policy !== null && <h4>{policy.policy}</h4>}
              <ul className="rows" aria-label={policy.policy ?? 'Where runs end'}>
                {policy.signals!.wall!.map((row) => (
                  <WallItem
                    key={row.value}
                    row={row}
                    about={`Lost at ${names.progress}${policy.policy === null ? '' : `, ${policy.policy}`}`}
                  />
                ))}
              </ul>
            </div>
          ))}
        </div>
      ) : (
        <p>
          There are over 50 values of {names.progress}, so this is not shown: use a coarser metric,
          such as <code>floor({names.progress} / 100)</code>.
        </p>
      )}
    </Part>
  );
}

function Waits({ report, names }: Props) {
  const lack =
    missing(names, ['win']) ??
    (report.campaign > 1 ? null : 'Set runs per player above 1 to see this.');
  const how =
    'Runs from one win to the same player’s next: a quarter of the waits are no longer than the ' +
    '25% figure. Waits cut off by the end of a campaign count for as long as they lasted.';
  return (
    <Part id="waits" question="How long until the next win?" how={how} lack={lack}>
      <Numbers
        label="Runs from one win to the next"
        head={['5%', '25%', '50%', '75%', '95%']}
        named={report.policies.some((p) => p.policy !== null)}
        rows={report.policies.map((policy) => {
          const waits = policy.signals?.waits;
          return {
            key: policyKey(policy),
            name: policy.policy,
            cells: QUANTILES.map((q) => {
              if (!waits || waits.count === 0) return '-';
              const runs = waits.quantiles[q];
              return runs === null
                ? `more than ${format.count(waits.longest)}`
                : format.count(runs);
            }),
          };
        })}
      />
    </Part>
  );
}

function signed(value: number): string {
  return `${value > 0 ? '+' : ''}${format.number(value)}`;
}

function difference({ difference, low, high }: Difference, scale: number): string {
  const value = signed(difference * scale);
  if (low === null || high === null) return value;
  return `${value} (${signed(low * scale)} to ${signed(high * scale)})`;
}

function Gaps({ report, names }: Props) {
  const lack =
    names.win === null && names.progress === null
      ? 'To see this, add `win` or `progress` to `signals` in game.yaml.'
      : report.gaps.length === 0
        ? 'This needs two policies.'
        : null;
  const columns = [
    ...(names.win === null ? [] : ['Win rate, points']),
    ...(names.progress === null ? [] : [`Mean ${names.progress}`]),
  ];
  return (
    <Part
      id="gaps"
      question="How much does the player matter?"
      how="The first policy less the second, with the same random numbers for both, and 95% intervals."
      lack={lack}
    >
      <Numbers
        label="Gaps between policies"
        head={columns}
        first="Policies"
        named
        rows={report.gaps.map((gap) => ({
          key: `${gap.policy} ${gap.other}`,
          name: `${gap.policy} - ${gap.other}`,
          cells: [
            ...(gap.win ? [difference(gap.win, 100)] : []),
            ...(gap.progress ? [difference(gap.progress, 1)] : []),
          ],
        }))}
      />
    </Part>
  );
}

function Power({ report, names }: Props) {
  const lack = missing(names, ['power']);
  const [all, setAll] = useState(false);
  const metrics = names.power === null ? [] : metricsNamed(report, names.power);
  const metric = metrics.find((m) => m !== undefined);
  const levels = groupParts(metrics);
  const shown = all ? levels : levels.slice(0, SHOWN);
  const found = metrics.map(summaries);
  const view = { ...parseHash(window.location.hash), metric: names.power, part: 'all' };
  return (
    <Part
      id="power"
      question="How strong is the player at each level?"
      how={`The mean of ${names.power} at each level, with its 95% interval.`}
      lack={lack}
    >
      <Numbers
        label="Power by level"
        first="Level"
        head={report.policies.map((p) => p.policy ?? 'Mean')}
        named
        rows={shown.map((level) => ({
          key: level.key,
          name: level.label,
          cells: found.map((parts) => {
            const s = parts.get(level.key);
            return format.mean(
              s?.mean ?? null,
              s?.low ?? null,
              s?.high ?? null,
              metric?.type === 'boolean',
            );
          }),
        }))}
      />
      {levels.length > SHOWN && (
        <div className="actions">
          <Button variant="default" size="xs" onClick={() => setAll(!all)}>
            {all ? `Show ${SHOWN}` : `Show all ${format.count(levels.length)}`}
          </Button>
        </div>
      )}
      <p>
        <a href={formatHash({ ...view, page: 'metrics' })}>See {names.power} under Metrics</a>
      </p>
    </Part>
  );
}

/** A table with a row for each name. */
function Numbers({
  label,
  first = 'Policy',
  head,
  rows,
  named,
}: {
  label: string;
  first?: string;
  head: string[];
  rows: { key: string; name: PolicyReport['policy']; cells: string[] }[];
  /** Whether the rows have names to show. */
  named: boolean;
}) {
  return (
    <Table.ScrollContainer minWidth={120 + 130 * head.length}>
      <Table className="numbers" aria-label={label}>
        <Table.Thead>
          <Table.Tr>
            {named && <Table.Th>{first}</Table.Th>}
            {head.map((column) => (
              <Table.Th key={column}>{column}</Table.Th>
            ))}
          </Table.Tr>
        </Table.Thead>
        <Table.Tbody>
          {rows.map((row) => (
            <Table.Tr key={row.key}>
              {named && <Table.Th scope="row">{row.name}</Table.Th>}
              {row.cells.map((cell, i) => (
                <Table.Td key={i}>{cell}</Table.Td>
              ))}
            </Table.Tr>
          ))}
        </Table.Tbody>
      </Table>
    </Table.ScrollContainer>
  );
}
