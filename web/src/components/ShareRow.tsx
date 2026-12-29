import type { ReactNode } from 'react';
import * as format from '../lib/format.ts';
import { useTip } from './Tip.tsx';

interface Props {
  /** Left out for a project without policies. */
  label: string | null;
  share: number;
  low: number | null;
  high: number | null;
  /** What the tooltip says before the numbers. */
  about: string;
  /** What it says after them. */
  detail?: string;
  note?: ReactNode;
  onChoose?: () => void;
  chosen?: boolean;
}

/** A share on a scale from 0 to 100%, with its interval if it has one. */
export function ShareRow(props: Props) {
  const { label, share, low, high, about, detail, note, onChoose, chosen } = props;
  const tip = useTip();
  const interval = low !== null && high !== null;
  const text = interval ? format.share(share, low, high) : format.percent(share);
  const at = (value: number) => `${Math.max(0, Math.min(1, value)) * 100}%`;
  const described =
    `${about}${label === null ? '' : `, ${label}`}: ${text}` +
    (detail === undefined ? '' : `; ${detail}`);
  const inside = (
    <>
      {label !== null && (
        <span className="share-label" title={label}>
          {label}
        </span>
      )}
      <span className="share-track" aria-hidden="true">
        <span className="share-bar" style={{ width: at(share) }} />
        {interval && (
          <span className="share-interval" style={{ left: at(low), width: at(high - low) }} />
        )}
      </span>
      <span className="share-text">{text}</span>
    </>
  );
  const classes = `share-row${label === null ? ' unnamed' : ''}`;
  return (
    <li>
      {onChoose ? (
        <button
          type="button"
          className={classes}
          aria-label={described}
          aria-pressed={chosen}
          onClick={onChoose}
          {...tip(described)}
        >
          {inside}
        </button>
      ) : (
        <div className={classes} tabIndex={0} role="group" aria-label={described} {...tip(described)}>
          {inside}
        </div>
      )}
      {note}
    </li>
  );
}
