import type { Combo, CombosPolicy, CombosReport, Difference } from '../api/types.ts';
import { Plot, PlotAxis, plotRange } from '../components/Plot.tsx';
import { TwoLines } from '../components/TwoLines.tsx';
import * as format from '../lib/format.ts';

/** Shown for a project that has no `combos` block. */
export function NoCombos() {
  return (
    <>
      <p>
        This project has no <code>combos</code> block, so there are no pairs to try. Add one to{' '}
        <code>project.yaml</code>, naming the collection that receives the items:
      </p>
      <pre className="example">{'combos:\n  into: owned   # the collection that receives the items'}</pre>
    </>
  );
}

export function Combos({ report }: { report: CombosReport }) {
  const boolean = report.measure.type === 'boolean';
  const scale = boolean ? 100 : 1;
  // One scale for every policy.
  const range = plotRange(
    report.policies.flatMap((policy) => policy.pairs.map((pair) => pair.combo)),
    scale,
  );
  const given = report.at === null ? 'when a run begins' : `before ${report.at}`;
  return (
    <>
      <h2>Pairs of items by {report.measure.measure}</h2>
      <p className="quiet">
        {format.count(report.items.length)} items tried, {format.count(report.tried)} pairs, given
        into {report.into} {given}.{' '}
        {report.screen > 0
          ? `All were tried with ${format.count(report.screen)} runs, and ${kept(report.top)} ` +
            `measured again.`
          : 'Every pair was measured, without screening.'}
      </p>
      <p className="quiet">
        Combo is both − A − B + neither{boolean ? ', in points' : ''}: what the pair adds beyond the
        sum of what each adds alone, A being the first item of the pair. It is 0 if they do nothing
        for each other, and below 0 if they get in each other&apos;s way. Its 95% intervals hold for
        all of a policy&apos;s pairs at once.
      </p>
      <p className="quiet">
        A alone, B alone and both are what each adds to a run with neither. Held is the share of
        normal runs, with nothing given, that held both at once.
        {report.screen > 0 &&
          ' What screening could miss is the smallest combo above 0, and the smallest below 0, ' +
            'that it would have kept with a chance of about 90%: weaker ones may be missing.'}
      </p>
      <p className="quiet">
        A combo is on the scale of the measure: if each item alone nearly always wins, both cannot
        win twice as often, so a strong pair comes out below 0 though nothing is wrong between them.
        The same happens to a metric with a highest value. The columns for each alone and for both
        show it. The results depend on the policy: one that never makes use of a pair shows no
        combo.
      </p>
      {report.policies.map((policy) => (
        <section key={policy.policy ?? ''}>
          {policy.policy !== null && <h3>{policy.policy}</h3>}
          <p className="quiet">{summary(report, policy)}</p>
          {policy.pairs.length > 0 && <Pairs report={report} policy={policy} range={range} />}
        </section>
      ))}
    </>
  );
}

/** The pairs that the screen keeps: half from each end, the highest first. */
function kept(top: number): string {
  if (top === 1) return 'the highest';
  return `the ${format.count(Math.ceil(top / 2))} highest and ${format.count(Math.floor(top / 2))} lowest`;
}

/** What a policy did without items, and what may be missing from its pairs. */
function summary(report: CombosReport, policy: CombosPolicy): string {
  const { measure, type } = report.measure;
  const boolean = type === 'boolean';
  const { normal, granted, could_miss: miss } = policy;
  let text = normal
    ? `Normal ${measure} ${format.mean(normal.mean, normal.low, normal.high, boolean)}`
    : 'No run got the items';
  if (granted > 0 && granted < report.runs) text += `. ${format.count(granted)} runs got the items`;
  text += '.';
  if (miss !== null) {
    const scale = boolean ? 100 : 1;
    text += ` Screening could miss combos up to ${format.signed(miss.above * scale)}`;
    if (miss.below !== null) text += `, and down to ${format.signed(miss.below * scale)}`;
    if (boolean) text += ' points';
    text += '.';
  }
  return text;
}

const HEADS = ['pair', 'combo'];
const AFTER = ['A alone', 'B alone', 'both', 'held'];

function Pairs({
  report,
  policy,
  range,
}: {
  report: CombosReport;
  policy: CombosPolicy;
  range: [number, number];
}) {
  const scale = report.measure.type === 'boolean' ? 100 : 1;
  const point = (found: Difference | undefined | null) =>
    found ? format.signed(found.difference * scale) : '-';
  const cells = (pair: Combo) => [
    point(pair.alone?.[0]),
    point(pair.alone?.[1]),
    point(pair.both),
    format.percent(pair.held.share),
  ];
  const label = policy.policy === null ? 'Pairs' : `Pairs, ${policy.policy}`;
  return (
    <div className="cards combos">
      <table className="numbers" aria-label={label}>
        <thead>
          <tr>
            {HEADS.map((head) => (
              <th key={head}>{head}</th>
            ))}
            <th>
              <PlotAxis range={range} />
            </th>
            {AFTER.map((head) => (
              <th key={head}>{head}</th>
            ))}
          </tr>
        </thead>
        <tbody>
          {policy.pairs.map((pair) => {
            const name = pair.items.join(' + ');
            const combo = pair.combo ? format.difference(pair.combo, scale) : '-';
            const about =
              `${name}${policy.policy === null ? '' : `, ${policy.policy}`}: ` +
              (pair.combo ? `combo ${combo} by ${report.measure.measure}` : 'no run got the items');
            return (
              <tr key={name}>
                <th scope="row">{name}</th>
                <td data-label="combo">
                  <TwoLines text={combo} />
                </td>
                <td className="plot">
                  <Plot difference={pair.combo} scale={scale} range={range} about={about} />
                </td>
                {cells(pair).map((text, i) => (
                  <td key={AFTER[i]} data-label={AFTER[i]}>
                    {text}
                  </td>
                ))}
              </tr>
            );
          })}
        </tbody>
      </table>
    </div>
  );
}
