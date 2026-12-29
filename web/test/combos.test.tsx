// @vitest-environment jsdom
import { MantineProvider } from '@mantine/core';
import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { cleanup, fireEvent, render, screen, within } from '@testing-library/react';
import type { ReactNode } from 'react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { App } from '../src/App.tsx';
import type { Combo, CombosPolicy, CombosReport, JobRequest } from '../src/api/types.ts';
import { TipProvider } from '../src/components/Tip.tsx';
import { parseHash, formatHash } from '../src/lib/hash.ts';
import { check, DEFAULTS, formOf } from '../src/lib/settings.ts';
import { Combos } from '../src/pages/Combos.tsx';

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

const apart = (difference: number) => ({
  difference,
  low: difference - 0.1,
  high: difference + 0.1,
});

const held = { runs: 5, share: 0.25, low: 0.1, high: 0.5 };

function pair(a: string, b: string, combo: number | null): Combo {
  return {
    items: [a, b],
    combo: combo === null ? null : apart(combo),
    both: combo === null ? null : apart(0.3),
    alone: combo === null ? null : [apart(0.2), apart(-0.05)],
    held,
  };
}

function one(name: string | null, change: Partial<CombosPolicy> = {}): CombosPolicy {
  return {
    policy: name,
    granted: 100,
    normal: { mean: 0.5, low: 0.4, high: 0.6 },
    could_miss: { above: 0.04, below: -0.02 },
    pairs: [pair('axe', 'bow', 0.2)],
    ...change,
  };
}

function ranked(policies: CombosPolicy[], change: Partial<CombosReport> = {}): CombosReport {
  return {
    project: 'Test',
    seed: 1,
    runs: 100,
    screen: 2000,
    top: 10,
    measure: { measure: 'win', of: 'outcome', type: 'boolean' },
    into: 'owned',
    at: null,
    items: ['axe', 'bow', 'cup'],
    tried: 3,
    policies,
    ...change,
  };
}

const rows = (name = 'Pairs, a') =>
  within(screen.getByRole('table', { name }))
    .getAllByRole('row')
    .slice(1)
    .map((row) => [...row.querySelectorAll('th, td')].map((cell) => cell.textContent));

describe('the combos', () => {
  it('show a share in points, with what the screening could miss', () => {
    show(<Combos report={ranked([one('a')])} />);
    expect(rows()).toEqual([
      ['axe + bow', '+20 (+10 to +30)', '', '+20', '-5', '+30', '25%'],
    ]);
    expect(
      screen.getByText(
        'Normal win 50% (40 to 60). Screening could miss combos up to +4, and down to -2 points.',
      ),
    ).toBeDefined();
    expect(
      screen.getByRole('img', { name: 'axe + bow, a: combo +20 (+10 to +30) by win' }),
    ).toBeDefined();
    expect(screen.getByText(/the 5 highest and 5 lowest measured again/)).toBeDefined();
    expect(screen.getByText(/when a run begins/)).toBeDefined();
  });

  it('leave numbers of a measure as they are, and say where items are given', () => {
    const report = ranked([one('a')], {
      measure: { measure: 'floor', of: 'metric', type: 'number' },
      at: 'main.fight',
    });
    show(<Combos report={report} />);
    expect(rows()[0]![1]).toBe('+0.2 (+0.1 to +0.3)');
    expect(screen.getByText(/Screening could miss combos up to \+0\.04, and down to -0\.02\./)).toBeDefined();
    expect(screen.getByText(/before main\.fight/)).toBeDefined();
  });

  it('show nulls as dashes, and no interval', () => {
    const open = pair('axe', 'cup', 0.1);
    open.combo = { difference: 0.1, low: null, high: null };
    show(<Combos report={ranked([one('a', { pairs: [pair('axe', 'bow', null), open] })])} />);
    expect(rows()).toEqual([
      ['axe + bow', '-', '', '-', '-', '-', '25%'],
      ['axe + cup', '+10', '', '+20', '-5', '+30', '25%'],
    ]);
    expect(screen.getByRole('img', { name: 'axe + bow, a: no run got the items' })).toBeDefined();
    expect(document.querySelectorAll('.plot .point')).toHaveLength(1);
    expect(document.querySelector('.plot .interval')).toBeNull();
  });

  it('say without screening that there was none', () => {
    show(<Combos report={ranked([one('a', { could_miss: null })], { screen: 0 })} />);
    expect(screen.getByText(/Every pair was measured, without screening/)).toBeDefined();
    expect(screen.queryByText(/[Cc]ould miss/)).toBeNull();
  });

  it.each([
    [3, /the 2 highest and 1 lowest measured again/],
    [1, /and the highest measured again/],
  ])('say which of %i pairs screening kept', (top, said) => {
    const missed = { could_miss: { above: 0.04, below: top === 1 ? null : -0.02 } };
    show(<Combos report={ranked([one('a', missed)], { top })} />);
    expect(screen.getByText(said)).toBeDefined();
    const end = top === 1 ? /up to \+4 points\./ : /up to \+4, and down to -2 points\./;
    expect(screen.getByText(end)).toBeDefined();
  });

  it('say when no run got the items, or only some', () => {
    const none = one('a', { granted: 0, normal: null, could_miss: null, pairs: [] });
    show(<Combos report={ranked([none, one('b', { granted: 40 })])} />);
    expect(screen.getByText('No run got the items.')).toBeDefined();
    expect(screen.queryByRole('table', { name: 'Pairs, a' })).toBeNull();
    expect(screen.getByText(/40 runs got the items/)).toBeDefined();
  });

  it('name no policy where there is one without a name', () => {
    show(<Combos report={ranked([one(null)])} />);
    expect(rows('Pairs')).toHaveLength(1);
    expect(document.body.textContent).not.toContain('null');
    expect(screen.queryByRole('heading', { level: 3 })).toBeNull();
  });
});

describe('the settings of combos', () => {
  it('have their own runs, no campaigns, and a measure', () => {
    const form = { ...DEFAULTS, runs: '0', campaign: 'x', comboRuns: '500' };
    const { request, errors } = check(form, [], 'combos', 'floor');
    expect(errors).toEqual({});
    expect(request).toEqual({
      kind: 'combos',
      policies: [],
      seed: 1,
      campaign: 1,
      runs: 500,
      measure: 'floor',
    });
  });

  it('do not take the campaigns from the others', () => {
    const run = { kind: 'run' as const, policies: [], seed: 1, campaign: 7, runs: 70 };
    const combos = { ...run, kind: 'combos' as const, campaign: 1, runs: 300, measure: 'up' };
    expect(formOf({ last: combos, run, combos })).toMatchObject({
      campaign: '7',
      comboRuns: '300',
      measure: 'up',
    });
  });

  it('keep the page in the address', () => {
    expect(parseHash('#/combos').page).toBe('combos');
    expect(formatHash(parseHash('#/combos'))).toBe('#/combos');
  });
});

describe('the page', () => {
  const project = (combos: unknown) => ({
    fingerprint: 'f',
    name: 'Test',
    errors: [],
    policies: ['a'],
    metrics: [],
    combos,
  });

  function open(combos: unknown) {
    const sent: JobRequest[] = [];
    const answers: Record<string, unknown> = {
      '/api/project': project(combos),
      '/api/jobs': [],
    };
    vi.stubGlobal('fetch', async (path: string, request?: RequestInit) => {
      if (request?.method !== 'POST') return Response.json(answers[path]);
      sent.push(JSON.parse(request.body as string) as JobRequest);
      return Response.json({ error: { message: 'no', errors: [] } }, { status: 422 });
    });
    window.location.hash = '#/combos';
    const client = new QueryClient();
    show(
      <QueryClientProvider client={client}>
        <App />
      </QueryClientProvider>,
    );
    return { client, sent };
  }

  it('with no job offers to rank by the project’s measure or another', async () => {
    const { client, sent } = open({ measure: 'floor', measures: ['win', 'floor'] });
    expect(await screen.findByText(/No combos have been ranked yet/)).toBeDefined();
    const measure = screen.getByLabelText<HTMLSelectElement>('Measure');
    expect(measure.value).toBe('floor');
    expect(screen.getByLabelText<HTMLInputElement>('Runs').value).toBe('20000');
    expect(screen.queryByLabelText('Runs per player')).toBeNull();
    expect(screen.getByText(/--screen/)).toBeDefined();
    fireEvent.change(measure, { target: { value: 'win' } });
    fireEvent.click(screen.getByRole('button', { name: 'Rank the combos' }));
    await vi.waitFor(() => expect(sent).toHaveLength(1));
    expect(sent[0]).toMatchObject({ kind: 'combos', measure: 'win', campaign: 1, runs: 20000 });
    client.clear();
  });

  it('without a block says what to add, and has no button', async () => {
    const { client } = open(null);
    expect(await screen.findByText(/This project has no/)).toBeDefined();
    expect(screen.getByText(/into: owned/)).toBeDefined();
    expect(screen.queryByRole('button', { name: 'Rank the combos' })).toBeNull();
    client.clear();
  });
});
