// The search of a tree, and what it found. Nothing is calculated here.

import { Button, Loader, NativeSelect, SegmentedControl, TextInput } from '@mantine/core';
import type { Found, SearchRequest, TreeInfo } from '../api/types.ts';
import * as format from '../lib/format.ts';
import { counted, pathText, stepText, type Path } from '../lib/tree.ts';
import { Swatch, type Shown } from './Outline.tsx';

/** What is typed, before and after it is asked. */
export interface SearchForm {
  kind: 'name' | 'formula';
  text: string;
  /** The collection that must hold the item of a name. Empty for any. */
  within: string;
}

export function request({ kind, text, within }: SearchForm): SearchRequest {
  if (kind === 'formula') return { formula: text.trim() };
  return within === '' ? { name: text.trim() } : { name: text.trim(), in: within };
}

/** A note of the engine, with what it quotes as code. */
function Note({ text }: { text: string }) {
  return (
    <p className="quiet">
      {text.split('`').map((part, i) => (i % 2 ? <code key={i}>{part}</code> : part))}
    </p>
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
  const { others } = found;
  return (
    <div className="found" role="region" aria-label="Found">
      {found.notes.map((note) => (
        <Note key={note} text={note} />
      ))}
      <ul className="found-shares" aria-label="Runs that found it">
        {shown.map((one) => (
          <li key={one.index}>
            {one.policy !== null && <Swatch slot={one.slot} />} {name(one.policy)}
            {counted(found.policies[one.index]!, info.runs)}
          </li>
        ))}
      </ul>
      {found.paths.length === 0 ? (
        <p>No run found it.</p>
      ) : (
        <ol className="found-paths" aria-label="Paths found">
          {found.paths.map((one) => {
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
  /** The names of the project's collections, in file order. */
  collections: string[];
  onForm: (form: SearchForm) => void;
  onFind: () => void;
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
  collections,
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
        {form.kind === 'name' && collections.length > 0 && (
          <NativeSelect
            className="search-within"
            aria-label="Held in"
            value={form.within}
            data={[{ value: '', label: 'Any collection' }, ...collections]}
            onChange={(event) => onForm({ ...form, within: event.currentTarget.value })}
          />
        )}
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
