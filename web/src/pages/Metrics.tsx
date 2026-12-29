import { NativeSelect, Table, TextInput } from '@mantine/core';
import { useMemo, useState } from 'react';
import type { Report, Summary } from '../api/types.ts';
import { Compared } from '../components/Compared.tsx';
import { HistogramPanel } from '../components/Histogram.tsx';
import { ShareRow } from '../components/ShareRow.tsx';
import * as format from '../lib/format.ts';
import { ALL, groupParts, metricsNamed, outcomeParts, policyKey, summaries } from '../lib/model.ts';
import { histogram } from '../lib/scale.ts';

interface Props {
  report: Report;
  metric: string | null;
  part: string;
  onShow: (metric: string, part: string) => void;
}

export function Metrics({ report, metric, part, onShow }: Props) {
  const [search, setSearch] = useState('');
  const list = report.policies[0]!.metrics;
  if (list.length === 0) return <p>This project has no metrics.</p>;
  const chosen = list.find((m) => m.metric === metric) ?? list[0]!;
  const wanted = search.trim().toLowerCase();
  const found = list.filter((m) => `${m.metric} ${m.at}`.toLowerCase().includes(wanted));
  return (
    <div className="metrics">
      <nav className="metric-list" aria-label="Metrics">
        <TextInput
          aria-label="Search metrics"
          placeholder="Search"
          value={search}
          onChange={(event) => setSearch(event.currentTarget.value)}
        />
        <ul>
          {found.map((m) => (
            <li key={m.metric}>
              <button
                type="button"
                aria-current={m.metric === chosen.metric ? 'true' : undefined}
                onClick={() => onShow(m.metric, 'all')}
              >
                <span>{m.metric}</span>
                <span className="quiet">at {m.at}</span>
              </button>
            </li>
          ))}
        </ul>
        {found.length === 0 && <p className="quiet">None match.</p>}
      </nav>
      <NativeSelect
        className="metric-select"
        label="Metric"
        value={chosen.metric}
        data={list.map((m) => ({ value: m.metric, label: `${m.metric} (at ${m.at})` }))}
        onChange={(event) => onShow(event.currentTarget.value, 'all')}
      />
      <Metric report={report} name={chosen.metric} part={part} onShow={onShow} />
    </div>
  );
}

function Metric({
  report,
  name,
  part,
  onShow,
}: {
  report: Report;
  name: string;
  part: string;
  onShow: Props['onShow'];
}) {
  const data = useMemo(() => {
    const metrics = metricsNamed(report, name);
    const groups = groupParts(metrics);
    const outcomes = outcomeParts(metrics);
    return {
      metrics,
      groups,
      outcomes,
      parts: [ALL, ...groups, ...outcomes],
      summaries: metrics.map(summaries),
    };
  }, [report, name]);
  const metric = data.metrics.find((m) => m !== undefined)!;
  const boolean = metric.type === 'boolean';
  const chosen = data.parts.find((p) => p.key === part) ?? ALL;
  const names = report.policies.map((p) => p.policy);
  const shown = data.summaries.map((s) => s.get(chosen.key));
  const choose = (key: string) => onShow(name, key);
  const option = (p: { key: string; label: string }) => ({ value: p.key, label: p.label });

  return (
    <div className="metric">
      <h2>{name}</h2>
      <p className="quiet">
        Recorded at {metric.at}
        {boolean ? ', true or false' : ''}
      </p>
      <NativeSelect
        className="part-select"
        label="Recordings"
        value={chosen.key}
        onChange={(event) => choose(event.currentTarget.value)}
        data={[
          { value: ALL.key, label: ALL.label },
          ...(data.groups.length > 0 ? [{ group: 'Group', items: data.groups.map(option) }] : []),
          ...(data.outcomes.length > 0
            ? [{ group: 'Outcome', items: data.outcomes.map(option) }]
            : []),
        ]}
      />
      <Numbers report={report} shown={shown} boolean={boolean} />
      <Distribution names={names} shown={shown} boolean={boolean} />
      {data.parts.length > 1 && (
        <Compared
          key={name}
          names={names}
          summaries={data.summaries}
          parts={data.parts.slice(1)}
          boolean={boolean}
          chosen={chosen.key}
          onChoose={choose}
        />
      )}
    </div>
  );
}

function Numbers({
  report,
  shown,
  boolean,
}: {
  report: Report;
  shown: (Summary | undefined)[];
  boolean: boolean;
}) {
  const named = report.policies.some((p) => p.policy !== null);
  return (
    <Table.ScrollContainer minWidth={720}>
      <Table className="numbers" aria-label="Statistics">
        <Table.Thead>
          <Table.Tr>
            {named && <Table.Th>Policy</Table.Th>}
            {['count', 'mean', 'sd', 'min', '5%', '25%', '50%', '75%', '95%', 'max'].map((head) => (
              <Table.Th key={head}>{head}</Table.Th>
            ))}
          </Table.Tr>
        </Table.Thead>
        <Table.Tbody>
          {report.policies.map((policy, p) => {
            const s = shown[p];
            const q = s?.quantiles;
            const cells = [
              format.count(s?.count ?? 0),
              format.mean(s?.mean ?? null, s?.low ?? null, s?.high ?? null, boolean),
              format.number(s?.sd),
              format.number(s?.min),
              format.number(q?.['0.05']),
              format.number(q?.['0.25']),
              format.number(q?.['0.5']),
              format.number(q?.['0.75']),
              format.number(q?.['0.95']),
              format.number(s?.max),
            ];
            return (
              <Table.Tr key={policyKey(policy)}>
                {named && <Table.Th scope="row">{policy.policy}</Table.Th>}
                {cells.map((cell, i) => (
                  <Table.Td key={i}>{cell}</Table.Td>
                ))}
              </Table.Tr>
            );
          })}
        </Table.Tbody>
      </Table>
    </Table.ScrollContainer>
  );
}

function Distribution({
  names,
  shown,
  boolean,
}: {
  names: (string | null)[];
  shown: (Summary | undefined)[];
  boolean: boolean;
}) {
  const data = useMemo(() => (boolean ? null : histogram(shown)), [boolean, shown]);
  const recorded = shown.some((s) => s !== undefined && s.count > 0);
  return (
    <section aria-labelledby="distribution">
      <h3 id="distribution">{boolean ? 'Share true' : 'Distribution'}</h3>
      {!recorded ? (
        <p>Nothing was recorded here.</p>
      ) : boolean ? (
        <ul className="rows" aria-label="Share true">
          {shown.map((s, p) =>
            s && s.mean !== null ? (
              <ShareRow
                key={p}
                label={names[p]!}
                share={s.mean}
                low={s.low}
                high={s.high}
                about="True"
              />
            ) : (
              <li key={p} className="quiet">
                {names[p]}: not recorded
              </li>
            ),
          )}
        </ul>
      ) : data === null ? (
        <p>The values are too far apart to be drawn.</p>
      ) : (
        names.map((name, p) => (
          <figure key={p}>
            {name !== null && <figcaption>{name}</figcaption>}
            {shown[p] && shown[p].count > 0 && !data.binned && shown[p].values === null ? (
              <p className="quiet">The values are too far apart to be drawn.</p>
            ) : shown[p] && shown[p].count > 0 ? (
              <HistogramPanel
                data={data}
                index={p}
                name={name ?? ''}
                median={shown[p].quantiles['0.5']}
                mean={shown[p].mean}
              />
            ) : (
              <p className="quiet">Nothing was recorded here.</p>
            )}
          </figure>
        ))
      )}
    </section>
  );
}
