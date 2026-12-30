import { cpSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { expect, test, type Page } from '@playwright/test';
import type { Found } from '../src/api/types.ts';
import * as format from '../src/lib/format.ts';
import { counted, pathText, stepText } from '../src/lib/tree.ts';
import { example, MCB, printedSearch, printedTree, serve, type Server } from './server.ts';

let server: Server | null = null;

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

const two = ['random', 'big_spender'];
const settings = { seed: 1, runs: 2000, policies: two };
const address = '#/tree?policy=random&policy=big_spender';

async function make(page: Page) {
  await page.getByLabel('Runs', { exact: true }).fill(`${settings.runs}`);
  await page.getByRole('button', { name: 'Make the tree' }).click();
  await expect(page.getByText(/^Result: /)).toContainText(`${format.count(settings.runs)} runs`);
}

async function open(page: Page, project = example('tower')) {
  server = await serve(project, MCB);
  await page.goto(`${server.url}/${address}`);
  await make(page);
}

const paths = (page: Page) => page.getByRole('list', { name: 'Paths found' }).getByRole('listitem');
const panelPath = (page: Page) => page.getByLabel('Path', { exact: true });
const pins = (page: Page) => page.getByRole('region', { name: 'Pins' }).getByRole('listitem');
const selected = (page: Page) => page.locator('[role="treeitem"][aria-selected="true"]');

/** Compares what the page shows of a search with what is printed. */
async function shows(page: Page, found: Found) {
  if (found.held.length === 0) {
    await expect(
      page.getByRole('list', { name: 'Runs that found it' }).getByRole('listitem'),
    ).toHaveText(found.policies.map((chance, i) => `${two[i]}: ${counted(chance, settings.runs)}`));
  } else {
    const table = page.getByRole('table', { name: 'Runs that found it' });
    await expect(table.getByRole('columnheader')).toHaveText([
      'Anywhere',
      ...found.held.map((one) => one.collection),
    ]);
    const columns = [found, ...found.held];
    for (const [i, policy] of two.entries()) {
      const row = table.getByRole('row').filter({ hasText: policy });
      await expect(row.getByRole('cell')).toHaveText(
        columns.map((column) => format.percent(column.policies[i]!.share)),
      );
    }
  }
  await expect(paths(page)).toHaveText(
    found.paths.map((one) => {
      const last = one.path.at(-1);
      const shares = one.policies.map((c) => (c ? format.percent(c.share) : '-'));
      const step = last ? `${stepText(last)} · step ${one.path.length}` : 'the start';
      return `${step} ${shares.join(' ')}`;
    }),
  );
  if (found.others.paths > 0) {
    await expect(page.getByRole('region', { name: 'Found' })).toContainText(
      `${format.count(found.others.paths)} other`,
    );
  }
}

async function search(page: Page, kind: 'Name' | 'Formula', text: string) {
  await page.getByRole('radiogroup', { name: 'Search for' }).getByText(kind).click();
  await page.getByRole('textbox', { name: 'Search' }).fill(text);
  await page.getByRole('button', { name: 'Find' }).click();
}

test('finds by name and by formula what mcb tree finds on tower', async ({ page }) => {
  await open(page);
  const name = printedSearch(example('tower'), settings, { name: 'lucky_coin' }).found;
  expect(name.paths.length).toBeGreaterThan(5);
  await search(page, 'Name', 'lucky_coin');
  await shows(page, name);
  // The first is viewed, and the ways to it and to the next four are open.
  await expect(panelPath(page)).toHaveText(pathText(name.paths[0]!.path));
  await expect(selected(page)).toHaveCount(1);
  const lines = page.getByRole('treeitem');
  const opened = await lines.count();
  for (let i = 4; i >= 0; i--) {
    await paths(page).nth(i).getByRole('button').click();
    await expect(panelPath(page)).toHaveText(pathText(name.paths[i]!.path));
    await expect(selected(page)).toHaveCount(1);
  }
  await expect(lines).toHaveCount(opened);
  await paths(page).nth(2).getByRole('button').click();
  await expect(panelPath(page)).toHaveText(pathText(name.paths[2]!.path));
  await expect(selected(page)).toHaveCount(1);

  const formula = printedSearch(example('tower'), settings, { formula: 'floor >= 3' }).found;
  await search(page, 'Formula', 'floor >= 3');
  await shows(page, formula);
  await expect(panelPath(page)).toHaveText(pathText(formula.paths[0]!.path));

  await search(page, 'Formula', 'flor > 1');
  await expect(page.getByText("no variable called 'flor' (did you mean 'floor'?)")).toBeVisible();
  await expect(paths(page)).toHaveCount(0);
  await search(page, 'Name', 'shop.buy');
  await expect(page.getByRole('region', { name: 'Found' })).toContainText(
    'shop.buy is inside the folded graph shop: unfold it to find its steps.',
  );
  await expect(page.getByText('No run found it.')).toBeVisible();
});

test('shows an item in each collection, and opens a path to one', async ({ page }) => {
  await open(page);
  const found = printedSearch(example('tower'), settings, { name: 'lucky_coin' }).found;
  expect(found.held.map((one) => one.collection)).toEqual(['owned', 'offers']);
  await search(page, 'Name', 'lucky_coin');
  await shows(page, found);
  const owned = found.held[0]!;
  await page.getByRole('radiogroup', { name: 'Paths for' }).getByText('owned').click();
  await shows(page, { ...found, paths: owned.paths, others: owned.others });
  await paths(page).nth(1).getByRole('button').click();
  await expect(panelPath(page)).toHaveText(pathText(owned.paths[1]!.path));
  await expect(selected(page)).toHaveCount(1);
  // Another search starts at the paths of anywhere.
  await search(page, 'Name', 'loaded_dice');
  await expect(page.getByRole('radio', { name: 'Anywhere' })).toBeChecked();
});

test('keeps pins through a reload, and shows them side by side', async ({ page }) => {
  await open(page);
  const found = printedSearch(example('tower'), settings, { name: 'lucky_coin' }).found;
  await search(page, 'Name', 'lucky_coin');
  const wanted = [pathText(found.paths[0]!.path), pathText(found.paths[1]!.path)];
  for (const [i, path] of wanted.entries()) {
    await paths(page).nth(i).getByRole('button').click();
    await expect(panelPath(page)).toHaveText(path);
    await page.getByRole('button', { name: 'Pin', exact: true }).last().click();
    await expect(pins(page)).toHaveCount(i + 1);
  }
  expect(new URL(page.url()).hash.match(/pin=/g)).toHaveLength(2);

  await page.reload();
  await expect(pins(page)).toHaveCount(2);
  await pins(page).nth(1).getByRole('button').first().click();
  await expect(panelPath(page)).toHaveText(wanted[1]!);
  await expect(selected(page)).toHaveCount(1);
  // Closing keeps the ways to the pins.
  await page.getByRole('button', { name: 'Close all but pinned' }).click();
  await expect(selected(page)).toHaveCount(1);
  await expect(panelPath(page)).toHaveText(wanted[1]!);

  await page.getByRole('button', { name: 'Side by side' }).click();
  const panels = page.getByRole('complementary', { name: /^Pinned: / });
  await expect(panels).toHaveCount(2);
  for (const [i, path] of wanted.entries()) {
    const node = printedTree(example('tower'), { ...settings, open: path }).node;
    const here = node.policies[0]!.here;
    await expect(panels.nth(i).getByLabel('Path', { exact: true })).toHaveText(path);
    await expect(panels.nth(i).getByRole('table', { name: 'How likely' })).toContainText(
      `${format.count(here.runs)} of ${format.count(settings.runs)}`,
    );
  }
  const boxes = async () => Promise.all([0, 1].map((i) => panels.nth(i).boundingBox()));
  const [a, b] = await boxes();
  expect(b!.y).toBe(a!.y);
  expect(b!.x).toBeGreaterThan(a!.x + a!.width);
  await page.getByRole('radiogroup', { name: 'Colours' }).getByText('Dark').click();
  await expect(panels).toHaveCount(2);
  const height = page.viewportSize()!.height;
  await page.setViewportSize({ width: 380, height });
  const [c, d] = await boxes();
  expect(d!.x).toBe(c!.x);
  expect(d!.y).toBeGreaterThan(c!.y + c!.height - 1);

  await pins(page).first().getByRole('button', { name: /^Remove the pin/ }).click();
  await expect(panels).toHaveCount(1);
});

test('resolves pins again when the project has changed', async ({ page }) => {
  const project = mkdtempSync(join(tmpdir(), 'mcbuilder-e2e-'));
  try {
    cpSync(example('tower'), project, { recursive: true });
    await open(page, project);
    const start = 'climb.fight: cleared > climb.at_top: between';
    const wanted = [`${start} > climb.between: shop`, `${start} > climb.between: train`];
    const root = page.locator('[role="treeitem"]');
    await root.nth(1).getByRole('button', { name: 'Open' }).click();
    for (const [i, way] of ['shop', 'train'].entries()) {
      const line = page.locator('[role="treeitem"][aria-level="2"]').filter({ hasText: way }).first();
      const pin = line.getByRole('button', { name: 'Pin' });
      await pin.scrollIntoViewIfNeeded();
      await pin.focus();
      await pin.press('Enter');
      await expect(pins(page)).toHaveCount(i + 1);
    }

    for (const file of ['graphs/climb.yaml', 'policies.yaml']) {
      const path = join(project, file);
      writeFileSync(path, readFileSync(path, 'utf8').replaceAll('train', 'drill'));
    }
    await expect(page.getByText('Out of date: the files have changed.')).toBeVisible();
    await page.getByRole('button', { name: 'Make the tree' }).click();
    await expect(page.getByText('Out of date: the files have changed.')).toBeHidden();
    await expect(pins(page).nth(1)).toContainText(`no longer occurs; still reached: ${start}`);
    await expect(pins(page).first()).not.toContainText('no longer occurs');
    await pins(page).first().getByRole('button').first().click();
    const node = printedTree(project, { ...settings, open: wanted[0]! }).node;
    await expect(panelPath(page)).toHaveText(wanted[0]!);
    await expect(page.getByRole('table', { name: 'How likely' })).toContainText(
      `${format.count(node.policies[0]!.here.runs)} of ${format.count(settings.runs)}`,
    );
  } finally {
    await server?.stop();
    server = null;
    rmSync(project, { recursive: true, force: true });
  }
});
