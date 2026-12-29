import { NativeSelect, SegmentedControl, Table } from '@mantine/core';
import { useState } from 'react';
import type {
  ChoiceReport,
  Measure,
  OptionsReport,
  Report,
  TestedChoice,
  TestedOption,
} from '../api/types.ts';
import { useTip } from '../components/Tip.tsx';
import * as format from '../lib/format.ts';
import { domain, linear, ticks } from '../lib/scale.ts';
import type { View } from '../lib/hash.ts';

interface Props {
  /** `null` before any test. */
  options: OptionsReport | null;
  /** Whose counts are shown before any test. */
  run: Report | null;
  node: string | null;
  measure: string | null;
  onShow: (change: Pick<Partial<View>, 'node' | 'measure'>) => void;
}

type Order = 'file' | 'difference';

/** Passing has no name. */
const optionName = (option: string | null) => option ?? '(pass)';

/** A share of a whole, which may be nothing. */
const of = (part: number, whole: number) => format.percent(part / whole);

/** `win` and `progress` first, then the other measures, each with its place. */
function ordered(report: OptionsReport): { measure: Measure; index: number }[] {
  const rank = (measure: Measure) =>
    measure.of === 'outcome' ? 0 : measure.measure === report.progress ? 1 : 2;
  return report.measures
    .map((measure, index) => ({ measure, index }))
    .sort((a, b) => rank(a.measure) - rank(b.measure));
}

export function Choices({ options, run, node, measure, onShow }: Props) {
  const nodes = (options ?? run)!.policies[0]!.choices.map((choice) => choice.node);
  if (nodes.length === 0) {
    return <p>This project has no choice nodes, so there is nothing to choose between.</p>;
  }
  const chosen = node !== null && nodes.includes(node) ? node : nodes[0]!;
  return (
    <div className="metrics">
      <nav className="metric-list" aria-label="Choice nodes">
        <ul>
          {nodes.map((name) => (
            <li key={name}>
              <button
                type="button"
                aria-current={name === chosen ? 'true' : undefined}
                onClick={() => onShow({ node: name })}
              >
                <span>{name}</span>
              </button>
            </li>
          ))}
        </ul>
      </nav>
      <NativeSelect
        className="metric-select"
        label="Choice node"
        value={chosen}
        data={nodes}
        onChange={(event) => onShow({ node: event.currentTarget.value })}
      />
      <div className="metric">
        <h2>{chosen}</h2>
        {options ? (
          <Tested report={options} node={chosen} measure={measure} onShow={onShow} />
        ) : (
          <Counted report={run!} node={chosen} />
        )}
      </div>
    </div>
  );
}

function reached(choice: ChoiceReport | TestedChoice): string {
  return (
    `Reached by ${format.count(choice.runs)} runs, ${format.count(choice.visits)} visits, ` +
    `${format.count(choice.open)} with at least two options.`
  );
}

const TAKEN =
  'Available is a share of the visits, and taken of the times the option was available. ' +
  'That an option is often taken does not show that it is good: strong runs may simply take it more.';

/** What a run tells of a node, before any test. */
function Counted({ report, node }: { report: Report; node: string }) {
  return (
    <>
      <p className="quiet">
        From the newest run. Press Test the options to see what each option is worth: it is tried at
        moments of many runs and compared with the policy&apos;s own choice.
      </p>
      <p className="quiet">{TAKEN}</p>
      {report.policies.map((policy) => {
        const choice = policy.choices.find((c) => c.node === node);
        if (!choice) return null;
        const label = policy.policy === null ? 'Options' : `Options, ${policy.policy}`;
        return (
          <section key={policy.policy ?? ''}>
            {policy.policy !== null && <h3>{policy.policy}</h3>}
            <p className="quiet">{reached(choice)}</p>
            <Table.ScrollContainer minWidth={260}>
              <Table className="numbers counts" aria-label={label}>
                <Table.Thead>
                  <Table.Tr>
                    <Table.Th>option</Table.Th>
                    <Table.Th>available</Table.Th>
                    <Table.Th>taken</Table.Th>
                  </Table.Tr>
                </Table.Thead>
                <Table.Tbody>
                  {choice.options.map((o) => (
                    <Table.Tr key={optionName(o.option)}>
                      <Table.Th scope="row">{optionName(o.option)}</Table.Th>
                      <Table.Td>{of(o.available, choice.visits)}</Table.Td>
                      <Table.Td>{of(o.taken, o.available)}</Table.Td>
                    </Table.Tr>
                  ))}
                </Table.Tbody>
              </Table>
            </Table.ScrollContainer>
          </section>
        );
      })}
    </>
  );
}

/** A number with its interval, if it has one, on a line of its own. */
function TwoLines({ text }: { text: string }) {
  const at = text.indexOf(' (');
  if (at < 0) return text;
  return (
    <>
      {text.slice(0, at)} <span className="bounds">{text.slice(at + 1)}</span>
    </>
  );
}

/** A value of a measure; that of a boolean is a share. */
const value = (found: number, boolean: boolean) =>
  boolean ? format.percent(found) : format.number(found);

/** Whether `win` came out 0 in every test of a node, for all policies. */
function neverWon(report: OptionsReport, node: string): boolean {
  const index = report.measures.findIndex((m) => m.of === 'outcome');
  const means = report.policies.flatMap((policy) => {
    const choice = policy.choices.find((c) => c.node === node);
    return [choice?.own[index], ...(choice?.options.map((o) => o.results[index]) ?? [])].flatMap(
      (found) => (found ? [found.mean] : []),
    );
  });
  return means.length > 0 && means.every((mean) => mean === 0);
}

/** The measure on show: the one named, or else the first that tells something. */
function chosenMeasure(report: OptionsReport, node: string, named: string | null) {
  const measures = ordered(report);
  const found = measures.find((m) => m.measure.measure === named);
  if (found) return found;
  const [first, second] = measures;
  return first!.measure.of === 'outcome' && second && neverWon(report, node) ? second : first!;
}

function Tested({
  report,
  node,
  measure,
  onShow,
}: {
  report: OptionsReport;
  node: string;
  measure: string | null;
  onShow: Props['onShow'];
}) {
  const [order, setOrder] = useState<Order>('file');
  const measures = ordered(report);
  const found = chosenMeasure(report, node, measure);
  const { index } = found;
  const name = found.measure.measure;
  const boolean = found.measure.type === 'boolean';
  const scale = boolean ? 100 : 1;
  const choices = report.policies.map((policy) => policy.choices.find((c) => c.node === node));

  // One scale for every policy, which holds 0.
  const bounds = choices.flatMap((choice) =>
    (choice?.options ?? []).flatMap((o) => {
      const d = o.results[index]?.difference;
      return d ? [d.difference, d.low, d.high].filter((v) => v !== null) : [];
    }),
  );
  const range = domain([0, ...bounds.map((v) => v * scale)]);

  return (
    <>
      <div className="choice-controls">
        <NativeSelect
          label="Measure"
          value={name}
          data={measures.map((m) => m.measure.measure)}
          onChange={(event) => onShow({ measure: event.currentTarget.value })}
        />
        <SegmentedControl
          aria-label="Order of the options"
          value={order}
          onChange={(chosen) => setOrder(chosen as Order)}
          data={[
            { value: 'file', label: 'File order' },
            { value: 'difference', label: 'By difference' },
          ]}
        />
      </div>
      <p className="quiet">{TAKEN}</p>
      <p className="quiet">
        Difference is from the policy&apos;s own choice at the same moments
        {boolean ? ', in points' : ''}: what the policy would gain by always taking this option at one
        such moment, whenever it can. Own is the share of the tests in which it was the
        policy&apos;s choice anyway.
      </p>
      <p className="quiet">
        Highest is the share of the tests in which this option alone gave the highest value. A
        single continuation is mostly luck, so use the means to judge an option.
      </p>
      {report.policies.map((policy, p) => {
        const choice = choices[p];
        if (!choice) return null;
        const own = choice.own[index];
        return (
          <section key={policy.policy ?? ''} className="choice-policy">
            {policy.policy !== null && <h3>{policy.policy}</h3>}
            <p className="quiet">
              {reached(choice)}{' '}
              {own
                ? `${format.count(choice.tests)} tests. The policy's own choice gave ${name} ` +
                  `${format.mean(own.mean, own.low, own.high, boolean)}.`
                : 'Not tested: no run had something to choose here.'}
            </p>
            <Options
              choice={choice}
              policy={policy.policy}
              index={index}
              measure={name}
              boolean={boolean}
              order={order}
              range={range}
            />
          </section>
        );
      })}
    </>
  );
}

/** Options that were never tested come last; ties stay in the file's order. */
function sorted(options: TestedOption[], index: number, order: Order): TestedOption[] {
  if (order === 'file') return options;
  const by = (o: TestedOption) => o.results[index]?.difference.difference ?? -Infinity;
  return [...options].sort((a, b) => (by(a) === by(b) ? 0 : by(b) > by(a) ? 1 : -1));
}

const HEADS = ['option', 'available', 'taken', 'tests', 'own', 'mean', 'difference'];

function Options({
  choice,
  policy,
  index,
  measure,
  boolean,
  order,
  range,
}: {
  choice: TestedChoice;
  policy: string | null;
  index: number;
  measure: string;
  boolean: boolean;
  order: Order;
  range: [number, number];
}) {
  const tip = useTip();
  const scale = boolean ? 100 : 1;
  const x = linear(range[0], range[1], 3, 97);
  const at = (v: number) => `${x(v)}%`;
  const axis = ticks(range[0], range[1], 4);
  const label = policy === null ? 'Options' : `Options, ${policy}`;
  return (
    <div className="options">
      <table className="numbers" aria-label={label}>
        <thead>
          <tr>
            {HEADS.map((head) => (
              <th key={head}>{head}</th>
            ))}
            <th>
              <span className="range-ticks" aria-hidden="true">
                {axis.map((t) => (
                  <span key={t} style={{ left: at(t) }}>
                    {format.signed(t)}
                  </span>
                ))}
              </span>
            </th>
            <th>highest</th>
          </tr>
        </thead>
        <tbody>
          {sorted(choice.options, index, order).map((option) => {
            const found = option.results[index];
            const name = optionName(option.option);
            const mean = found ? format.mean(found.mean, found.low, found.high, boolean) : '-';
            const apart = found ? format.difference(found.difference, scale) : '-';
            const cells = [
              ['available', of(option.available, choice.visits)],
              ['taken', of(option.taken, option.available)],
              ['tests', format.count(option.tests)],
              ['own', format.percent(option.own)],
              ['mean', mean],
              ['difference', apart],
            ] as const;
            const about =
              `${name}${policy === null ? '' : `, ${policy}`}: ` +
              (found
                ? `${measure} ${value(found.mean, boolean)}, difference ${apart}`
                : 'never tested');
            const d = found?.difference;
            return (
              <tr key={name} className={found ? undefined : 'never'}>
                <th scope="row">{name}</th>
                {cells.map(([head, text]) => (
                  <td key={head} data-label={head}>
                    <TwoLines text={text} />
                  </td>
                ))}
                <td className="plot">
                  <div tabIndex={0} role="img" aria-label={about} {...tip(about)}>
                    <svg width="100%" height="18" aria-hidden="true">
                      <line className="zero" x1={at(0)} x2={at(0)} y1="0" y2="18" />
                      {d && d.low !== null && d.high !== null && (
                        <line
                          className="interval"
                          x1={at(d.low * scale)}
                          x2={at(d.high * scale)}
                          y1="9"
                          y2="9"
                        />
                      )}
                      {d && <circle className="point" cx={at(d.difference * scale)} cy="9" r="4" />}
                    </svg>
                  </div>
                </td>
                <td data-label="highest">{found ? format.percent(found.highest) : '-'}</td>
              </tr>
            );
          })}
        </tbody>
      </table>
    </div>
  );
}

