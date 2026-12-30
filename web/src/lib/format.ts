import type { Difference } from '../api/types.ts';

// The rounding of the text output of `mcb run`. See crates/cli/src/results.rs. Ties go to the even
// digit there, which `toFixed` alone would not do.

/**
 * Rounds a string of digits with a point to `decimals` places, ties to even.
 * The digits must be exactly the number's.
 */
function roundHalfEven(digits: string, decimals: number): string {
  const [whole = '0', part = ''] = digits.split('.');
  const kept = whole + part.slice(0, decimals).padEnd(decimals, '0');
  const rest = part.slice(decimals);
  const first = rest.charAt(0);
  const up =
    first > '5' ||
    (first === '5' && (/[1-9]/.test(rest.slice(1)) || Number(kept.charAt(kept.length - 1)) % 2 === 1));
  let result = kept;
  if (up) {
    result = (BigInt(kept) + 1n).toString().padStart(kept.length, '0');
  }
  if (decimals === 0) return result;
  return `${result.slice(0, -decimals)}.${result.slice(-decimals)}`;
}

function thousands(digits: string): string {
  return digits.replace(/\B(?=(\d{3})+$)/g, ',');
}

/** A whole number with its thousands separated. */
export function count(value: number): string {
  return thousands(BigInt(Math.round(value)).toString());
}

function scientific(value: number): string {
  const size = Math.abs(value);
  const [mantissa = '', exponent = ''] = size.toExponential(100).split('e');
  let rounded = roundHalfEven(mantissa, 3);
  let power = Number(exponent);
  if (rounded.startsWith('10.')) {
    rounded = '1.000';
    power += 1;
  }
  return `${value < 0 ? '-' : ''}${rounded}e${power}`;
}

/** A number to about 4 significant digits, whole numbers in full. */
export function number(value: number | null | undefined): string {
  return figured(value, 4);
}

/** [`number`] to about `figures` significant digits. */
export function figured(value: number | null | undefined, figures: number): string {
  if (value === null || value === undefined || !Number.isFinite(value)) return '-';
  const size = Math.abs(value);
  if (size >= 1e15 || (size !== 0 && size < 1e-4)) return scientific(value);
  const decimals = Number.isInteger(value) ? 0 : Math.max(0, figures - 1 - Math.floor(Math.log10(size)));
  let digits = roundHalfEven(size.toFixed(100), decimals);
  if (digits.includes('.')) digits = digits.replace(/0+$/, '').replace(/\.$/, '');
  const [whole = '', part] = digits.split('.');
  const sign = value < 0 ? '-' : '';
  return `${sign}${thousands(whole)}${part === undefined ? '' : `.${part}`}`;
}

/** An exact chance as a percentage, to about 5 significant digits, as `mcb tree` shows it. */
export function exact(share: number): string {
  return `${figured(share * 100, 5)}%`;
}

export function percent(share: number | null | undefined): string {
  if (share === null || share === undefined || !Number.isFinite(share)) return '-';
  return `${number(share * 100)}%`;
}

/** A share with its interval: `11.28% (11.09 to 11.48)`. */
export function share(value: number, low: number, high: number): string {
  return `${percent(value)} (${number(low * 100)} to ${number(high * 100)})`;
}

/** A mean with its interval. That of a boolean is a share. */
export function mean(
  value: number | null,
  low: number | null,
  high: number | null,
  boolean: boolean,
): string {
  if (value === null) return '-';
  const shown = boolean ? percent(value) : number(value);
  if (low === null || high === null) return shown;
  const scale = boolean ? 100 : 1;
  return `${shown} (${number(low * scale)} to ${number(high * scale)})`;
}

/** A number with its sign, unless it is 0. */
export function signed(value: number): string {
  return `${value > 0 ? '+' : ''}${number(value)}`;
}

/** A difference with its interval, if it has one. */
export function difference(found: Difference, scale: number): string {
  const { difference, low, high } = found;
  const value = signed(difference * scale);
  if (low === null || high === null) return value;
  return `${value} (${signed(low * scale)} to ${signed(high * scale)})`;
}

export function outcomeName(outcome: string | null): string {
  return outcome ?? 'no outcome';
}

export function seconds(value: number): string {
  return value < 0.01 ? 'under 0.01 s' : `${number(Number(value.toFixed(2)))} s`;
}
