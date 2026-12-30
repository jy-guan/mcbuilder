import { describe, expect, it } from 'vitest';
import { originFor } from '../proxy.ts';
import * as format from '../src/lib/format.ts';
import { formatHash, parseHash, type View } from '../src/lib/hash.ts';
import { column, domain, histogram, linear, row, ticks } from '../src/lib/scale.ts';
import { check, chosenOf, DEFAULTS, formOf } from '../src/lib/settings.ts';
import { summary } from './data.ts';

describe('numbers, as mcb run writes them', () => {
  // Each from crates/cli/src/text.rs.
  it.each([
    [0, '0'],
    [7, '7'],
    [-1234567, '-1,234,567'],
    [100 / 3, '33.33'],
    [-0.05204, '-0.05204'],
    [1234.5, '1,234'],
    [1001.5, '1,002'],
    [12.125, '12.12'],
    [99999.5, '100,000'],
    [0.0001, '0.0001'],
    [0.00009995, '9.995e-5'],
    [1e15, '1.000e15'],
    [-1.0005e300, '-1.000e300'],
    [null, '-'],
    [Infinity, '-'],
  ])('%s is %s', (value, text) => expect(format.number(value)).toBe(text));

  it('writes exact chances with more figures, as mcb tree does', () => {
    expect(format.exact(0.68256)).toBe('68.256%');
    expect(format.exact(0.7984)).toBe('79.84%');
    expect(format.exact(1 - 1e-16)).toBe('100%');
    expect(format.exact(0.000123)).toBe('0.0123%');
  });

  it('writes shares and means with their intervals', () => {
    expect(format.share(0.11283, 0.1109, 0.1148)).toBe('11.28% (11.09 to 11.48)');
    expect(format.mean(2.9, 2.89, 2.91, false)).toBe('2.9 (2.89 to 2.91)');
    expect(format.mean(0.25, 0.2, 0.3, true)).toBe('25% (20 to 30)');
    expect(format.mean(2.9, null, null, false)).toBe('2.9');
    expect(format.mean(null, null, null, false)).toBe('-');
    expect(format.count(1234567)).toBe('1,234,567');
  });
});

describe('the address', () => {
  it('holds names of any characters', () => {
    const view: View = {
      page: 'metrics',
      metric: 'a & b = c? #d%20+ é',
      part: 'group:"x&y"',
      node: 'a.b & c',
      measure: 'win=?',
      policies: ['p q', 'r,s'],
      unfold: ['a & b', 'c'],
      pins: ['a.b: c > d.e: f: g', 'a.b: h & i = j?'],
    };
    expect(parseHash(formatHash(view))).toEqual(view);
  });

  it('tells all the policies chosen from none said', () => {
    expect(parseHash('').policies).toBeNull();
    expect(parseHash('#/metrics?metric=a').page).toBe('metrics');
    const all: View = { page: 'overview', metric: null, part: 'all', node: null, measure: null, policies: [], unfold: null, pins: [] };
    expect(parseHash(formatHash(all))).toEqual(all);
    expect(formatHash({ ...all, policies: null })).toBe('#/overview');
  });
});

describe('the settings', () => {
  it('makes a request from what was typed', () => {
    const { request } = check({ ...DEFAULTS, runs: '1,000', campaign: ' 5 ', seed: '0' }, ['a']);
    expect(request).toEqual({ kind: 'run', policies: ['a'], runs: 1000, campaign: 5, seed: 0 });
  });

  it('explains what is wrong at the field', () => {
    for (const runs of ['', '0', '-1', '1.5', 'many', '9007199254740992']) {
      const checked = check({ ...DEFAULTS, runs }, []);
      expect(checked.request).toBeNull();
      expect(Object.keys(checked.errors)).toEqual(['runs']);
    }
  });

  it('keeps the runs of each kind of job', () => {
    const form = { ...DEFAULTS, runs: '0', optionRuns: '250' };
    const { request } = check(form, [], 'options');
    expect(request).toMatchObject({ kind: 'options', runs: 250 });
    expect(Object.keys(check(form, [], 'run').errors)).toEqual(['runs']);
    expect(Object.keys(check({ ...DEFAULTS, optionRuns: 'x' }, [], 'options').errors)).toEqual([
      'optionRuns',
    ]);
    const last = { kind: 'run' as const, policies: [], seed: 3, campaign: 2, runs: 50 };
    expect(formOf({ last, run: last })).toEqual({
      runs: '50',
      optionRuns: '10000',
      comboRuns: '20000',
      treeRuns: '10000',
      measure: '',
      campaign: '2',
      seed: '3',
    });
  });

  it('shows all the policies as none chosen', () => {
    expect(chosenOf(['b', 'a'], ['a', 'b'])).toEqual([]);
    expect(chosenOf(['a'], ['a', 'b'])).toEqual(['a']);
    expect(chosenOf([], [])).toEqual([]);
  });
});

describe('scales and bars', () => {
  it('places values, however large', () => {
    expect(linear(0, 10, 100, 200)(5)).toBe(150);
    expect(linear(-1e308, 1e308, 0, 100)(0)).toBe(50);
    expect(domain([3, -1, 2])).toEqual([-1, 3]);
    expect(domain([5])).toEqual([2.5, 7.5]);
    expect(domain([1e300])).toEqual([5e299, 1.5e300]);
    expect(domain([])).toEqual([0, 1]);
  });

  it('marks round places', () => {
    expect(ticks(0, 100, 4)).toEqual([0, 50, 100]);
    expect(ticks(-1, 1, 5)).toEqual([-1, -0.5, 0, 0.5, 1]);
    expect(ticks(0.1, 0.5, 4)).toEqual([0.1, 0.2, 0.3, 0.4, 0.5]);
    expect(ticks(-1.7e308, 1.7e308, 4).length).toBeGreaterThan(1);
  });

  it('rounds the far end of a bar only', () => {
    expect(column(10, 8, 100, 50)).toBe('M10,100V54Q10,50 14,50H14Q18,50 18,54V100Z');
    expect(row(0, 0, 20, 8)).toBe('M0,0H16Q20,0 20,4V4Q20,8 16,8H0Z');
  });

  it('draws bins where there are any, on shared axes', () => {
    const bins = { edges: [0, 10, 20], shares: [0.5, 0.4], below: 0, above: 0.1 };
    const found = histogram([summary({ bins }), summary({ count: 0 }), undefined])!;
    expect(found.binned).toBe(true);
    expect(found.domain).toEqual([0, 20]);
    expect(found.most).toBe(0.5);
    expect(found.outside).toEqual({ below: false, above: true });
    expect(found.panels.map((p) => p.bars.length)).toEqual([2, 0, 0]);
  });

  it('draws each value where there are no bins', () => {
    const values = (...found: number[]) =>
      summary({ values: found.map((value) => ({ value, share: 1 / found.length })) });
    const found = histogram([values(-3, 0), values(5)])!;
    expect(found.binned).toBe(false);
    expect(found.domain).toEqual([-3, 5]);
    expect(found.gap).toBe(3);
    expect(histogram([values(7)])!.domain).toEqual([3.5, 10.5]);
    // Neither bins nor values, as for numbers too extreme for edges.
    expect(histogram([summary({ values: null })])).toBeNull();
  });
});

it('presents only the development server’s own page as the server’s own', () => {
  const target = 'http://127.0.0.1:8420';
  const from = (origin: string | undefined, host = 'localhost:5173') =>
    originFor({ origin, host }, target);
  expect(from('http://localhost:5173')).toBe(target);
  expect(from('http://127.0.0.1:5173', '127.0.0.1:5173')).toBe(target);
  expect(from(undefined)).toBeUndefined();
  for (const foreign of ['http://example.com', 'null', 'http://localhost:1', 'https://localhost:5173']) {
    expect(from(foreign)).toBe(foreign);
  }
  expect(from('http://example.com:5173', 'example.com:5173')).toBe('http://example.com:5173');
});
