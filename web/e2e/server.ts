import { execFileSync, spawn, type ChildProcess } from 'node:child_process';
import { existsSync } from 'node:fs';
import { createInterface } from 'node:readline';
import { fileURLToPath } from 'node:url';
import type { CombosReport, Found, Opened, OptionsReport, Report, TreeInfo } from '../src/api/types.ts';

const path = (relative: string) => fileURLToPath(new URL(relative, import.meta.url));

/** The programs, built with the web app in them. */
export const MCB = process.env['MCB'] ?? path('../../target/debug/mcb');
export const MCB_BALATRO =
  process.env['MCB_BALATRO'] ?? path('../../target/debug/mcbuilder-example-balatro');

export const example = (name: string) => path(`../../examples/${name}`);

const BUILD =
  'Build the app and then the programs:\n  npm run build\n  ' +
  'cargo build -p mcbuilder-cli -p mcbuilder-example-balatro';

export interface Server {
  url: string;
  stop: () => Promise<void>;
}

function stop(child: ChildProcess): Promise<void> {
  if (child.exitCode !== null || child.signalCode !== null) return Promise.resolve();
  return new Promise((done) => {
    child.once('exit', () => done());
    child.kill();
  });
}

/** Starts `mcb serve` for a project on a free port. */
export async function serve(project: string, program = MCB, port = 0): Promise<Server> {
  if (!existsSync(program)) throw new Error(`There is no program at ${program}. ${BUILD}`);
  const child = spawn(program, ['serve', '--port', `${port}`, project], {
    stdio: ['ignore', 'pipe', 'inherit'],
  });
  const url = await new Promise<string>((found, failed) => {
    createInterface({ input: child.stdout! }).once('line', (line) => {
      const address = /^Listening on (http:\/\/\S+)/.exec(line)?.[1];
      if (address) found(address);
      else failed(new Error(`unexpected output: ${line}`));
    });
    child.once('error', failed);
    child.once('exit', (code) => failed(new Error(`${program} stopped with status ${code}`)));
  });
  const page = await fetch(url);
  if (!page.headers.get('content-type')?.startsWith('text/html')) {
    await stop(child);
    throw new Error(`${program} has no web app in it. ${BUILD}`);
  }
  return { url, stop: () => stop(child) };
}

interface Settings {
  seed: number;
  campaign: number;
  runs: number;
}

function json(command: string, project: string, settings: Settings, program: string): unknown {
  const { seed, campaign, runs } = settings;
  const output = execFileSync(
    program,
    [command, '--json', '--seed', `${seed}`, '--campaign', `${campaign}`, '--runs', `${runs}`, project],
    { maxBuffer: 1 << 28, encoding: 'utf8', stdio: ['ignore', 'pipe', 'ignore'] },
  );
  return JSON.parse(output);
}

/** What `mcb run --json` prints. */
export function printed(project: string, settings: Settings, program = MCB): Report {
  return json('run', project, settings, program) as Report;
}

/** What `mcb options --json` prints. */
export function printedOptions(project: string, settings: Settings, program = MCB): OptionsReport {
  return json('options', project, settings, program) as OptionsReport;
}

/** What `mcb combos --json` prints, which has no campaigns. */
export function printedCombos(
  project: string,
  settings: { seed: number; runs: number; measure?: string; policies?: string[]; screen?: number },
  program = MCB,
): CombosReport {
  const { seed, runs, measure, policies = [], screen } = settings;
  const asked = [
    ...(measure === undefined ? [] : ['--measure', measure]),
    ...(screen === undefined ? [] : ['--screen', `${screen}`]),
    ...policies.flatMap((policy) => ['--policy', policy]),
  ];
  const output = execFileSync(
    program,
    ['combos', '--json', '--seed', `${seed}`, '--runs', `${runs}`, ...asked, project],
    { maxBuffer: 1 << 28, encoding: 'utf8', stdio: ['ignore', 'pipe', 'ignore'] },
  );
  return JSON.parse(output) as CombosReport;
}

/** A node of `mcb tree --json`, whose opened children have theirs. */
export type PrintedNode = Omit<Opened, 'children'> & {
  children: (Opened['children'][number] & { node?: PrintedNode })[];
};

/** What `mcb tree --json` prints, which has no campaigns. */
export function printedTree(
  project: string,
  settings: {
    seed: number;
    runs: number;
    policies?: string[];
    unfold?: string[];
    open?: string;
    depth?: number;
  },
  program = MCB,
): TreeInfo & { node: PrintedNode } {
  const { seed, runs, policies = [], unfold = [], open, depth = 1 } = settings;
  const asked = [
    ...policies.flatMap((policy) => ['--policy', policy]),
    ...unfold.flatMap((graph) => ['--unfold', graph]),
    ...(open === undefined ? [] : ['--open', open]),
  ];
  const output = execFileSync(
    program,
    ['tree', '--json', '--seed', `${seed}`, '--runs', `${runs}`, '--depth', `${depth}`, ...asked, project],
    { maxBuffer: 1 << 28, encoding: 'utf8', stdio: ['ignore', 'pipe', 'ignore'] },
  );
  return JSON.parse(output) as TreeInfo & { node: PrintedNode };
}

/** What `mcb tree --search` or `--find` prints as JSON. */
export function printedSearch(
  project: string,
  settings: { seed: number; runs: number; policies?: string[] },
  search: { name: string; in?: string } | { formula: string },
  program = MCB,
): TreeInfo & { found: Found } {
  const { seed, runs, policies = [] } = settings;
  const asked = [
    ...policies.flatMap((policy) => ['--policy', policy]),
    ...('name' in search ? ['--search', search.name] : ['--find', search.formula]),
    ...('in' in search && search.in !== undefined ? ['--in', search.in] : []),
  ];
  const output = execFileSync(
    program,
    ['tree', '--json', '--seed', `${seed}`, '--runs', `${runs}`, ...asked, project],
    { maxBuffer: 1 << 28, encoding: 'utf8', stdio: ['ignore', 'pipe', 'ignore'] },
  );
  return JSON.parse(output) as TreeInfo & { found: Found };
}
