import { Table } from '@mantine/core';
import type { PolicyReport, Report } from '../api/types.ts';
import { ShareRow } from '../components/ShareRow.tsx';
import { Signals } from '../components/Signals.tsx';
import * as format from '../lib/format.ts';
import { policyKey } from '../lib/model.ts';

function quantiles(first: PolicyReport['first'][number], campaign: number): string {
  const q = first.quantiles;
  const runs = (value: number | null) =>
    value === null ? `more than ${format.count(campaign)}` : format.count(value);
  return (
    `Runs needed by the quickest 5% of players: ${runs(q['0.05'])} · 25%: ${runs(q['0.25'])} · ` +
    `50%: ${runs(q['0.5'])} · 75%: ${runs(q['0.75'])} · 95%: ${runs(q['0.95'])}`
  );
}

export function Overview({ report }: { report: Report }) {
  const policies = report.policies;
  const first = policies[0]!;
  return (
    <>
      <section aria-labelledby="outcomes">
        <h2 id="outcomes">Outcomes</h2>
        {first.outcomes.map((outcome, i) => {
          const name = format.outcomeName(outcome.outcome);
          return (
            <div key={i} className="outcome">
              <h3>{name}</h3>
              <ul className="rows" aria-label={name}>
                {policies.map((policy) => {
                  const o = policy.outcomes[i]!;
                  return (
                    <ShareRow
                      key={policyKey(policy)}
                      label={policy.policy}
                      share={o.share}
                      low={o.low}
                      high={o.high}
                      about={name}
                    />
                  );
                })}
              </ul>
            </div>
          );
        })}
      </section>
      {report.campaign > 1 && (
        <section aria-labelledby="firsts">
          <h2 id="firsts">Runs until the first</h2>
          <p className="quiet">
            The share of players who saw each outcome within {format.count(report.campaign)} runs.
          </p>
          {first.first.map((seen, i) => {
            const name = format.outcomeName(seen.outcome);
            return (
              <div key={i} className="outcome">
                <h3>Runs until the first {name}</h3>
                <ul className="rows" aria-label={`Runs until the first ${name}`}>
                  {policies.map((policy) => {
                    const f = policy.first[i]!;
                    return (
                      <ShareRow
                        key={policyKey(policy)}
                        label={policy.policy}
                        share={f.reached}
                        low={f.low}
                        high={f.high}
                        about={`Players who saw ${name}`}
                        note={<div className="note">{quantiles(f, report.campaign)}</div>}
                      />
                    );
                  })}
                </ul>
              </div>
            );
          })}
        </section>
      )}
      <Signals report={report} />
      <section aria-labelledby="ends">
        <h2 id="ends">End nodes</h2>
        <Table.ScrollContainer minWidth={260 + 170 * policies.length}>
          <Table className="numbers" aria-labelledby="ends">
            <Table.Thead>
              <Table.Tr>
                <Table.Th>Node</Table.Th>
                <Table.Th>Outcome</Table.Th>
                {policies.map((policy) => (
                  <Table.Th key={policyKey(policy)}>{policy.policy ?? 'Share'}</Table.Th>
                ))}
              </Table.Tr>
            </Table.Thead>
            <Table.Tbody>
              {first.ends.map((end, i) => {
                const never = policies.every((p) => p.ends[i]!.runs === 0);
                return (
                  <Table.Tr key={i} className={never ? 'never' : undefined}>
                    <Table.Th scope="row">{end.node}</Table.Th>
                    <Table.Td>{format.outcomeName(end.outcome)}</Table.Td>
                    {policies.map((policy) => {
                      const e = policy.ends[i]!;
                      return (
                        <Table.Td key={policyKey(policy)}>
                          {format.share(e.share, e.low, e.high)}
                        </Table.Td>
                      );
                    })}
                  </Table.Tr>
                );
              })}
            </Table.Tbody>
          </Table>
        </Table.ScrollContainer>
      </section>
    </>
  );
}
