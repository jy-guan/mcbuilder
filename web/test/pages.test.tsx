// @vitest-environment jsdom
import { MantineProvider } from '@mantine/core';
import { cleanup, fireEvent, render, screen, within } from '@testing-library/react';
import type { ReactNode } from 'react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import type { Report, Summary } from '../src/api/types.ts';
import { TipProvider } from '../src/components/Tip.tsx';
import { Metrics } from '../src/pages/Metrics.tsx';
import { Overview } from '../src/pages/Overview.tsx';
import { metric, nothing, policy, report, summary } from './data.ts';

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

afterEach(cleanup);

function show(node: ReactNode) {
  return render(
    <MantineProvider>
      <TipProvider>{node}</TipProvider>
    </MantineProvider>,
  );
}

function metrics(data: Report, part = 'all', onShow = vi.fn()) {
  show(<Metrics report={data} metric={null} part={part} onShow={onShow} />);
  return onShow;
}

const cells = () =>
  within(screen.getByRole('table', { name: 'Statistics' }))
    .getAllByRole('row')
    .slice(1)
    .map((row) => [...row.querySelectorAll('th, td')].map((cell) => cell.textContent));

describe('the overview', () => {
  it('leaves out the name of a policy that has none', () => {
    show(<Overview report={report([policy(null)])} />);
    expect(screen.getByRole('group', { name: 'no outcome: 100% (70 to 100)' })).toBeDefined();
    expect(document.body.textContent).not.toContain('null');
    expect(screen.getByRole('columnheader', { name: 'Share' })).toBeDefined();
  });

  it('keeps nodes that were never reached, dimmed', () => {
    show(<Overview report={report([policy('a')])} />);
    const row = screen.getByRole('row', { name: /unused/ });
    expect(row.className).toContain('never');
  });

  it('says when runs until the first are beyond the campaign', () => {
    const one = policy('a');
    one.first = [
      {
        outcome: 'win',
        players: 5,
        reached: 0.4,
        low: 0.1,
        high: 0.7,
        quantiles: { '0.05': 1, '0.25': 3, '0.5': null, '0.75': null, '0.95': null },
      },
    ];
    show(<Overview report={{ ...report([one]), campaign: 20 }} />);
    expect(screen.getByText(/ 50%: more than 20/)).toBeDefined();
  });
});

describe('a metric', () => {
  const of = (all: Summary) => report([policy('a', [metric({ all })])]);

  it('with nothing recorded says so', () => {
    metrics(of(nothing));
    expect(cells()).toEqual([['a', '0', '-', '-', '-', '-', '-', '-', '-', '-', '-']]);
    expect(screen.getByText('Nothing was recorded here.')).toBeDefined();
  });

  it('with one player has no interval', () => {
    metrics(of(summary({ low: null, high: null })));
    expect(cells()[0]![2]).toBe('2');
  });

  it('writes huge and negative numbers', () => {
    metrics(of(summary({ min: -1234567, max: 1e300, sd: null })));
    expect(cells()[0]!.slice(3, 5)).toEqual(['-', '-1,234,567']);
    expect(cells()[0]!.at(-1)).toBe('1.000e300');
  });

  it('that cannot be drawn says so', () => {
    metrics(of(summary({ values: null })));
    expect(screen.getByText('The values are too far apart to be drawn.')).toBeDefined();
  });

  it('that is true or false shows shares and no histogram', () => {
    const all = summary({ mean: 0.25, low: 0.2, high: 0.3 });
    metrics(report([policy('a', [metric({ type: 'boolean', all })])]));
    expect(screen.getByRole('group', { name: 'True, a: 25% (20 to 30)' })).toBeDefined();
    expect(document.querySelector('.histogram')).toBeNull();
  });

  it('is shown for a dozen policies with long names', () => {
    const names = Array.from({ length: 12 }, (_, i) => `${'long_'.repeat(20)}${i}`);
    metrics(report(names.map((name) => policy(name, [metric()]))));
    expect(cells()).toHaveLength(12);
  });

  const grouped = (groups: number) => {
    const by = Array.from({ length: groups }, (_, i) => ({ group: i + 1, ...summary() }));
    return report([policy('a', [metric({ by })])]);
  };
  const rows = () => within(screen.getByRole('list', { name: 'a' })).getAllByRole('listitem');

  it('with 1000 groups shows 50 until asked for all', () => {
    metrics(grouped(1000));
    // All of them together, and 50 groups.
    expect(rows()).toHaveLength(51);
    fireEvent.click(screen.getByRole('button', { name: 'Show all 1,000' }));
    expect(rows()).toHaveLength(1001);
  });

  it('chooses the part of the row clicked, and has a table of the same', () => {
    const onShow = metrics(grouped(3));
    fireEvent.click(screen.getByRole('button', { name: /^group 2:/ }));
    expect(onShow).toHaveBeenCalledWith('score', 'group:2');
    expect(screen.queryByRole('table', { name: 'Compared' })).toBeNull();
    fireEvent.click(screen.getByRole('button', { name: 'Show table' }));
    const table = screen.getByRole('table', { name: 'Compared' });
    expect(within(table).getAllByRole('row')).toHaveLength(5);
  });

  it('says where a policy lacks a group', () => {
    const data = report([
      policy('a', [metric({ by: [{ group: 'x', ...summary() }] })]),
      policy('b', [metric()]),
    ]);
    metrics(data, 'group:"x"');
    expect(cells()[1]).toEqual(['b', '0', '-', '-', '-', '-', '-', '-', '-', '-', '-']);
    expect(screen.getByRole('button', { name: 'group x: not recorded' })).toBeDefined();
  });

  it('can be searched for by name', () => {
    const list = [metric(), metric({ metric: 'other', at: 'tick' })];
    metrics(report([policy('a', list)]));
    const nav = screen.getByRole('navigation', { name: 'Metrics' });
    fireEvent.change(within(nav).getByRole('textbox'), { target: { value: 'tick' } });
    expect(within(nav).getAllByRole('listitem')).toHaveLength(1);
  });
});
