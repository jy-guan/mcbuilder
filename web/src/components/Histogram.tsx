import { useElementSize } from '@mantine/hooks';
import { useMemo, useState, type KeyboardEvent } from 'react';
import type { Summary } from '../api/types.ts';
import * as format from '../lib/format.ts';
import { column, histogram, linear, ticks, type Histogram } from '../lib/scale.ts';
import { useTip } from './Tip.tsx';

const HEIGHT = 170;
const TOP = 34;
const BOTTOM = 22;
const LEFT = 48;
const RIGHT = 10;
/** The width of a bar of the recordings outside the bins, and the space beside it. */
const OUTSIDE = 20;
const APART = 12;
const WIDEST = 24;
/** About the width of a letter of a label. */
const LETTER = 6.4;

/** Where a label of a line at `at` goes, so that all of it can be seen. */
function beside(at: number, length: number, width: number) {
  if (at + 4 + length <= width) return { x: at + 4, textAnchor: 'start' } as const;
  if (at - 4 - length >= 0) return { x: at - 4, textAnchor: 'end' } as const;
  return { x: width, textAnchor: 'end' } as const;
}

interface Props {
  data: Histogram;
  /** Which panel. */
  index: number;
  name: string;
  median: number | null;
  mean: number | null;
}

interface Mark {
  x: number;
  width: number;
  height: number;
  /** Where it can be pointed at. */
  hit: [number, number];
  text: string;
  outside?: 'below' | 'above';
}

/** The distribution of one policy, on axes shared with the others. */
export function HistogramPanel({ data, index, name, median, mean }: Props) {
  const { ref, width } = useElementSize();
  const tip = useTip();
  const [focused, setFocused] = useState(0);
  const panel = data.panels[index]!;
  const baseline = HEIGHT - BOTTOM;
  const plot = baseline - TOP;
  const tall = (share: number) => (share > 0 ? Math.max(1, (share / data.most) * plot) : 0);

  const left = LEFT + (data.outside.below ? OUTSIDE + APART : 0);
  const right = Math.max(left + 10, width - RIGHT - (data.outside.above ? OUTSIDE + APART : 0));
  // Bars of single values are centred on them, so leave room for half of one.
  let bar = 0;
  let x = linear(data.domain[0], data.domain[1], left, right);
  if (!data.binned) {
    const span = data.domain[1] / 2 - data.domain[0] / 2;
    const apart = Number.isFinite(data.gap) ? (data.gap / 2 / span) * (right - left) : WIDEST;
    bar = Math.max(2, Math.min(WIDEST, apart * 0.8 - 2));
    x = linear(data.domain[0], data.domain[1], left + bar / 2, right - bar / 2);
  }

  const marks: Mark[] = [];
  if (data.outside.below) {
    marks.push({
      x: LEFT,
      width: OUTSIDE,
      height: tall(panel.below),
      hit: [LEFT, LEFT + OUTSIDE],
      text: `under ${format.number(data.first)}: ${format.percent(panel.below)}`,
      outside: 'below',
    });
  }
  for (const { from, to, share } of panel.bars) {
    const start = x(from);
    const slot = data.binned ? x(to) - start : bar;
    const drawn = data.binned && slot >= 4 ? slot - 2 : slot;
    const at = data.binned ? start + (slot - drawn) / 2 : start - bar / 2;
    const hit = Math.max(slot, 8);
    const middle = at + drawn / 2;
    marks.push({
      x: at,
      width: drawn,
      height: tall(share),
      hit: [middle - hit / 2, middle + hit / 2],
      text: data.binned
        ? `${format.number(from)} to under ${format.number(to)}: ${format.percent(share)}`
        : `${format.number(from)}: ${format.percent(share)}`,
    });
  }
  if (data.outside.above) {
    const at = width - RIGHT - OUTSIDE;
    marks.push({
      x: at,
      width: OUTSIDE,
      height: tall(panel.above),
      hit: [at, at + OUTSIDE],
      text: `${format.number(data.last)} and over: ${format.percent(panel.above)}`,
      outside: 'above',
    });
  }

  const move = (event: KeyboardEvent<SVGGElement>) => {
    const to = {
      ArrowLeft: focused - 1,
      ArrowRight: focused + 1,
      Home: 0,
      End: marks.length - 1,
    }[event.key];
    if (to === undefined) return;
    event.preventDefault();
    const next = Math.max(0, Math.min(marks.length - 1, to));
    setFocused(next);
    const bars = event.currentTarget.querySelectorAll<SVGRectElement>('.hit');
    bars[next]?.focus();
  };

  const count = Math.max(2, Math.floor((right - left) / 90));
  const values = [...new Set(panel.bars.map((b) => b.from))];
  const all = [...new Set(data.panels.flatMap((p) => p.bars.map((b) => b.from)))];
  const whole = !data.binned && all.every(Number.isInteger);
  const xTicks =
    !data.binned && all.length <= count
      ? all.sort((a, b) => a - b)
      : ticks(data.domain[0], data.domain[1], count).filter((t) => !whole || Number.isInteger(t));
  const yTicks = ticks(0, data.most * 100, 3);
  const y = (percent: number) => baseline - (percent / 100 / data.most) * plot;

  const markers = [
    { label: 'median', value: median, row: 0 },
    { label: 'mean', value: mean, row: 1 },
  ].filter(
    (m): m is { label: string; value: number; row: number } =>
      m.value !== null && m.value >= data.domain[0] && m.value <= data.domain[1],
  );
  const summary =
    `Distribution${name === '' ? '' : ` for ${name}`}: ${values.length} bars; ` +
    `median ${format.number(median)}, mean ${format.number(mean)}. ` +
    'Arrow keys move between the bars.';

  return (
    <div ref={ref} className="histogram">
      {width > 0 && (
        <svg width={width} height={HEIGHT} role="group" aria-label={summary}>
          {yTicks.map((t) => (
            <g key={t} aria-hidden="true">
              <line className="grid" x1={LEFT} x2={width - RIGHT} y1={y(t)} y2={y(t)} />
              <text className="tick" x={LEFT - 6} y={y(t)} dy="0.32em" textAnchor="end">
                {format.number(t)}%
              </text>
            </g>
          ))}
          <line className="axis" x1={LEFT} x2={width - RIGHT} y1={baseline} y2={baseline} />
          {xTicks.map((t, i) => (
            <text
              key={t}
              className="tick"
              x={x(t)}
              y={baseline + 15}
              textAnchor={
                x(t) > width - 30 && i === xTicks.length - 1 ? 'end' : x(t) < 30 ? 'start' : 'middle'
              }
              aria-hidden="true"
            >
              {format.number(t)}
            </text>
          ))}
          <g onKeyDown={move}>
            {marks.map((mark, i) => (
              <g key={i} className="mark">
                <path className="data" d={column(mark.x, mark.width, baseline, mark.height)} />
                <rect
                  className="hit"
                  x={mark.hit[0]}
                  y={TOP}
                  width={mark.hit[1] - mark.hit[0]}
                  height={plot}
                  tabIndex={i === Math.min(focused, marks.length - 1) ? 0 : -1}
                  role="img"
                  aria-label={mark.text}
                  {...tip(mark.text)}
                />
              </g>
            ))}
          </g>
          {marks
            .filter((mark) => mark.outside && mark.height > 0)
            .map((mark) => (
              <text
                key={mark.outside}
                className="outside"
                x={mark.outside === 'below' ? mark.x : mark.x + mark.width}
                y={baseline - mark.height - 5}
                textAnchor={mark.outside === 'below' ? 'start' : 'end'}
                aria-hidden="true"
              >
                {mark.text}
              </text>
            ))}
          {/* Every line first, so that none crosses a label. */}
          {markers.map((marker) => (
            <line
              key={marker.label}
              className="marker"
              x1={x(marker.value)}
              x2={x(marker.value)}
              y1={3 + marker.row * 14}
              y2={baseline}
              aria-hidden="true"
            />
          ))}
          {markers.map((marker) => {
            const text = `${marker.label} ${format.number(marker.value)}`;
            return (
              <text
                key={marker.label}
                className="marker-label"
                {...beside(x(marker.value), text.length * LETTER, width)}
                y={11 + marker.row * 14}
                aria-hidden="true"
              >
                {text}
              </text>
            );
          })}
        </svg>
      )}
    </div>
  );
}

/** A panel for each policy, on shared axes. */
export function Distributions({
  names,
  shown,
}: {
  /** The names of the policies. A name is `null` for a project without policies. */
  names: (string | null)[];
  shown: (Summary | undefined)[];
}) {
  const data = useMemo(() => histogram(shown), [shown]);
  if (data === null) return <p>The values are too far apart to be drawn.</p>;
  return names.map((name, p) => (
    <figure key={p}>
      {name !== null && <figcaption>{name}</figcaption>}
      {shown[p] && shown[p].count > 0 && !data.binned && shown[p].values === null ? (
        <p className="quiet">The values are too far apart to be drawn.</p>
      ) : shown[p] && shown[p].count > 0 ? (
        <HistogramPanel
          data={data}
          index={p}
          name={name ?? ''}
          median={shown[p].quantiles['0.5']}
          mean={shown[p].mean}
        />
      ) : (
        <p className="quiet">Nothing was recorded here.</p>
      )}
    </figure>
  ));
}
