import { appendFileSync, cpSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { expect, test, type Page } from '@playwright/test';
import type { CombosReport, OptionsReport, Report } from '../src/api/types.ts';
import * as format from '../src/lib/format.ts';
import {
  example,
  MCB,
  MCB_BALATRO,
  printed,
  printedCombos,
  printedOptions,
  serve,
  type Server,
} from './server.ts';

let server: Server | null = null;

async function open(page: Page, project: string, program = MCB, at = '') {
  server = await serve(project, program);
  await page.goto(`${server.url}/${at}`);
}

test.afterEach(async () => {
  await server?.stop();
  server = null;
});

async function run(page: Page, settings: { runs: number; campaign?: number; seed?: number }) {
  await page.getByLabel('Runs', { exact: true }).fill(`${settings.runs}`);
  await page.getByLabel('Runs per player').fill(`${settings.campaign ?? 1}`);
  await page.getByLabel('Seed').fill(`${settings.seed ?? 1}`);
  await page.getByRole('button', { name: 'Run' }).click();
}

const result = (page: Page) => page.getByText(/^Result: /);

/** Compares every outcome and end node on the page with a report. */
async function showsOutcomes(page: Page, report: Report) {
  for (const policy of report.policies) {
    for (const o of policy.outcomes) {
      const name = format.outcomeName(o.outcome);
      const label = `${name}, ${policy.policy}: ${format.share(o.share, o.low, o.high)}`;
      await expect(page.getByRole('group', { name: label, exact: true })).toBeVisible();
    }
    for (const f of policy.first) {
      const name = format.outcomeName(f.outcome);
      const label = `Players who saw ${name}, ${policy.policy}: ${format.share(f.reached, f.low, f.high)}`;
      await expect(page.getByRole('group', { name: label, exact: true })).toBeVisible();
    }
  }
  const rows = page.getByRole('table', { name: 'End nodes' }).locator('tbody tr');
  await expect(rows).toHaveCount(report.policies[0]!.ends.length);
  for (const [i, end] of report.policies[0]!.ends.entries()) {
    await expect(rows.nth(i).locator('th, td')).toHaveText([
      end.node,
      format.outcomeName(end.outcome),
      ...report.policies.map((p) => {
        const e = p.ends[i]!;
        return format.share(e.share, e.low, e.high);
      }),
    ]);
  }
}

const signed = (value: number) => `${value > 0 ? '+' : ''}${format.number(value)}`;

/** The text of each cell of a table's body. */
async function holds(page: Page, table: string, expected: string[][]) {
  const rows = page.getByRole('table', { name: table }).locator('tbody tr');
  await expect(rows).toHaveCount(expected.length);
  for (const [i, cells] of expected.entries()) {
    await expect(rows.nth(i).locator('th, td')).toHaveText(cells);
  }
}

/** Compares the loss distributions with a report: every bar, median and mean. */
async function showsLosses(page: Page, report: Report) {
  const region = page.getByRole('region', { name: 'How close are the losses?' });
  const margins = report.policies.map((p) => p.signals!.losses!.margin);
  const binned = margins.some((m) => m.bins !== null);
  for (const [p, margin] of margins.entries()) {
    const name = report.policies[p]!.policy!;
    const near = report.policies[p]!.signals!.losses!.near!;
    const label = `Losses that were near misses, ${name}: ${format.share(near.share, near.low, near.high)}`;
    await expect(region.getByRole('group', { name: label, exact: true })).toBeVisible();
    const figure = region.locator('figure').nth(p);
    await expect(figure.locator('figcaption')).toHaveText(name);
    const bins = margin.bins;
    const bars = binned
      ? (bins?.shares ?? []).map(
          (share, i) =>
            `${format.number(bins!.edges[i])} to under ${format.number(bins!.edges[i + 1])}: ${format.percent(share)}`,
        )
      : margin.values!.map((v) => `${format.number(v.value)}: ${format.percent(v.share)}`);
    // Those outside the bins come first and last, if any policy has any.
    const outside = (of: 'below' | 'above') => margins.some((m) => (m.bins?.[of] ?? 0) > 0);
    if (outside('below')) {
      bars.unshift(`under ${format.number(bins!.edges[0])}: ${format.percent(bins!.below)}`);
    }
    if (outside('above')) {
      bars.push(`${format.number(bins!.edges.at(-1))} and over: ${format.percent(bins!.above)}`);
    }
    const found = await figure.locator('rect.hit').evaluateAll((all) =>
      all.map((rect) => rect.getAttribute('aria-label')),
    );
    expect(found).toEqual(bars);
    const summary = `median ${format.number(margin.quantiles['0.5'])}, mean ${format.number(margin.mean)}.`;
    await expect(figure.locator('svg')).toHaveAttribute('aria-label', new RegExp(summary.replaceAll('.', '\\.')));
  }
}

/** Compares every number of the signals on the page with a report. */
async function showsSignals(page: Page, report: Report) {
  const names = report.signals!;
  await expect(page.getByRole('heading', { name: 'Signals' })).toBeVisible();
  await showsLosses(page, report);

  for (const policy of report.policies) {
    const rows = page
      .getByRole('region', { name: 'Where do runs end?' })
      .getByRole('list', { name: policy.policy! })
      .getByRole('group');
    const wall = policy.signals!.wall!;
    await expect(rows).toHaveCount(wall.length);
    const found = await rows.evaluateAll((all) => all.map((r) => r.getAttribute('aria-label')));
    expect(found).toEqual(
      wall.map((row) => {
        const about = `Lost at ${names.progress}, ${policy.policy}, ${format.number(row.value)}`;
        if (row.share === null) return `${about}: none reached it`;
        return (
          `${about}: ${format.share(row.share, row.low!, row.high!)}; ` +
          `${format.count(row.reached)} reached it, ${format.count(row.stopped)} stopped there and lost`
        );
      }),
    );
  }

  if (report.campaign > 1) {
    await holds(
      page,
      'Runs from one win to the next',
      report.policies.map((policy) => {
        const waits = policy.signals!.waits!;
        return [
          policy.policy!,
          ...(['0.05', '0.25', '0.5', '0.75', '0.95'] as const).map((q) => {
            if (waits.count === 0) return '-';
            const runs = waits.quantiles[q];
            return runs === null ? `more than ${format.count(waits.longest)}` : format.count(runs);
          }),
        ];
      }),
    );
  } else {
    await expect(page.getByText('Set runs per player above 1 to see this.')).toBeVisible();
  }

  await holds(
    page,
    'Gaps between policies',
    report.gaps.map((gap) => [
      `${gap.policy} - ${gap.other}`,
      ...[
        [gap.win!, 100] as const,
        [gap.progress!, 1] as const,
      ].map(
        ([d, scale]) =>
          `${signed(d.difference * scale)} (${signed(d.low! * scale)} to ${signed(d.high! * scale)})`,
      ),
    ]),
  );

  const power = report.policies.map((p) => p.metrics.find((m) => m.metric === names.power)!);
  const levels = [...new Set(power.flatMap((m) => m.by.map((by) => Number(by.group))))];
  levels.sort((a, b) => a - b);
  await holds(
    page,
    'Power by level',
    levels.map((level) => [
      format.number(level),
      ...power.map((metric) => {
        const s = metric.by.find((by) => by.group === level);
        return format.mean(s?.mean ?? null, s?.low ?? null, s?.high ?? null, false);
      }),
    ]),
  );
  await expect(page.getByRole('link', { name: `See ${names.power} under Metrics` })).toBeVisible();
}

/** Compares a metric's table with a report. */
async function showsMetric(page: Page, report: Report, metric: string) {
  await page.getByRole('navigation', { name: 'Pages' }).getByText('Metrics').click();
  await page.getByRole('navigation', { name: 'Metrics' }).getByRole('button', { name: metric }).click();
  await expect(page.getByRole('heading', { level: 2, name: metric })).toBeVisible();
  const rows = page.getByRole('table', { name: 'Statistics' }).locator('tbody tr');
  await expect(rows).toHaveCount(report.policies.length);
  for (const [p, policy] of report.policies.entries()) {
    const found = policy.metrics.find((m) => m.metric === metric)!;
    const s = found.all;
    const q = s.quantiles;
    await expect(rows.nth(p).locator('th, td')).toHaveText([
      policy.policy!,
      format.count(s.count),
      format.mean(s.mean, s.low, s.high, found.type === 'boolean'),
      ...[s.sd, s.min, q['0.05'], q['0.25'], q['0.5'], q['0.75'], q['0.95'], s.max].map(format.number),
    ]);
  }
}

test('shows what mcb run prints for tower', async ({ page }) => {
  await open(page, example('tower'));
  await expect(page.getByText('Nothing has been run yet.')).toBeVisible();
  const settings = { runs: 2000, campaign: 20, seed: 7 };
  await run(page, settings);
  await expect(result(page)).toContainText('2,000 runs of each policy, campaigns of 20, seed 7');
  const report = printed(example('tower'), settings);
  await showsOutcomes(page, report);
  await showsSignals(page, report);
  await page.getByRole('link', { name: 'See fight_margin under Metrics' }).click();
  await expect(page.getByRole('heading', { level: 2, name: 'fight_margin' })).toBeVisible();
  await page.goBack();
  await showsMetric(page, report, 'fight_margin');
  await expect(page.getByRole('region', { name: 'Compared' })).toBeVisible();
});

test('shows what its own program prints for balatro', async ({ page }) => {
  await open(page, example('balatro'), MCB_BALATRO);
  const settings = { runs: 200, campaign: 1, seed: 3 };
  await run(page, settings);
  await expect(result(page)).toContainText('seed 3');
  const report = printed(example('balatro'), settings, MCB_BALATRO);
  await showsOutcomes(page, report);
  await showsSignals(page, report);
  await showsMetric(page, report, 'hand_score');
});

test('cancels a run and keeps the result before it', async ({ page }) => {
  await open(page, example('tower'));
  await run(page, { runs: 100 });
  await expect(result(page)).toContainText('100 runs');
  await run(page, { runs: 1_000_000_000_000 });
  await expect(page.getByRole('progressbar')).toBeAttached();
  await expect(page.getByText(/^Previous result, /)).toContainText('100 runs');
  await page.getByRole('button', { name: 'Cancel' }).click();
  await expect(page.getByText('The last run was cancelled.')).toBeVisible();
  await expect(page.getByRole('progressbar')).not.toBeAttached();
  await expect(result(page)).toContainText('100 runs');
  await expect(page.getByRole('button', { name: 'Run' })).toBeEnabled();
});

test('explains settings and shows what the server refuses', async ({ page }) => {
  await open(page, example('tower'), MCB, '#/overview?policy=nobody');
  await page.getByLabel('Runs', { exact: true }).fill('0');
  await expect(page.getByText(/^A whole number from 1 /)).toBeVisible();
  await expect(page.getByRole('button', { name: 'Run' })).toBeDisabled();
  // A policy that the project does not have.
  await run(page, { runs: 10 });
  await expect(page.getByRole('alert')).toContainText('nobody');

  // A job that another page started.
  await page.goto(`${server!.url}/`);
  await expect(page.getByRole('button', { name: 'Run' })).toBeEnabled();
  const started = await page.request.post(`${server!.url}/api/jobs`, {
    data: { kind: 'run', runs: 1_000_000_000_000 },
  });
  expect(started.status()).toBe(201);
  await page.getByRole('button', { name: 'Run' }).click();
  await expect(page.getByRole('alert')).toContainText('another job is running');
  await expect(page.getByRole('progressbar')).toBeAttached();
  await page.getByRole('button', { name: 'Cancel' }).click();
  await expect(page.getByRole('button', { name: 'Run' })).toBeEnabled();
});

test('shows mistakes in the files and that results are out of date', async ({ page }) => {
  const project = mkdtempSync(join(tmpdir(), 'mcbuilder-e2e-'));
  try {
    cpSync(example('tower'), project, { recursive: true });
    await open(page, project);
    await run(page, { runs: 100 });
    await expect(result(page)).toBeVisible();
    const stale = page.getByText('Out of date: the files have changed.');
    await expect(stale).toBeHidden();

    const file = join(project, 'project.yaml');
    const good = readFileSync(file, 'utf8');
    writeFileSync(file, 'version: [\n');
    await expect(page.getByText('The project has mistakes')).toBeVisible();
    await expect(page.getByRole('listitem').filter({ hasText: /^project\.yaml:\d+/ })).not.toHaveCount(0);
    await expect(page.getByRole('button', { name: 'Run' })).toBeHidden();
    await expect(stale).toBeVisible();
    await expect(page.getByRole('heading', { name: 'Outcomes' })).toBeVisible();

    writeFileSync(file, good);
    appendFileSync(file, '# changed\n');
    await expect(page.getByText('The project has mistakes')).toBeHidden();
    await expect(page.getByRole('button', { name: 'Run' })).toBeEnabled();
    await expect(stale).toBeVisible();
    await page.getByRole('button', { name: 'Run' }).click();
    await expect(stale).toBeHidden();
  } finally {
    await server?.stop();
    rmSync(project, { recursive: true, force: true });
  }
});

test('keeps the result and the choices over a reload, and goes back', async ({ page }) => {
  await open(page, example('tower'));
  await run(page, { runs: 500, campaign: 5, seed: 9 });
  await expect(result(page)).toContainText('seed 9');
  await page.getByRole('navigation', { name: 'Pages' }).getByText('Metrics').click();
  await page.getByRole('navigation', { name: 'Metrics' }).getByRole('button', { name: 'fight_margin' }).click();
  await page.getByLabel('Recordings').selectOption({ label: '3' });
  await page.reload();
  await expect(result(page)).toContainText('500 runs of each policy, campaigns of 5, seed 9');
  await expect(page.getByLabel('Runs', { exact: true })).toHaveValue('500');
  await expect(page.getByLabel('Runs per player')).toHaveValue('5');
  await expect(page.getByLabel('Seed')).toHaveValue('9');
  await expect(page.getByRole('heading', { level: 2, name: 'fight_margin' })).toBeVisible();
  await expect(page.getByLabel('Recordings')).toHaveValue('group:3');
  await page.goBack();
  await expect(page.getByLabel('Recordings')).toHaveValue('all');
});

test('says when the server cannot be reached, and recovers', async ({ page }) => {
  await open(page, example('tower'));
  await run(page, { runs: 100 });
  await expect(result(page)).toBeVisible();
  const port = Number(new URL(server!.url).port);
  await server!.stop();
  await expect(page.getByText('Cannot reach the server.')).toBeVisible();
  await expect(page.getByRole('button', { name: 'Run' })).toBeDisabled();
  await expect(result(page)).toBeVisible();
  server = await serve(example('tower'), MCB, port);
  await expect(page.getByText('Cannot reach the server.')).toBeHidden();
  await expect(page.getByRole('button', { name: 'Run' })).toBeEnabled();
});

/** What the console and the page's policy complain about. */
async function complaints(page: Page) {
  const found: string[] = [];
  page.on('console', (message) => message.type() === 'error' && found.push(message.text()));
  page.on('pageerror', (error) => found.push(error.message));
  await page.exposeFunction('violated', (what: string) => found.push(what));
  await page.addInitScript(() => {
    document.addEventListener('securitypolicyviolation', (event) => {
      const report = window as unknown as { violated: (what: string) => void };
      report.violated(`${event.violatedDirective} ${event.blockedURI}`);
    });
  });
  return found;
}

test('draws in light and in dark without complaint', async ({ page }) => {
  const found = await complaints(page);
  await open(page, example('tower'));
  await run(page, { runs: 500 });
  await expect(result(page)).toBeVisible();
  const colour = (selector: string, property: 'backgroundColor' | 'fill') =>
    page
      .locator(selector)
      .first()
      .evaluate((element, p) => getComputedStyle(element)[p], property);
  const seen: string[] = [];
  for (const scheme of ['Light', 'Dark']) {
    await page.getByRole('navigation', { name: 'Pages' }).getByText('Overview').click();
    await page.getByRole('radiogroup').getByText(scheme).click();
    const background = await colour('body', 'backgroundColor');
    const bar = await colour('.share-bar', 'backgroundColor');
    expect(bar).not.toBe(background);
    await page.getByRole('navigation', { name: 'Pages' }).getByText('Metrics').click();
    const mark = await colour('path.data', 'fill');
    expect(mark).toBe(bar);
    seen.push(`${background} ${bar}`);
  }
  expect(seen[0]).not.toBe(seen[1]);
  expect(found).toEqual([]);
});

test('does not scroll sideways on a narrow screen', async ({ page }) => {
  await page.setViewportSize({ width: 380, height: 800 });
  await open(page, example('balatro'), MCB_BALATRO);
  await run(page, { runs: 100, campaign: 4 });
  await expect(result(page)).toBeVisible();
  const overflow = () =>
    page.evaluate(() => document.documentElement.scrollWidth - document.documentElement.clientWidth);
  expect(await overflow()).toBe(0);
  await page.getByRole('navigation', { name: 'Pages' }).getByText('Metrics').click();
  for (const metric of ['hand_score', 'saw_rare', 'gold_before']) {
    await page.getByLabel('Metric', { exact: true }).selectOption(metric);
    await expect(page.getByRole('heading', { level: 2, name: metric })).toBeVisible();
    const table = page.getByRole('button', { name: 'Show table' });
    if (await table.isVisible()) await table.click();
    expect(await overflow()).toBe(0);
  }
});

const pages = (page: Page) => page.getByRole('navigation', { name: 'Pages' });

async function test_options(page: Page, settings: { runs: number; seed?: number }) {
  await page.getByLabel('Runs', { exact: true }).fill(`${settings.runs}`);
  await page.getByLabel('Seed').fill(`${settings.seed ?? 1}`);
  await page.getByRole('button', { name: 'Test the options' }).click();
}

/** Compares every number on the Choices page with a report. */
async function showsOptions(page: Page, report: OptionsReport) {
  const nodes = report.policies[0]!.choices.map((c) => c.node);
  const list = page.getByRole('navigation', { name: 'Choice nodes' }).getByRole('button');
  await expect(list).toHaveText(nodes);
  for (const node of nodes) {
    await list.filter({ hasText: node }).click();
    await expect(page.getByRole('heading', { level: 2, name: node })).toBeVisible();
    for (const [m, measure] of report.measures.entries()) {
      await page.getByLabel('Measure').selectOption(measure.measure);
      const boolean = measure.type === 'boolean';
      for (const policy of report.policies) {
        const choice = policy.choices.find((c) => c.node === node)!;
        const own = choice.own[m]!;
        const line =
          `Reached by ${format.count(choice.runs)} runs, ${format.count(choice.visits)} visits, ` +
          `${format.count(choice.open)} with at least two options. ${format.count(choice.tests)} tests. ` +
          `The policy's own choice gave ${measure.measure} ` +
          `${format.mean(own.mean, own.low, own.high, boolean)}.`;
        await expect(page.getByText(line, { exact: true }).first()).toBeVisible();
        await holds(
          page,
          `Options, ${policy.policy}`,
          choice.options.map((o) => {
            const r = o.results[m];
            return [
              o.option ?? '(pass)',
              format.percent(o.available / choice.visits),
              format.percent(o.taken / o.available),
              format.count(o.tests),
              format.percent(o.own),
              r ? format.mean(r.mean, r.low, r.high, boolean) : '-',
              r ? format.difference(r.difference, boolean ? 100 : 1) : '-',
              '',
              r ? format.percent(r.highest) : '-',
            ];
          }),
        );
      }
    }
  }
}

test('shows what mcb options prints for tower, and keeps both results', async ({ page }) => {
  await open(page, example('tower'), MCB, '#/choices');
  await expect(page.getByText('Nothing has been tested yet.')).toBeVisible();
  await pages(page).getByText('Overview').click();
  await expect(page.getByRole('button', { name: 'Run', exact: true })).toBeVisible();
  await run(page, { runs: 700, seed: 5 });
  await expect(result(page)).toContainText('700 runs of each policy, seed 5');

  // The counts of that run, before any test.
  await pages(page).getByText('Choices').click();
  await expect(page.getByText(/Press Test the options/)).toBeVisible();
  const counts = printed(example('tower'), { runs: 700, seed: 5, campaign: 1 });
  for (const policy of counts.policies) {
    const choice = policy.choices[0]!;
    await holds(
      page,
      `Options, ${policy.policy}`,
      choice.options.map((o) => [
        o.option ?? '(pass)',
        format.percent(o.available / choice.visits),
        format.percent(o.taken / o.available),
      ]),
    );
  }

  await expect(page.getByLabel('Runs', { exact: true })).toHaveValue('10000');
  await test_options(page, { runs: 600, seed: 5 });
  await expect(result(page)).toContainText('600 runs of each policy, seed 5');
  const report = printedOptions(example('tower'), { runs: 600, seed: 5, campaign: 1 });
  await showsOptions(page, report);

  // Sorted by difference, largest first.
  await page.getByText('By difference').click();
  const table = page.getByRole('table', { name: 'Options, big_spender' });
  const choice = report.policies[1]!.choices.at(-1)!;
  const last = report.measures.length - 1;
  const difference = (name: string) =>
    choice.options.find((o) => (o.option ?? '(pass)') === name)!.results[last]!.difference.difference;
  const shown = (await table.locator('tbody th').allTextContents()).map(difference);
  expect(shown).toEqual([...shown].sort((a, b) => b - a));

  // The address keeps the node and the measure over a reload.
  await page.reload();
  await expect(page.getByRole('heading', { level: 2, name: choice.node })).toBeVisible();
  await expect(page.getByLabel('Measure')).toHaveValue(report.measures[last]!.measure);
  await expect(result(page)).toContainText('600 runs');
  await expect(page.getByLabel('Runs', { exact: true })).toHaveValue('600');
  await pages(page).getByText('Overview').click();
  await expect(result(page)).toContainText('700 runs');
  await expect(page.getByLabel('Runs', { exact: true })).toHaveValue('700');
  await showsOutcomes(page, counts);
});

test('shows what its own program prints for the options of balatro', async ({ page }) => {
  await open(page, example('balatro'), MCB_BALATRO, '#/choices?policy=random&policy=saver');
  await test_options(page, { runs: 40, seed: 3 });
  await expect(result(page)).toContainText('seed 3');
  const all = printedOptions(example('balatro'), { runs: 40, seed: 3, campaign: 1 }, MCB_BALATRO);
  const report = {
    ...all,
    policies: all.policies.filter((p) => p.policy === 'random' || p.policy === 'saver'),
  };
  await showsOptions(page, report);

  await page.setViewportSize({ width: 380, height: 800 });
  const overflow = () =>
    page.evaluate(() => document.documentElement.scrollWidth - document.documentElement.clientWidth);
  await page.getByLabel('Choice node', { exact: true }).selectOption('shop.buy');
  await expect(page.getByRole('heading', { level: 2, name: 'shop.buy' })).toBeVisible();
  expect(await overflow()).toBe(0);
  const point = page.getByRole('table', { name: 'Options, saver' }).getByRole('img').first();
  await point.focus();
  await expect(page.getByRole('tooltip')).toContainText('saver');
});

async function rank_combos(page: Page, settings: { runs: number; seed?: number; measure?: string }) {
  await page.getByLabel('Runs', { exact: true }).fill(`${settings.runs}`);
  await page.getByLabel('Seed').fill(`${settings.seed ?? 1}`);
  if (settings.measure !== undefined) {
    await page.getByLabel('Measure').selectOption(settings.measure);
  }
  await page.getByRole('button', { name: 'Rank the combos' }).click();
}

/** Compares every number on the Combos page with a report. */
async function showsCombos(page: Page, report: CombosReport) {
  const { measure, type } = report.measure;
  const boolean = type === 'boolean';
  const scale = boolean ? 100 : 1;
  await expect(
    page.getByRole('heading', { level: 2, name: `Pairs of items by ${measure}` }),
  ).toBeVisible();
  const counts = `${format.count(report.items.length)} items tried, ${format.count(report.tried)} pairs`;
  await expect(page.getByText(counts)).toBeVisible();
  for (const policy of report.policies) {
    const normal = policy.normal!;
    let line = `Normal ${measure} ${format.mean(normal.mean, normal.low, normal.high, boolean)}`;
    if (policy.granted < report.runs) line += `. ${format.count(policy.granted)} runs got the items`;
    line += '.';
    const miss = policy.could_miss;
    if (miss !== null) {
      line += ` Screening could miss combos up to ${signed(miss.above * scale)}`;
      if (miss.below !== null) line += `, and down to ${signed(miss.below * scale)}`;
      if (boolean) line += ' points';
      line += '.';
    }
    await expect(page.getByText(line, { exact: true }).first()).toBeVisible();
    if (report.screen > 0) {
      const high = Math.ceil(report.top / 2);
      const ends = `the ${high} highest and ${report.top - high} lowest measured again.`;
      await expect(page.getByText(ends)).toBeVisible();
    }
    await holds(
      page,
      `Pairs, ${policy.policy}`,
      policy.pairs.map((pair) => [
        pair.items.join(' + '),
        format.difference(pair.combo!, scale),
        '',
        signed(pair.alone![0].difference * scale),
        signed(pair.alone![1].difference * scale),
        signed(pair.both!.difference * scale),
        format.percent(pair.held.share),
      ]),
    );
  }
}

test('shows what mcb combos prints for tower, and keeps all three results', async ({ page }) => {
  await open(page, example('tower'));
  await run(page, { runs: 700, seed: 5 });
  await expect(result(page)).toContainText('700 runs of each policy, seed 5');
  await pages(page).getByText('Choices').click();
  await expect(page.getByLabel('Runs', { exact: true })).toHaveValue('10000');
  await test_options(page, { runs: 300, seed: 6 });
  await expect(result(page)).toContainText('300 runs of each policy, seed 6');

  await pages(page).getByText('Combos').click();
  await expect(page.getByText(/No combos have been ranked yet/)).toBeVisible();
  await expect(page.getByLabel('Runs', { exact: true })).toHaveValue('20000');
  await expect(page.getByLabel('Runs per player')).toHaveCount(0);
  await expect(page.getByLabel('Measure')).toHaveValue('win');
  await rank_combos(page, { runs: 800, seed: 7 });
  await expect(result(page)).toContainText('800 runs of each policy, seed 7');
  const won = printedCombos(example('tower'), { runs: 800, seed: 7 });
  await showsCombos(page, won);

  // Choosing another measure changes nothing until the combos are ranked again.
  await page.getByLabel('Measure').selectOption('floor_reached');
  await showsCombos(page, won);
  await rank_combos(page, { runs: 500, seed: 8, measure: 'floor_reached' });
  await expect(result(page)).toContainText('500 runs of each policy, seed 8');
  const climbed = printedCombos(example('tower'), { runs: 500, seed: 8, measure: 'floor_reached' });
  await showsCombos(page, climbed);

  await page.reload();
  await expect(result(page)).toContainText('500 runs');
  await expect(page.getByLabel('Measure')).toHaveValue('floor_reached');
  await expect(page.getByLabel('Runs', { exact: true })).toHaveValue('500');
  await showsCombos(page, climbed);
  await pages(page).getByText('Choices').click();
  await expect(result(page)).toContainText('300 runs');
  await expect(page.getByLabel('Runs per player')).toHaveValue('1');
  await pages(page).getByText('Overview').click();
  await expect(result(page)).toContainText('700 runs');
  await showsOutcomes(page, printed(example('tower'), { runs: 700, seed: 5, campaign: 1 }));
});

test('shows what its own program prints for the combos of balatro', async ({ page }) => {
  // Every pair of jokers is screened, by the server and again by the command,
  // with fewer runs than the page asks for, so that a small machine keeps up.
  test.slow();
  const screen = 200;
  await page.route('**/api/jobs', async (route) => {
    const request = route.request();
    if (request.method() !== 'POST') return route.fallback();
    await route.fallback({ postData: JSON.stringify({ ...request.postDataJSON(), screen }) });
  });
  await open(page, example('balatro'), MCB_BALATRO, '#/combos?policy=random');
  await expect(page.getByLabel('Measure')).toHaveValue('blinds_beaten');
  await rank_combos(page, { runs: 100, seed: 3 });
  await expect(result(page)).toContainText('seed 3', { timeout: 90_000 });
  const settings = { runs: 100, seed: 3, policies: ['random'], screen };
  await expect(page.getByText(`All were tried with ${screen} runs`, { exact: false })).toBeVisible();
  await showsCombos(page, printedCombos(example('balatro'), settings, MCB_BALATRO));

  await page.setViewportSize({ width: 380, height: 800 });
  const overflow = await page.evaluate(
    () => document.documentElement.scrollWidth - document.documentElement.clientWidth,
  );
  expect(overflow).toBe(0);
  await page.getByRole('table', { name: 'Pairs, random' }).getByRole('img').last().focus();
  await expect(page.getByRole('tooltip')).toContainText('random: combo');
});

