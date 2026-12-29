// A difference with its interval, drawn on a scale that the rows of a table
// share, which holds 0.

import type { Difference } from '../api/types.ts';
import * as format from '../lib/format.ts';
import { domain, linear, ticks } from '../lib/scale.ts';
import { useTip } from './Tip.tsx';

/** The range of the scale for some differences, which may be missing. */
export function plotRange(found: (Difference | null | undefined)[], scale: number): [number, number] {
  const bounds = found.flatMap((d) =>
    d ? [d.difference, d.low, d.high].filter((v) => v !== null) : [],
  );
  return domain([0, ...bounds.map((v) => v * scale)]);
}

function place(range: [number, number]) {
  const x = linear(range[0], range[1], 3, 97);
  return (v: number) => `${x(v)}%`;
}

/** The numbers of the scale, for the head of the column. */
export function PlotAxis({ range }: { range: [number, number] }) {
  const at = place(range);
  return (
    <span className="range-ticks" aria-hidden="true">
      {ticks(range[0], range[1], 4).map((t) => (
        <span key={t} style={{ left: at(t) }}>
          {format.signed(t)}
        </span>
      ))}
    </span>
  );
}

/** One row's difference: a line for the interval, and a dot. */
export function Plot({
  difference: d,
  scale,
  range,
  about,
}: {
  difference: Difference | null | undefined;
  scale: number;
  range: [number, number];
  /** Said by the tooltip. */
  about: string;
}) {
  const tip = useTip();
  const at = place(range);
  return (
    <div tabIndex={0} role="img" aria-label={about} {...tip(about)}>
      <svg width="100%" height="18" aria-hidden="true">
        <line className="zero" x1={at(0)} x2={at(0)} y1="0" y2="18" />
        {d && d.low !== null && d.high !== null && (
          <line
            className="interval"
            x1={at(d.low * scale)}
            x2={at(d.high * scale)}
            y1="9"
            y2="9"
          />
        )}
        {d && <circle className="point" cx={at(d.difference * scale)} cy="9" r="4" />}
      </svg>
    </div>
  );
}
