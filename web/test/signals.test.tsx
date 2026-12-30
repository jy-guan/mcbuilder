// @vitest-environment jsdom
import { MantineProvider } from '@mantine/core';
import { cleanup, fireEvent, render, screen, within } from '@testing-library/react';
import { afterEach, describe, expect, it } from 'vitest';
import type { PolicySignals, Report, Signals as Names } from '../src/api/types.ts';
import { Signals } from '../src/components/Signals.tsx';
import { TipProvider } from '../src/components/Tip.tsx';
import { metric, policy, report, summary } from './data.ts';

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

const names: Names = {
  win: 'win',
  progress: 'floor',
  margin: 'gap',
  near: 3,
  power: 'power',
};

const signals: PolicySignals = {
  losses: {
    margin: summary({ count: 8 }),
    near: { runs: 2, share: 0.25, low: 0.1, high: 0.5 },
  },
  wall: [
    { value: 1, reached: 100, reached_share: 1, stopped: 20, share: 0.2, low: 0.1, high: 0.3 },
    { value: 2, reached: 0, reached_share: 0, stopped: 0, share: null, low: null, high: null },
  ],
  waits: {
    count: 9,
    cut_off: 4,
    longest: 19,
    quantiles: { '0.05': 1, '0.25': 3, '0.5': 6, '0.75': 1200, '0.95': null },
  },
};

const power = metric({
  metric: 'power',
  at: 'tick',
  by: [
    { group: 2, ...summary({ mean: 5, low: 4, high: 6 }) },
    { group: 1, ...summary({ mean: 1.5, low: null, high: null }) },
  ],
});

function data(change: Partial<Names> = {}, mine: Partial<PolicySignals> = {}): Report {
  const one = { ...policy('a', [power]), signals: { ...signals, ...mine } };
  const two = { ...policy('b', [power]), signals: { ...signals, ...mine } };
  return {
    ...report([one, two]),
    campaign: 20,
    signals: { ...names, ...change },
    gaps: [
      {
        policy: 'a',
        other: 'b',
        win: { difference: 0.05, low: 0.047, high: 0.053 },
        progress: { difference: -0.4, low: null, high: null },
      },
    ],
  };
}

function show(of: Report) {
  render(
    <MantineProvider>
      <TipProvider>
        <Signals report={of} />
      </TipProvider>
    </MantineProvider>,
  );
}

const rows = (name: string) =>
  within(screen.getByRole('table', { name }))
    .getAllByRole('row')
    .slice(1)
    .map((row) => [...row.querySelectorAll('th, td')].map((cell) => cell.textContent));

const part = (question: string) =>
  within(screen.getByRole('region', { name: question }));

describe('the signals', () => {
  it('without a block say what they are and how to get them', () => {
    show(report([policy('a')]));
    const text = screen.getByRole('region', { name: 'Signals' }).textContent;
    for (const field of ['win', 'progress', 'margin', 'near', 'power']) {
      expect(text).toContain(field);
    }
    expect(screen.queryByRole('table')).toBeNull();
  });

  it('show the near misses and the distribution of the losses', () => {
    show(data());
    const found = part('How close are the losses?');
    expect(
      found.getByRole('group', { name: 'Losses that were near misses, a: 25% (10 to 50)' }),
    ).toBeDefined();
    expect(document.querySelectorAll('.histogram')).toHaveLength(2);
  });

  it('say when no run was lost', () => {
    const none = { margin: summary({ count: 0 }), near: null };
    show(data({}, { losses: none }));
    expect(part('How close are the losses?').getByText('No run was lost.')).toBeDefined();
  });

  it('show where runs end, with the counts, and a value nothing reached', () => {
    show(data());
    const found = part('Where do runs end?');
    expect(
      found.getByRole('group', {
        name: 'Lost at floor, a, 1: 20% (10 to 30); 100 reached it, 20 stopped there and lost',
      }),
    ).toBeDefined();
    expect(found.getByRole('group', { name: 'Lost at floor, b, 2: none reached it' })).toBeDefined();
  });

  it('say when there are too many values for that', () => {
    show(data({}, { wall: null }));
    const text = screen.getByRole('region', { name: 'Where do runs end?' }).textContent;
    expect(text).toContain('over 50 values of floor');
    expect(text).toContain('floor(floor / 100)');
  });

  it('write waits beyond the longest, and none', () => {
    show(data());
    expect(rows('Runs from one win to the next')).toEqual([
      ['a', '1', '3', '6', '1,200', 'more than 19'],
      ['b', '1', '3', '6', '1,200', 'more than 19'],
    ]);
    cleanup();
    const waits = { ...signals.waits!, count: 0, cut_off: 0, longest: 0 };
    show(data({}, { waits }));
    expect(rows('Runs from one win to the next')[0]).toEqual(['a', '-', '-', '-', '-', '-']);
  });

  it('ask for campaigns where there are none', () => {
    show({ ...data({}, { waits: null }), campaign: 1 });
    const found = part('How long until the next win?');
    expect(found.getByText('Set runs per player above 1 to see this.')).toBeDefined();
  });

  it('show the gaps with their signs', () => {
    show(data());
    expect(rows('Gaps between policies')).toEqual([['a - b', '+5 (+4.7 to +5.3)', '-0.4']]);
    expect(screen.getByRole('columnheader', { name: 'Win rate, points' })).toBeDefined();
  });

  it('with one policy have no gaps', () => {
    const one = data();
    show({ ...one, policies: [one.policies[0]!], gaps: [] });
    const found = part('How much does the player matter?');
    expect(found.getByText('This needs two policies.')).toBeDefined();
    expect(found.queryByRole('table')).toBeNull();
  });

  it('show power by level in order, with a link to the metric', () => {
    show(data());
    expect(rows('Power by level')).toEqual([
      ['1', '1.5', '1.5'],
      ['2', '5 (4 to 6)', '5 (4 to 6)'],
    ]);
    const link = screen.getByRole('link', { name: 'See power under Metrics' });
    expect(link.getAttribute('href')).toBe('#/metrics?metric=power');
  });

  it('show 50 levels until asked for all', () => {
    const by = Array.from({ length: 60 }, (_, i) => ({ group: i + 1, ...summary() }));
    const of = data();
    of.policies.forEach((p) => (p.metrics = [{ ...power, by }]));
    show(of);
    expect(rows('Power by level')).toHaveLength(50);
    fireEvent.click(screen.getByRole('button', { name: 'Show all 60' }));
    expect(rows('Power by level')).toHaveLength(60);
  });

  it.each([
    ['win', ['How close are the losses?', 'Where do runs end?', 'How long until the next win?']],
    ['progress', ['Where do runs end?']],
    ['margin', ['How close are the losses?']],
    ['power', ['How strong is the player at each level?']],
  ] as const)('name `%s` where it is left out', (field, questions) => {
    const nothing = field === 'margin' ? { losses: null } : {};
    show(data({ [field]: null }, nothing));
    for (const question of questions) {
      const region = screen.getByRole('region', { name: question });
      expect(region.textContent).toMatch(new RegExp(`add ${field} to signals in project.yaml`));
      expect(region.querySelector('table, .histogram, .share-row')).toBeNull();
    }
  });

  it('show losses without `near`, saying what would add the share', () => {
    show(data({ near: null }, { losses: { margin: summary(), near: null } }));
    const found = part('How close are the losses?');
    expect(found.queryByRole('list', { name: 'Near misses' })).toBeNull();
    expect(screen.getByRole('region', { name: 'How close are the losses?' }).textContent).toContain(
      'add near to signals',
    );
    expect(document.querySelectorAll('.histogram')).toHaveLength(2);
  });

  it('for a policy without a name leave it out', () => {
    const one = { ...policy(null), signals };
    show({ ...report([one]), campaign: 20, signals: { ...names, power: null } });
    expect(
      screen.getByRole('group', { name: 'Losses that were near misses: 25% (10 to 50)' }),
    ).toBeDefined();
    expect(screen.getByRole('list', { name: 'Where runs end' })).toBeDefined();
    expect(document.body.textContent).not.toContain('null');
  });
});
