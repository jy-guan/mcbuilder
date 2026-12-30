// Where things are drawn.

import type { Summary } from '../api/types.ts';

/** A linear scale. Halves are taken so that huge ranges do not overflow. */
export function linear(from: number, to: number, left: number, right: number) {
  const span = to / 2 - from / 2;
  return (value: number) =>
    span === 0 ? (left + right) / 2 : left + ((value / 2 - from / 2) / span) * (right - left);
}

/** A range with some width, about the values given. */
export function domain(values: number[]): [number, number] {
  let low = Infinity;
  let high = -Infinity;
  for (const value of values) {
    low = Math.min(low, value);
    high = Math.max(high, value);
  }
  if (low > high) return [0, 1];
  if (low === high) {
    const pad = Math.max(1, Math.abs(low) * 0.5);
    return [low - pad, high + pad];
  }
  return [low, high];
}

/** A bar of a distribution, over the values from `from` to `to`. */
export interface Bar {
  from: number;
  to: number;
  share: number;
}

export interface Histogram {
  /** Whether the values are binned. Otherwise each bar is a single value. */
  binned: boolean;
  domain: [number, number];
  /** The largest share of any bar of any policy, those outside included. */
  most: number;
  /** For each policy. */
  panels: { bars: Bar[]; below: number; above: number }[];
  /** The edges of the first and last bin, if there are shares outside them. */
  first: number;
  last: number;
  outside: { below: boolean; above: boolean };
  /** The least distance between two single values. */
  gap: number;
}

/**
 * The distribution of one part under each policy, on shared axes. It is `null` if there is nothing
 * to draw.
 */
export function histogram(parts: (Summary | undefined)[]): Histogram | null {
  const binned = parts.some((part) => part?.bins);
  const panels = parts.map((part) => {
    if (binned) {
      const bins = part?.bins;
      const bars = (bins?.shares ?? []).map((share, i) => ({
        from: bins!.edges[i]!,
        to: bins!.edges[i + 1]!,
        share,
      }));
      return { bars, below: bins?.below ?? 0, above: bins?.above ?? 0 };
    }
    const bars = (part?.values ?? []).map(({ value, share }) => ({ from: value, to: value, share }));
    return { bars, below: 0, above: 0 };
  });
  const bars = panels.flatMap((panel) => panel.bars);
  if (bars.length === 0) return null;
  const range = domain(bars.flatMap((bar) => [bar.from, bar.to]));
  let gap = Infinity;
  if (!binned) {
    const values = [...new Set(bars.map((bar) => bar.from))].sort((a, b) => a - b);
    for (let i = 1; i < values.length; i++) gap = Math.min(gap, values[i]! - values[i - 1]!);
  }
  let most = 0;
  for (const panel of panels) {
    most = Math.max(most, panel.below, panel.above, ...panel.bars.map((bar) => bar.share));
  }
  return {
    binned,
    domain: range,
    most,
    panels,
    first: range[0],
    last: range[1],
    outside: {
      below: panels.some((panel) => panel.below > 0),
      above: panels.some((panel) => panel.above > 0),
    },
    gap,
  };
}

/** Round places on an axis, about `about` of them, within the range. */
export function ticks(from: number, to: number, about: number): number[] {
  const step = to / about - from / about;
  if (!(step > 0) || !Number.isFinite(step)) return [from, to];
  const power = 10 ** Math.floor(Math.log10(step));
  const nice = [1, 2, 5, 10].map((m) => m * power).find((m) => m >= step) ?? 10 * power;
  const found: number[] = [];
  const first = Math.ceil(from / nice);
  for (let k = first; k <= first + 2 * about + 2; k++) {
    // Twelve digits drop what a multiplication leaves over, as in 0.30000000000000004.
    const tick = Number((k * nice).toPrecision(12));
    if (tick > to) break;
    if (tick >= from && tick !== found[found.length - 1]) found.push(tick);
  }
  return found.length > 0 ? found : [from, to];
}

/** The path of a bar with its far end rounded, from the baseline. */
export function column(x: number, width: number, baseline: number, height: number): string {
  const r = Math.min(4, width / 2, height);
  const top = baseline - height;
  return (
    `M${x},${baseline}V${top + r}Q${x},${top} ${x + r},${top}` +
    `H${x + width - r}Q${x + width},${top} ${x + width},${top + r}V${baseline}Z`
  );
}

/** The path of a horizontal bar with its far end rounded. */
export function row(x: number, y: number, width: number, height: number): string {
  const r = Math.min(4, height / 2, width);
  return (
    `M${x},${y}H${x + width - r}Q${x + width},${y} ${x + width},${y + r}` +
    `V${y + height - r}Q${x + width},${y + height} ${x + width - r},${y + height}H${x}Z`
  );
}
