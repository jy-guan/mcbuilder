// @vitest-environment jsdom
import { MantineProvider } from '@mantine/core';
import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { cleanup, fireEvent, render, screen, within } from '@testing-library/react';
import type { ReactNode } from 'react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { App } from '../src/App.tsx';
import type { OptionsReport, Report, TestedChoice, TestedOption } from '../src/api/types.ts';
import { TipProvider } from '../src/components/Tip.tsx';
import { Choices } from '../src/pages/Choices.tsx';
import { policy, report } from './data.ts';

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

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
  window.location.hash = '';
});

function show(node: ReactNode) {
  return render(
    <MantineProvider>
      <TipProvider>{node}</TipProvider>
    </MantineProvider>,
  );
}

function result(difference: number, low: number | null, high: number | null) {
  return {
    mean: 0.5,
    low: 0.4,
    high: 0.6,
    difference: { difference, low, high },
    highest: 0.25,
  };
}

function option(name: string | null, difference: number | null): TestedOption {
  return {
    option: name,
    available: 8,
    taken: 2,
    tests: difference === null ? 0 : 5,
    own: difference === null ? null : 0.2,
    results: difference === null ? [] : [result(difference, difference - 0.1, difference + 0.1)],
  };
}

function choice(options: TestedOption[], tests = 5): TestedChoice {
  return {
    node: 'main.buy',
    runs: 5,
    visits: 10,
    open: 9,
    tests,
    own: tests > 0 ? [{ mean: 0.5, low: null, high: null }] : [],
    options,
  };
}

function tested(choices: TestedChoice[], names: (string | null)[] = ['a']): OptionsReport {
  return {
    project: 'Test',
    seed: 1,
    runs: 5,
    campaign: 1,
    progress: null,
    measures: [{ measure: 'win', of: 'outcome', type: 'boolean' }],
    policies: names.map((name) => ({ policy: name, choices })),
  };
}

function choices(options: OptionsReport | null, run: Report | null = null) {
  show(<Choices options={options} run={run} node={null} measure={null} onShow={vi.fn()} />);
}

const rows = (name = 'Options, a') =>
  within(screen.getByRole('table', { name }))
    .getAllByRole('row')
    .slice(1)
    .map((row) => [...row.querySelectorAll('th, td')].map((cell) => cell.textContent));

describe('the choices', () => {
  const options = [option('sword', -0.05), option('never', null), option(null, 0.2)];

  it('show passing, shares of win in percent and differences in points', () => {
    choices(tested([choice(options)]));
    expect(rows()[2]).toEqual([
      '(pass)',
      '80%',
      '25%',
      '5',
      '20%',
      '50% (40 to 60)',
      '+20 (+10 to +30)',
      '',
      '25%',
    ]);
    expect(
      screen.getByRole('img', { name: '(pass), a: win 50%, difference +20 (+10 to +30)' }),
    ).toBeDefined();
  });

  it('show dashes for an option that was never tested', () => {
    choices(tested([choice(options)]));
    expect(rows()[1]).toEqual(['never', '80%', '25%', '0', '-', '-', '-', '', '-']);
    expect(screen.getByRole('img', { name: 'never, a: never tested' })).toBeDefined();
    expect(document.querySelectorAll('.plot .point')).toHaveLength(2);
  });

  it('can be sorted by difference, with those never tested last', () => {
    choices(tested([choice(options)]));
    const names = () => rows().map((row) => row[0]);
    expect(names()).toEqual(['sword', 'never', '(pass)']);
    fireEvent.click(screen.getByRole('radio', { name: 'By difference' }));
    expect(names()).toEqual(['(pass)', 'sword', 'never']);
  });

  it('leave out intervals that there are none of', () => {
    const one = option('sword', 0.1);
    one.results = [{ ...result(0.1, null, null), low: null, high: null }];
    choices(tested([choice([one])]));
    expect(rows()[0]!.slice(5, 7)).toEqual(['50%', '+10']);
    expect(document.querySelector('.plot .interval')).toBeNull();
    expect(screen.getByText(/own choice gave win 50%\./)).toBeDefined();
  });

  it('name no policy where there is one without a name', () => {
    choices(tested([choice(options)], [null]));
    expect(rows('Options')).toHaveLength(3);
    expect(document.body.textContent).not.toContain('null');
    expect(screen.queryByRole('heading', { level: 3 })).toBeNull();
  });

  it('say where nothing was tested', () => {
    choices(tested([choice([option('sword', null)], 0)]));
    expect(screen.getByText(/Not tested: no run had something to choose here/)).toBeDefined();
  });

  it('say when the project has no choice nodes', () => {
    choices(tested([]));
    expect(screen.getByText(/no choice nodes/)).toBeDefined();
  });

  it('show the counts of a run before any test', () => {
    const one = policy('a');
    one.choices = [
      {
        node: 'main.buy',
        runs: 5,
        visits: 0,
        open: 0,
        options: [{ option: null, available: 0, taken: 0 }],
      },
    ];
    choices(null, report([one]));
    expect(screen.getByText(/Press Test the options/)).toBeDefined();
    expect(rows()).toEqual([['(pass)', '-', '-']]);
  });
});

describe('the measure', () => {
  /** A test that measured `win`, which came out `won`, and two metrics. */
  function measured(won: number): OptionsReport {
    const found = (mean: number) => ({ ...result(0, 0, 0), mean, low: mean, high: mean });
    const one = option('sword', 0);
    one.results = [found(won), found(0.5), found(3)];
    const node = choice([one]);
    node.own = [found(0), found(0.5), found(3)];
    const report = tested([node]);
    report.measures.push(
      { measure: 'up', of: 'metric', type: 'boolean' },
      { measure: 'floor', of: 'metric', type: 'number' },
    );
    return report;
  }

  const select = () => screen.getByLabelText<HTMLSelectElement>('Measure');

  it('is win where some test won', () => {
    choices(measured(0.1));
    expect(select().value).toBe('win');
  });

  it('is the next one where no test won, and win can still be chosen', () => {
    choices(measured(0));
    expect(select().value).toBe('up');
    expect([...select().options].map((o) => o.value)).toEqual(['win', 'up', 'floor']);
    cleanup();
    show(<Choices options={measured(0)} run={null} node={null} measure="win" onShow={vi.fn()} />);
    expect(select().value).toBe('win');
  });

  it('shows a boolean metric as a share, with its difference in points', () => {
    const report = measured(0);
    const results = report.policies[0]!.choices[0]!.options[0]!.results;
    results[1] = {
      ...results[1]!,
      low: 0.4,
      high: 0.6,
      difference: { difference: 0.1, low: 0.05, high: 0.15 },
    };
    choices(report);
    expect(rows()[0]!.slice(5, 7)).toEqual(['50% (40 to 60)', '+10 (+5 to +15)']);
    expect(screen.getByText(/own choice gave up 50% \(50 to 50\)/)).toBeDefined();
    expect(screen.getByText(/at the same moments, in points/)).toBeDefined();
  });
});

describe('the page', () => {
  it('with no job says what a test does, and offers one', async () => {
    const answers: Record<string, unknown> = {
      '/api/project': {
        fingerprint: 'f',
        name: 'Test',
        errors: [],
        policies: ['a'],
        metrics: [],
      },
      '/api/jobs': [],
    };
    vi.stubGlobal('fetch', async (path: string) => Response.json(answers[path]));
    window.location.hash = '#/choices';
    const client = new QueryClient();
    show(
      <QueryClientProvider client={client}>
        <App />
      </QueryClientProvider>,
    );
    expect(await screen.findByText(/Nothing has been tested yet/)).toBeDefined();
    expect(screen.getByRole('button', { name: 'Test the options' })).toBeDefined();
    expect(screen.getByLabelText<HTMLInputElement>('Runs').value).toBe('10000');
    client.clear();
  });
});
