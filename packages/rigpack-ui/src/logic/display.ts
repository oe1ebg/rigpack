// Presentation data of a field (schema 1.1.0): the label, the display unit, the display format, the group and the order.
// The conversion between a document value and its display text uses integer arithmetic only, so a value typed in display
// units gives the exact document value. Nothing here names a field, a list or a radio.
import type { DisplayFormat } from 'rigpack-js';

/** The presentation keys a field may declare. */
export interface Presentation {
  label?: string;
  display_unit?: string;
  display_format?: DisplayFormat;
  group?: string;
  order?: number;
}

/** The text of the group that holds the fields without a declared group. */
export const OTHER_GROUP = 'Other';

const EXTRA_DIGITS = 12;

function validFormat(f: DisplayFormat | undefined): f is DisplayFormat {
  return f !== undefined && Number.isInteger(f.divisor) && f.divisor > 0 && Number.isInteger(f.decimals) && f.decimals >= 0;
}

/** The label of a field, or its key when it declares none. */
export function labelOf(key: string, p: Presentation | undefined): string {
  return p?.label !== undefined && p.label !== '' ? p.label : key;
}

/**
 * The display text of a document value. Without a display format the value shows as it is. With one, the text has at least
 * `decimals` decimals, and more when the value needs them: no digit is dropped.
 */
export function toDisplay(value: number, format: DisplayFormat | undefined): string {
  if (!validFormat(format) || !Number.isInteger(value)) return String(value);
  const divisor = BigInt(format.divisor);
  const negative = value < 0;
  let rest = BigInt(Math.abs(value));
  const whole = rest / divisor;
  rest %= divisor;
  let digits = '';
  while (digits.length < format.decimals + EXTRA_DIGITS && (digits.length < format.decimals || rest !== 0n)) {
    rest *= 10n;
    digits += String(rest / divisor);
    rest %= divisor;
  }
  return `${negative ? '-' : ''}${whole}${digits === '' ? '' : `.${digits}`}`;
}

export type FromDisplay = { ok: true; value: number } | { ok: false; error: string };

/**
 * The document value of a text typed in display units. The text must give a whole document value: it is refused otherwise,
 * and when it is outside `min` and `max` (document units).
 */
export function fromDisplay(text: string, format: DisplayFormat | undefined, min?: number, max?: number): FromDisplay {
  const t = text.trim().replace(',', '.');
  const m = /^([+-]?)(\d+)(?:\.(\d*))?$/.exec(t);
  if (!m) return { ok: false, error: `"${text.trim()}" is not a number` };
  const sign = m[1] === '-' ? -1n : 1n;
  const fraction = m[3] ?? '';
  const scaled = BigInt(m[2] + fraction);
  const divisor = BigInt(validFormat(format) ? format.divisor : 1);
  const scale = 10n ** BigInt(fraction.length);
  const product = scaled * divisor;
  if (product % scale !== 0n) return { ok: false, error: `"${text.trim()}" is not a whole value of the field` };
  const value = sign * (product / scale);
  if (value > BigInt(Number.MAX_SAFE_INTEGER) || value < BigInt(Number.MIN_SAFE_INTEGER)) return { ok: false, error: 'the value is too large' };
  const n = Number(value);
  if (min !== undefined && n < min) return { ok: false, error: `at least ${toDisplay(min, format)}` };
  if (max !== undefined && n > max) return { ok: false, error: `at most ${toDisplay(max, format)}` };
  return { ok: true, value: n };
}

/** The range hint of a field in its display unit: `1 to 10 MHz`. The document unit is only for a range without a display format. */
export function displayRange(min: number | undefined, max: number | undefined, p: Presentation | undefined, unit?: string): string {
  const shown = (v: number): string => toDisplay(v, p?.display_format);
  const u = p?.display_unit ?? (p?.display_format ? undefined : unit);
  const parts: string[] = [];
  if (min !== undefined && max !== undefined) parts.push(`${shown(min)} to ${shown(max)}`);
  else if (min !== undefined) parts.push(`at least ${shown(min)}`);
  else if (max !== undefined) parts.push(`at most ${shown(max)}`);
  if (u) parts.push(u);
  return parts.join(' ');
}

/** The cell text of a numeric value with its unit left out (the column header names the unit). */
export function displayCell(value: unknown, p: Presentation | undefined): string | undefined {
  return typeof value === 'number' ? toDisplay(value, p?.display_format) : undefined;
}

/** The header of a column: the label, with the display unit in brackets when there is one. */
export function headerText(key: string, p: Presentation | undefined): string {
  const label = labelOf(key, p);
  return p?.display_unit ? `${label} (${p.display_unit})` : label;
}

export interface Grouped<T> {
  group: string;
  items: T[];
}

/**
 * The fields under their declared groups, in the order of first appearance. Fields without a group form the group
 * `OTHER_GROUP`, together with any field that declares that text, and it is the last group. Within a group the declared
 * order applies, and the dictionary order applies to equal or missing orders.
 */
export function groupFields<T extends { key: string } & Presentation>(fields: readonly T[]): Grouped<T>[] {
  const groups = new Map<string, T[]>();
  for (const f of fields) {
    const group = f.group || OTHER_GROUP;
    groups.set(group, [...(groups.get(group) ?? []), f]);
  }
  const sorted = (items: T[]): T[] =>
    items
      .map((item, index) => ({ item, index }))
      .sort((a, b) => {
        const x = a.item.order;
        const y = b.item.order;
        if (x !== undefined && y !== undefined && x !== y) return x - y;
        if (x !== undefined && y === undefined) return -1;
        if (x === undefined && y !== undefined) return 1;
        return a.index - b.index;
      })
      .map((e) => e.item);
  const out: Grouped<T>[] = [...groups].map(([group, items]) => ({ group, items: sorted(items) }));
  // a stable sort: only the group of the ungrouped fields moves, to the end
  return out.sort((a, b) => Number(a.group === OTHER_GROUP) - Number(b.group === OTHER_GROUP));
}
