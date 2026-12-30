import { appendFileSync, cpSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { expect, test, type Locator, type Page } from '@playwright/test';
import * as format from '../src/lib/format.ts';
import { basisText, described, interval, pathText, takes, unsolvedText } from '../src/lib/tree.ts';
import {
  example,
  MCB,
  MCB_BALATRO,
  printedTree,
  serve,
  type PrintedNode,
  type Server,
} from './server.ts';

let server: Server | null = null;

async function open(page: Page, project: string, program = MCB, at = '#/tree') {
  server = await serve(project, program);
  await page.goto(`${server.url}/${at}`);
}

/** The errors and warnings of the page. A development build of React reports its mistakes here. */
let complaints: string[] = [];

test.beforeEach(({ page }) => {
  complaints = [];
  page.on('console', (message) => {
    // A refused request is logged by the browser, and some tests expect one.
    if (message.text().startsWith('Failed to load resource')) return;
    if (['error', 'warning'].includes(message.type())) complaints.push(message.text());
  });
  page.on('pageerror', (error) => complaints.push(error.message));
});

test.afterEach(async () => {
  await server?.stop();
  server = null;
  expect(complaints).toEqual([]);
});

const result = (page: Page) => page.getByText(/^Result: /);

async function make(page: Page, runs: number) {
  await page.getByLabel('Runs', { exact: true }).fill(`${runs}`);
  await page.getByRole('button', { name: 'Make the tree' }).click();
  await expect(result(page)).toContainText(`${format.count(runs)} runs`);
}

/** Adds or takes away one of the choices of a setting. */
async function toggle(page: Page, setting: 'Policies' | 'Unfold', name: string) {
  // Its pills can cover the field itself, so it is opened from the keyboard.
  const field = page.getByRole('combobox', { name: setting });
  await field.focus();
  await field.press('ArrowDown');
  await page.getByRole('option', { name, exact: true }).click();
  await page.keyboard.press('Escape');
}

/** The lines of a level, without those of ways not taken. */
const items = (page: Page, level: number) =>
  page.locator(`[role="treeitem"][aria-level="${level}"]:not(.untaken)`);

/** Chooses a line by its first step, away from its buttons, which can lie under its middle. */
const select = (line: Locator) => line.locator('.chain .step').first().click();

/** The name that each line of a node's children has. */
function names(node: PrintedNode, runs: number): string[] {
  return node.children
    .filter((child) => child.shown)
    .map((child) =>
      [
        pathText(child.chain),
        ...node.policies.map((policy, i) => {
          const { step, here, exact } = child.policies[i]!;
          return described(policy.policy, step, here, policy.here.runs, exact);
        }),
      ].join('; '),
    )
    .map((name) => (runs > 0 ? name : ''));
}

const labels = (lines: Locator) =>
  lines.evaluateAll((all) => all.map((line) => line.getAttribute('aria-label')));

/** The cells of a line as they are seen, against what is printed. */
async function showsCells(line: Locator, node: PrintedNode, child: number) {
  const cells = line.locator('.node-cell');
  await expect(cells).toHaveCount(node.policies.length);
  for (const [i] of node.policies.entries()) {
    const { step, here } = node.children[child]!.policies[i]!;
    await expect(cells.nth(i)).toHaveText(
      takes(step) ? `${format.percent(step.share)}${format.percent(here.share)} of all` : 'not taken',
    );
  }
}

/** The rows of a table of the side panel. */
const rowsOf = (page: Page, table: string) =>
  page.getByRole('table', { name: table, exact: true }).locator('tbody tr');

/** Compares the side panel with a line and the node that it opens. */
async function showsPanel(
  page: Page,
  parent: PrintedNode,
  child: number,
  node: PrintedNode,
  runs: number,
) {
  const counted = (c: { share: number; low: number; high: number; runs: number }, of: number) =>
    `${interval(c)}${format.count(c.runs)} of ${format.count(of)}`;
  const names = node.policies.map((p) => p.policy!);
  const numbers = parent.children[child]!.policies;
  await holds(page, 'How likely', names, [
    [
      'This step',
      numbers.map(({ step }, i) => counted(step!, parent.policies[i]!.here.runs)),
    ],
    ['Getting here', numbers.map(({ here }) => counted(here, runs))],
  ]);
  const follows = node.policies.map((p) => p.follows!);
  await holds(
    page,
    'Outcomes',
    names,
    follows[0]!.outcomes.map((outcome, o) => [
      format.outcomeName(outcome.outcome),
      follows.map((f) => {
        const found = f.outcomes[o]!;
        return format.share(found.share, found.low, found.high);
      }),
    ]),
  );
  // The progress signal is first.
  const metrics = follows[0]!.metrics
    .map((metric, m) => ({ metric: metric.metric, m }))
    .sort((a, b) => Number(b.metric === 'blinds_beaten') - Number(a.metric === 'blinds_beaten'));
  await holds(
    page,
    'Metrics',
    names,
    metrics.map(({ metric, m }) => [
      metric,
      follows.map((f) => {
        const found = f.metrics[m]!;
        return format.mean(found.mean, found.low, found.high, found.type === 'boolean');
      }),
    ]),
  );
  await holds(
    page,
    'Ends',
    names,
    follows[0]!.ends.map((end, e) => [
      end.node,
      follows.map((f) => {
        const found = f.ends[e]!;
        return format.share(found.share, found.low, found.high);
      }),
    ]),
  );
  await expect(rowsOf(page, 'Gaps between policies')).toHaveText(
    node.gaps.flatMap((gap) => [
      `${gap.policy} less ${gap.other}`,
      `Getting here, points${format.difference(gap.here!, 100)}`,
      `Win, points${format.difference(gap.win!, 100)}`,
      `blinds_beaten${format.difference(gap.progress!, 1)}`,
    ]),
    { useInnerText: false },
  );
}

/** Compares a table of the panel: each thing, then each policy's row of it. */
async function holds(page: Page, table: string, policies: string[], things: [string, string[]][]) {
  await expect(rowsOf(page, table)).toHaveText(
    things.flatMap(([name, values]) => [name, ...policies.map((p, i) => `${p}${values[i]}`)]),
  );
}

/** That no table of the panel is wider than the room it has. */
async function fits(page: Page) {
  const panel = page.getByRole('complementary', { name: 'The line looked at' });
  await expect(panel.getByRole('table', { name: 'Variables' })).toBeVisible();
  const wider = await panel.evaluate((aside) =>
    [aside, ...aside.querySelectorAll('table')]
      .filter((e) => {
        const room = e === aside ? e.clientWidth : e.parentElement!.clientWidth;
        return e.scrollWidth > room || e.getBoundingClientRect().right > innerWidth;
      })
      .map((e) => e.getAttribute('aria-label')),
  );
  expect(wider).toEqual([]);
}

/** The colour of each policy's bar in the first line. */
const barColours = (page: Page) =>
  items(page, 1)
    .nth(1)
    .locator('.node-bar')
    .evaluateAll((all) => all.map((bar) => getComputedStyle(bar).backgroundColor));

const two = ['random', 'informed'];

test('shows what mcb tree prints for balatro, and keeps colours and open lines', async ({
  page,
}) => {
  const settings = { seed: 1, runs: 2000, policies: two };
  await open(page, example('balatro'), MCB_BALATRO, '#/tree?policy=random&policy=informed');
  await make(page, settings.runs);
  const root = printedTree(example('balatro'), settings, MCB_BALATRO).node;

  // The root's children are the lines of the first level, after the start.
  const first = items(page, 1);
  await expect(first).toHaveCount(names(root, settings.runs).length + 1);
  expect((await labels(first)).slice(1)).toEqual(names(root, settings.runs));
  for (const [i] of root.children.filter((c) => c.shown).entries()) {
    await showsCells(first.nth(i + 1), root, i);
  }

  // Three levels down the likeliest path, which is the first line of each.
  let node = root;
  let path = [...root.path, ...root.chain];
  let parent = root;
  for (let level = 1; level <= 3; level++) {
    const line = items(page, level).nth(level === 1 ? 1 : 0);
    await line.getByRole('button', { name: 'Open' }).click();
    path = [...path, ...node.children[0]!.chain];
    parent = node;
    node = printedTree(
      example('balatro'),
      { ...settings, open: pathText(path) },
      MCB_BALATRO,
    ).node;
    await expect(items(page, level + 1)).toHaveCount(names(node, settings.runs).length);
    expect(await labels(items(page, level + 1))).toEqual(names(node, settings.runs));
  }
  await showsCells(items(page, 4).first(), node, 0);
  await select(items(page, 3).first());
  await expect(items(page, 3).first()).toHaveAttribute('aria-selected', 'true');
  await expect(page.getByLabel('Path', { exact: true })).toHaveText(pathText(path));
  await showsPanel(page, parent, 0, node, settings.runs);
  await fits(page);

  // Another policy between the two, which keep their colours.
  const colours = ['rgb(37, 125, 224)', 'rgb(0, 138, 23)'];
  expect(await barColours(page)).toEqual(colours);
  const opened = () => page.locator('[role="treeitem"][aria-expanded="true"]').count();
  await toggle(page, 'Policies', 'spender');
  await make(page, settings.runs);
  await expect(result(page)).toContainText('random, spender, informed');
  await expect(items(page, 4)).not.toHaveCount(0);
  expect(await barColours(page)).toEqual([colours[0], 'rgb(244, 114, 48)', colours[1]]);
  expect(await opened()).toBe(3);
  await expect(page.getByText(/no longer occur/)).toBeHidden();
  await fits(page);
  const wide = page.viewportSize()!;
  await page.setViewportSize({ width: 380, height: wide.height });
  await fits(page);
  await page.setViewportSize(wide);

  await toggle(page, 'Policies', 'spender');
  await make(page, settings.runs);
  await expect(result(page)).not.toContainText('spender');
  await expect(items(page, 4)).not.toHaveCount(0);
  expect(await barColours(page)).toEqual(colours);
  expect(await opened()).toBe(3);

  // Dark has its own colours, and no text is in any of them.
  await page.getByRole('radiogroup', { name: 'Colours' }).getByText('Dark').click();
  expect(await barColours(page)).toEqual(['rgb(51, 140, 237)', 'rgb(10, 172, 35)']);
  const series = await page.evaluate(() => {
    const probe = document.body.appendChild(document.createElement('span'));
    const found = Array.from({ length: 8 }, (_, i) => {
      probe.style.color = `var(--series-${i + 1})`;
      return getComputedStyle(probe).color;
    });
    probe.remove();
    return found;
  });
  const texts = await page.locator('main').evaluate((main) =>
    [...main.querySelectorAll('*')]
      .filter((e) => [...e.childNodes].some((n) => n.nodeType === 3 && n.textContent!.trim()))
      .map((e) => getComputedStyle(e).color),
  );
  expect(texts.length).toBeGreaterThan(50);
  expect(texts.filter((colour) => series.includes(colour))).toEqual([]);
});

test('unfolds a subgraph of balatro', async ({ page }) => {
  const settings = { seed: 1, runs: 500, policies: two };
  await open(page, example('balatro'), MCB_BALATRO, '#/tree?policy=random&policy=informed');
  await make(page, settings.runs);
  // A call with one way on is no step, so only the round has a button.
  await items(page, 1).nth(1).getByRole('button', { name: 'Unfold round' }).first().click();
  await expect(result(page)).toContainText('unfolded round');
  const round = printedTree(example('balatro'), { ...settings, unfold: ['round'] }, MCB_BALATRO);
  await expect(items(page, 1)).toHaveCount(names(round.node, settings.runs).length + 1);
  expect((await labels(items(page, 1))).slice(1)).toEqual(names(round.node, settings.runs));

  await toggle(page, 'Unfold', 'round');
  await toggle(page, 'Unfold', 'shop');
  await page.getByRole('button', { name: 'Make the tree' }).click();
  await expect(result(page)).toContainText('unfolded shop');
  const unfolded = { ...settings, unfold: ['shop'] };
  const root = printedTree(example('balatro'), unfolded, MCB_BALATRO).node;
  await expect(items(page, 1)).toHaveCount(names(root, settings.runs).length + 1);
  await items(page, 1).nth(1).getByRole('button', { name: 'Open' }).click();
  const path = pathText(root.children[0]!.chain);
  const node = printedTree(example('balatro'), { ...unfolded, open: path }, MCB_BALATRO).node;
  await expect(items(page, 2)).toHaveCount(names(node, settings.runs).length);
  expect(await labels(items(page, 2))).toEqual(names(node, settings.runs));
  expect((await labels(items(page, 2)))[0]).toMatch(/^shop\./);
});

test('is walked by keyboard, and lists the others, on tower', async ({ page }) => {
  const settings = { seed: 1, runs: 2000, unfold: ['shop'] };
  await open(page, example('tower'), MCB, '#/tree?policy=&unfold=shop');
  await make(page, settings.runs);
  const paths: string[] = [];
  let node = printedTree(example('tower'), settings).node;
  // Down the first lines, until a node does not show all its children.
  const chosen: number[] = [];
  while (node.others.children === 0 && chosen.length < 6) {
    const next = node.children.findIndex((child) => child.shown && !child.leaf);
    chosen.push(next);
    paths.push(pathText(node.children[next]!.chain));
    node = printedTree(example('tower'), { ...settings, open: paths.join(' > ') }).node;
  }
  expect(node.others.children).toBeGreaterThan(1);

  const focused = page.locator('[role="treeitem"]:focus');
  await items(page, 1).first().focus();
  await expect(focused).toHaveAccessibleName('Start');
  for (const [depth, next] of chosen.entries()) {
    await page.keyboard.press('ArrowDown');
    // Past the lines before it, which are closed.
    for (let i = 0; i < next; i++) await page.keyboard.press('ArrowDown');
    await expect(focused).toHaveAttribute('aria-expanded', 'false');
    await page.keyboard.press('ArrowRight');
    await expect(focused).toHaveAttribute('aria-expanded', 'true');
    await expect(items(page, depth + 2)).not.toHaveCount(0);
  }
  const level = chosen.length + 1;
  const shown = node.children.filter((child) => child.shown).length;
  await expect(items(page, level)).toHaveCount(shown + 1);
  const others = items(page, level).last();
  await expect(others).toHaveAccessibleName(new RegExp(`^${node.others.children} others, `));
  await others.focus();
  await page.keyboard.press('ArrowRight');
  await expect(items(page, level + 1)).toHaveCount(node.children.length - shown);
  const listed = (await labels(items(page, level + 1))).map((label) => label!.split('; ')[0]);
  expect(listed).toEqual(node.children.slice(shown).map((child) => pathText(child.chain)));
  await page.keyboard.press('ArrowRight');
  await expect(focused).toHaveAttribute('aria-level', `${level + 1}`);
  await page.keyboard.press('ArrowLeft');
  await expect(focused).toHaveAccessibleName(new RegExp(`^${node.others.children} others, `));
  await page.keyboard.press('ArrowLeft');
  await expect(items(page, level + 1)).toHaveCount(0);

  // Enter chooses the line, and left goes to the parent and then closes it.
  await page.keyboard.press('ArrowUp');
  await page.keyboard.press('Enter');
  await expect(focused).toHaveAttribute('aria-selected', 'true');
  await page.keyboard.press('ArrowLeft');
  await expect(focused).toHaveAttribute('aria-level', `${level - 1}`);
  await page.keyboard.press('ArrowLeft');
  await expect(items(page, level)).toHaveCount(0);

  const leaf = page.locator('[role="treeitem"]').filter({ hasText: 'lose: loss' }).last();
  await expect(leaf).not.toHaveAttribute('aria-expanded');
  await expect(leaf.getByRole('button', { name: 'Open' })).toHaveCount(0);
});

test('makes the same tree with more runs, open as before, on tower', async ({ page }) => {
  await open(page, example('tower'), MCB, '#/tree?policy=');
  await make(page, 1000);
  await items(page, 1).nth(1).getByRole('button', { name: 'Open' }).click();
  await items(page, 2).first().getByRole('button', { name: 'Open' }).click();
  await expect(items(page, 3)).not.toHaveCount(0);
  await select(items(page, 3).first());
  /** The chains of the lines that are open, and of the one chosen. */
  const view = () =>
    page.locator('[role="treeitem"]').evaluateAll((all) => {
      const chain = (e: Element) => e.getAttribute('aria-label')!.split('; ')[0]!;
      return {
        open: all.filter((e) => e.getAttribute('aria-expanded') === 'true').map(chain),
        chosen: all.filter((e) => e.getAttribute('aria-selected') === 'true').map(chain),
      };
    });
  const before = await view();
  expect([before.open.length, before.chosen.length]).toEqual([2, 1]);
  const path = await page.getByLabel('Path', { exact: true }).textContent();

  await page.getByRole('button', { name: 'More runs' }).click();
  await expect(result(page)).toContainText('10,000 runs');
  await expect(page.getByLabel('Runs', { exact: true })).toHaveValue('10000');
  await expect(items(page, 3)).not.toHaveCount(0);
  await expect.poll(view).toEqual(before);
  await expect(page.getByLabel('Path', { exact: true })).toHaveText(path!);
  await expect(page.getByText(/no longer occur/)).toBeHidden();
  // The first line below the second one opened, which is the one chosen.
  const above = before.open.join(' > ');
  const node = printedTree(example('tower'), { seed: 1, runs: 10_000, open: above }).node;
  await showsCells(items(page, 3).first(), node, 0);
});

test('marks a tree of files that have changed as out of date', async ({ page }) => {
  const project = mkdtempSync(join(tmpdir(), 'mcbuilder-e2e-'));
  try {
    cpSync(example('tower'), project, { recursive: true });
    await open(page, project);
    await make(page, 100);
    const stale = page.getByText('Out of date: the files have changed.');
    await expect(stale).toBeHidden();
    appendFileSync(join(project, 'project.yaml'), '# changed\n');
    await expect(stale).toBeVisible();
    // The tree is of the files as they were, and can still be opened.
    await items(page, 1).nth(1).getByRole('button', { name: 'Open' }).click();
    await expect(items(page, 2)).not.toHaveCount(0);
    await page.getByRole('button', { name: 'Make the tree' }).click();
    await expect(stale).toBeHidden();
    await expect(items(page, 2)).not.toHaveCount(0);
  } finally {
    await server?.stop();
    server = null;
    rmSync(project, { recursive: true, force: true });
  }
});

const basisNote = (page: Page) => page.getByRole('note', { name: 'Exact numbers' });

/** The lines under the heading of the panel, as `mcb tree --json` has them. */
async function showsBasis(page: Page, node: PrintedNode) {
  const basis = node.policies.map(
    (p) => `${p.policy === null ? '' : `${p.policy}: `}${basisText(p.exact)}`,
  );
  await expect(basisNote(page).locator('p')).toHaveText([...basis, ...unsolvedText(node.policies)]);
}

/** A colour scheme's check that the ticks are the text colour and no series colour. */
async function tickColour(page: Page) {
  const tick = page.locator('.node-tick').first();
  const [mark, text] = await Promise.all([
    tick.evaluate((e) => getComputedStyle(e).backgroundColor),
    page.locator('body').evaluate((e) => getComputedStyle(e).color),
  ]);
  expect(mark).toBe(text);
  return mark;
}

test('shows the exact chances that mcb tree prints for tower, light and dark', async ({ page }) => {
  const settings = { seed: 1, runs: 2000, policies: ['random', 'big_spender'] };
  await open(page, example('tower'), MCB, '#/tree?policy=random&policy=big_spender');
  await make(page, settings.runs);
  const root = printedTree(example('tower'), settings).node;
  expect((await labels(items(page, 1))).slice(1)).toEqual(names(root, settings.runs));
  expect(names(root, settings.runs)[0]).toContain('; big_spender: step ');
  expect(names(root, settings.runs)[0]).toContain('exact here ');
  await items(page, 1).first().click();
  await showsBasis(page, root);

  let node = root;
  let parent = root;
  let path = [...root.path, ...root.chain];
  for (let level = 1; level <= 3; level++) {
    const line = items(page, level).nth(level === 1 ? 1 : 0);
    await line.getByRole('button', { name: 'Open' }).click();
    path = [...path, ...node.children[0]!.chain];
    parent = node;
    node = printedTree(example('tower'), { ...settings, open: pathText(path) }).node;
    await expect(items(page, level + 1)).toHaveCount(names(node, settings.runs).length);
    expect(await labels(items(page, level + 1))).toEqual(names(node, settings.runs));
  }
  await select(items(page, 3).first());
  await showsBasis(page, node);
  const numbers = parent.children[0]!.policies;
  const counted = (c: { share: number; low: number; high: number; runs: number }, of: number) =>
    `${interval(c)}${format.count(c.runs)} of ${format.count(of)}`;
  await holds(page, 'How likely', settings.policies, [
    [
      'This step',
      numbers.map(
        ({ step, exact }, i) =>
          `${counted(step!, parent.policies[i]!.here.runs)}${format.exact(exact!.step)}`,
      ),
    ],
    [
      'Getting here',
      numbers.map(({ here, exact }) => `${counted(here, settings.runs)}${format.exact(exact!.here!)}`),
    ],
  ]);
  const solved = node.policies.some((p) => p.exact.follows);
  const headers = page.getByRole('table', { name: 'Outcomes' }).getByRole('columnheader');
  await expect(headers.filter({ hasText: 'Exact' })).toHaveCount(solved ? 1 : 0);
  await expect(items(page, 4).first().locator('.node-tick')).toHaveCount(2);

  const light = await tickColour(page);
  await page.getByRole('radiogroup', { name: 'Colours' }).getByText('Dark').click();
  expect(await tickColour(page)).not.toBe(light);
  await fits(page);
  await page.setViewportSize({ width: 380, height: 800 });
  await fits(page);
});

test('shows the exact chances of coinflip', async ({ page }) => {
  await open(page, example('coinflip'), MCB, '#/tree');
  await make(page, 2000);
  const root = printedTree(example('coinflip'), { seed: 1, runs: 2000 }).node;
  expect((await labels(items(page, 1))).slice(1)).toEqual(names(root, 2000));
  await showsBasis(page, root);
  await expect(basisNote(page)).toHaveText('Exact from the start, 1 state');
  const win = rowsOf(page, 'Outcomes').filter({ hasText: 'win' });
  await expect(win.locator('td').last()).toHaveText('68.256%');
});

test('says why target is not exact', async ({ page }) => {
  await open(page, example('target'), MCB, '#/tree?policy=');
  await make(page, 500);
  const settings = { seed: 1, runs: 500 };
  const root = printedTree(example('target'), settings).node;
  await items(page, 1).first().click();
  await showsBasis(page, root);
  await expect(basisNote(page)).toContainText("module 'spatial' uses randomness");
  await items(page, 1).nth(1).click();
  const path = pathText(root.children[0]!.chain);
  const node = printedTree(example('target'), { ...settings, open: path }).node;
  await showsBasis(page, node);
  await expect(basisNote(page).getByText(/Not exact: .*spatial/).first()).toBeVisible();
});

test('lists and opens a way that no run took', async ({ page }) => {
  const project = mkdtempSync(join(tmpdir(), 'mcbuilder-e2e-'));
  try {
    writeFileSync(
      join(project, 'project.yaml'),
      'version: 1\nname: Rare\nstart: main\ninclude: { state: state.yaml, graphs: main.yaml }\n',
    );
    writeFileSync(join(project, 'state.yaml'), 'variables:\n  x: { type: number, start: 0 }\n');
    writeFileSync(
      join(project, 'main.yaml'),
      `id: main
entry: a
nodes:
  a:
    type: chance
    outcomes: { common: { weight: 9999, next: b }, rare: { weight: 1, next: c } }
  b: { type: end, outcome: win }
  c: { type: chance, outcomes: { l: { weight: 1, next: d }, r: { weight: 3, next: d } } }
  d: { type: end, outcome: loss }
`,
    );
    await open(page, project);
    await make(page, 100);
    const rare = items(page, 1).nth(2);
    await expect(rare).toHaveAccessibleName('main.a: rare; not taken, exact 0.01%, exact here 0.01%');
    await rare.scrollIntoViewIfNeeded();
    await expect(rare.locator('.node-cell')).toHaveText('not taken= 0.01%');
    await rare.getByRole('button', { name: 'Open' }).click();
    await expect(items(page, 2)).toHaveCount(2);
    await select(rare);
    await expect(basisNote(page)).toHaveText('Exact from the start, 1 state');
    await expect(page.getByText('No run gets here.')).toBeVisible();
    await expect(
      rowsOf(page, 'Outcomes').filter({ hasText: 'loss' }).locator('td').last(),
    ).toHaveText('100%');
  } finally {
    await server?.stop();
    server = null;
    rmSync(project, { recursive: true, force: true });
  }
});

test('plays the runs of a way not taken again, with that way forced', async ({ page }) => {
  const settings = { seed: 1, runs: 2000, policies: ['big_spender'] };
  await open(page, example('tower'), MCB, '#/tree?policy=big_spender');
  await make(page, settings.runs);
  const root = printedTree(example('tower'), settings).node;
  const force = root.untaken.find((one) => one.path.at(-1)!.way === 'train')!;
  const path = pathText(force.path);
  expect(path).toBe('climb.fight: cleared > climb.at_top: between > force climb.between: train');

  // The way that was not taken is in grey, right after the line that it branches from, at the
  // same level, since its path holds only the steps before the choice.
  const line = page.locator('[role="treeitem"]').filter({ hasText: 'train' });
  const could = `could ${format.count(force.policies[0]!)}`;
  await expect(line).toHaveAttribute('aria-label', `${path}, what if; big_spender: ${could}`);
  await expect(line).toHaveAttribute('aria-level', '1');
  await expect(line.locator('.node-cell')).toHaveText(could);
  await select(line);
  await expect(line).toHaveAttribute('aria-selected', 'true');

  const node = printedTree(example('tower'), { ...settings, open: path }).node;
  const held = node.policies[0]!;
  await expect(page.getByLabel('Path', { exact: true })).toHaveText(path);
  await expect(rowsOf(page, 'How likely')).toContainText([
    `${interval(held.here)}${format.count(held.here.runs)} of ${format.count(settings.runs)}`,
  ]);
  for (const outcome of held.follows!.outcomes) {
    await expect(
      rowsOf(page, 'Outcomes').filter({ hasText: format.outcomeName(outcome.outcome) }),
    ).toContainText(format.share(outcome.share, outcome.low, outcome.high));
  }
  const what = held.what_if!;
  await expect(rowsOf(page, 'What the force changes')).toHaveText([
    'big_spender',
    `Could take it${format.count(what.runs)} of ${format.count(what.stood)}`,
    `Win, points${format.difference(what.win!, 100)}`,
    `floor_reached${format.difference(what.progress!, 1)}`,
  ]);
  // Its lines are under it.
  const shown = node.children.filter((child) => child.shown);
  for (const child of shown) {
    const name = described(
      'big_spender',
      child.policies[0]!.step,
      child.policies[0]!.here,
      held.here.runs,
      child.policies[0]!.exact,
    );
    await expect(
      page.locator(`[role="treeitem"][aria-label="${pathText(child.chain)}; ${name}"]`),
    ).toHaveCount(1);
  }
  await fits(page);
  const shots = process.env['SHOTS'];
  if (shots) {
    for (const [width, scheme] of [
      [1280, 'Light'],
      [1280, 'Dark'],
      [380, 'Light'],
      [380, 'Dark'],
    ] as const) {
      await page.setViewportSize({ width: 1280, height: 900 });
      await page.getByRole('radiogroup', { name: 'Colours' }).getByText(scheme).click();
      await page.setViewportSize({ width, height: 900 });
      await page.screenshot({ path: `${shots}/${width}-${scheme}.png`, fullPage: true });
    }
    await page.setViewportSize({ width: 380, height: 900 });
    await fits(page);
  }
});
