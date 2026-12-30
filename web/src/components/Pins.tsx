// The row of pinned paths.

import { Button } from '@mantine/core';
import { pathText, stepText, type Path } from '../lib/tree.ts';

export interface Pin {
  /** As the address has it. */
  text: string;
  /** `null` if it is not a path. */
  path: Path | null;
  /** The longest part of it that is still reached, if the server refuses it. */
  lost?: Path;
  /** No run of any policy takes it. */
  untaken: boolean;
  /** Why it could not be opened, for any other reason. */
  error?: string;
}

export const label = (pin: Pin): string => {
  const last = pin.path?.at(-1);
  return last ? stepText(last) : pin.text;
};

interface Props {
  pins: Pin[];
  /** The viewed path, as text. */
  selected: string;
  side: boolean;
  /** Whether the tree has its lines, so that a path can be opened. */
  ready: boolean;
  onSelect: (path: Path) => void;
  onRemove: (text: string) => void;
  onClose: () => void;
  onSide: () => void;
}

export function Pins({ pins, selected, side, ready, onSelect, onRemove, onClose, onSide }: Props) {
  if (pins.length === 0) return null;
  return (
    <section className="pins" aria-label="Pins">
      <ul>
        {pins.map((pin) => {
          const gone = pin.lost !== undefined || pin.path === null;
          return (
            <li key={pin.text}>
              {gone ? (
                <span className="pin-label" title={pin.text}>
                  {label(pin)}
                </span>
              ) : (
                <button
                  type="button"
                  className="pin-label pin-select"
                  title={pin.text}
                  aria-pressed={selected === pin.text}
                  disabled={!ready}
                  onClick={() => onSelect(pin.path!)}
                >
                  {label(pin)}
                </button>
              )}
              <button
                type="button"
                className="pin-remove"
                aria-label={`Remove the pin ${label(pin)}`}
                onClick={() => onRemove(pin.text)}
              >
                ×
              </button>
              {gone && (
                <span className="pin-note">
                  no longer occurs
                  {pin.lost && pin.lost.length > 0 && `; still reached: ${pathText(pin.lost)}`}
                </span>
              )}
              {pin.untaken && <span className="pin-note">no run takes it</span>}
              {pin.error !== undefined && <span className="pin-note">{pin.error}</span>}
            </li>
          );
        })}
      </ul>
      <div className="pin-actions">
        <Button variant="default" size="compact-sm" disabled={!ready} onClick={onClose}>
          Close all but pinned
        </Button>
        <Button
          variant={side ? 'filled' : 'default'}
          color="dark"
          size="compact-sm"
          aria-pressed={side}
          onClick={onSide}
        >
          Side by side
        </Button>
      </div>
    </section>
  );
}
