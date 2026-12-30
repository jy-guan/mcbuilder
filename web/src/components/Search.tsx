// The search of a tree, and what it found. Nothing is calculated here.

import { Button, Loader, SegmentedControl, TextInput } from '@mantine/core';
import { useState } from 'react';
import type { Found, SearchRequest, TreeInfo } from '../api/types.ts';
import * as format from '../lib/format.ts';
import { counted, pathText, stepText, type Path } from '../lib/tree.ts';
import { Swatch, type Shown } from './Outline.tsx';

/** What is typed, before and after it is asked. */
export interface SearchForm {
  kind: 'name' | 'formula';
  text: string;
}

export const request = ({ kind, text }: SearchForm): SearchRequest =>
  kind === 'name' ? { name: text.trim() } : { formula: text.trim() };

/** A note of the engine, with what it quotes as code. */
function Note({ text }: { text: string }) {
  return (
    <p className="quiet">
      {text.split('`').map((part, i) => (i % 2 ? <code key={i}>{part}</code> : part))}
    </p>
  );
}

/** For an item, the share of each policy anywhere and in each collection that held it. */
function Shares({ found, info, shown }: { found: Found; info: TreeInfo; shown: Shown[] }) {
  const columns = [{ collection: 'Anywhere', policies: found.policies }, ...found.held];
  return (
    <div className="found-table">
      <table aria-label="Runs that found it">
        <thead>
          <tr>
            <td />
            {columns.map((column, i) => (
              <th key={i} scope="col">
                {column.collection}
              </th>
            ))}
          </tr>
        </thead>
        <tbody>
          {shown.map((one) => (
            <tr key={one.index}>
              <th scope="row">
                {one.policy !== null && <Swatch slot={one.slot} />} {one.policy ?? 'runs'}
              </th>
              {columns.map((column, i) => {
                const chance = column.policies[one.index]!;
                return (
                  <td key={i} title={counted(chance, info.runs)}>
                    {format.percent(chance.share)}
                  </td>
                );
              })}
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}

function Result({
  found,
  info,
  shown,
  selected,
  ready,
  onSelect,
}: {
  found: Found;
  info: TreeInfo;
  shown: Shown[];
  /** The viewed path, as text. */
  selected: string;
  ready: boolean;
  onSelect: (path: Path) => void;
}) {
  const name = (policy: string | null) => (policy === null ? '' : `${policy}: `);
  // Whose paths are listed: of one of `held`, or anywhere.
  const [chosen, setChosen] = useState('anywhere');
  const { paths, others } = found.held[Number(chosen)] ?? found;
  return (
    <div className="found" role="region" aria-label="Found">
      {found.notes.map((note) => (
        <Note key={note} text={note} />
      ))}
      {found.held.length === 0 ? (
        <ul className="found-shares" aria-label="Runs that found it">
          {shown.map((one) => (
            <li key={one.index}>
              {one.policy !== null && <Swatch slot={one.slot} />} {name(one.policy)}
              {counted(found.policies[one.index]!, info.runs)}
            </li>
          ))}
        </ul>
      ) : (
        <Shares found={found} info={info} shown={shown} />
      )}
      {found.held.length > 0 && (
        <div className="found-choice">
          <SegmentedControl
            aria-label="Paths for"
            size="xs"
            value={chosen}
            onChange={setChosen}
            data={[
              { value: 'anywhere', label: 'Anywhere' },
              ...found.held.map((one, i) => ({ value: String(i), label: one.collection })),
            ]}
          />
        </div>
      )}
      {paths.length === 0 ? (
        <p>No run found it.</p>
      ) : (
        <ol className="found-paths" aria-label="Paths found">
          {paths.map((one) => {
            const last = one.path.at(-1);
            return (
              <li key={pathText(one.path)}>
                <button
                  type="button"
                  title={pathText(one.path)}
                  aria-pressed={last !== undefined && selected === pathText(one.path)}
                  disabled={!ready}
                  onClick={() => onSelect(one.path)}
                >
                  <span className="found-step">
                    {last ? stepText(last) : 'the start'}
                    {/* Many paths can end with the same step. */}
                    {last && <span className="quiet"> · step {one.path.length}</span>}
                  </span>
                  <span className="found-cells">
                    {shown.map((policy) => {
                      const chance = one.policies[policy.index];
                      return (
                        <span key={policy.index} className="found-cell">
                          {policy.policy !== null && <Swatch slot={policy.slot} />}{' '}
                          {chance ? format.percent(chance.share) : '-'}
                        </span>
                      );
                    })}
                  </span>
                </button>
              </li>
            );
          })}
        </ol>
      )}
      {others.paths > 0 && (
        <p className="quiet">
          {format.count(others.paths)} other {others.paths === 1 ? 'path' : 'paths'}:{' '}
          {shown
            .map((one) => `${name(one.policy)}${format.count(others.runs[one.index]!)} runs`)
            .join(', ')}
        </p>
      )}
    </div>
  );
}

interface Props {
  form: SearchForm;
  onForm: (form: SearchForm) => void;
  onFind: () => void;
  /** The request that `found` answers. */
  asked: SearchRequest | null;
  found: Found | undefined;
  loading: boolean;
  error: string | undefined;
  info: TreeInfo;
  shown: Shown[];
  selected: string;
  /** Whether the tree has its lines, so that a path can be opened. */
  ready: boolean;
  onSelect: (path: Path) => void;
}

export function Search({
  form,
  onForm,
  onFind,
  found,
  loading,
  error,
  info,
  shown,
  selected,
  ready,
  onSelect,
  asked,
}: Props) {
  return (
    <section className="search" aria-label="Search the paths">
      <form
        onSubmit={(event) => {
          event.preventDefault();
          if (ready && form.text.trim() !== '') onFind();
        }}
      >
        <TextInput
          label="Search"
          placeholder={form.kind === 'name' ? 'node, option or item' : 'true or false'}
          value={form.text}
          error={error}
          onChange={(event) => onForm({ ...form, text: event.currentTarget.value })}
        />
        <SegmentedControl
          aria-label="Search for"
          value={form.kind}
          onChange={(kind) => onForm({ ...form, kind: kind as SearchForm['kind'] })}
          data={[
            { value: 'name', label: 'Name' },
            { value: 'formula', label: 'Formula' },
          ]}
        />
        <Button type="submit" variant="default" disabled={!ready || form.text.trim() === ''}>
          Find
        </Button>
      </form>
      {loading && <Loader size="sm" aria-label="Searching" />}
      {found && (
        <Result
          // Another search starts again at the paths of anywhere.
          key={JSON.stringify(asked)}
          found={found}
          info={info}
          shown={shown}
          selected={selected}
          ready={ready}
          onSelect={onSelect}
        />
      )}
    </section>
  );
}
