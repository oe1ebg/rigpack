// View model of the channel grid. Which lists exist, how an entry is addressed, and the columns, their types, enum choices and
// read-only flags all come from the API object at run time (`channelLists`, `channelsGet`). Nothing here names a list, a column or an
// enum of any radio.
import type { ChannelList, ChannelsGetResult, FieldInfo } from 'rigpack-js';
import type { Rec } from './doc.js';
import { shortValue } from './format.js';

export type FieldKind = 'text' | 'number' | 'boolean' | 'choice' | 'complex';

export interface Column {
  key: string;
  type: string;
  kind: FieldKind;
  /** The document names of an enum, in order; `null` when the field is not an enum. */
  choices: string[] | null;
  min?: number;
  max?: number;
  unit?: string;
  readOnly: boolean;
}

function numberOf(v: unknown): number | undefined {
  return typeof v === 'number' && Number.isFinite(v) ? v : undefined;
}

/** The kind of input a field of a type needs; the type string is the pack's, `sample` (a value the field holds) is the fallback. */
export function kindOfType(type: string, choices: readonly string[] | null | undefined, sample?: unknown): FieldKind {
  if (choices && choices.length > 0) return 'choice';
  if (/^(bool|boolean|flag)$/i.test(type)) return 'boolean';
  if (/^(u|s|i)\d+/.test(type) || /^bcd/.test(type) || /^(int|uint|number|float)/i.test(type)) return 'number';
  if (/(text|string|ascii|utf)/i.test(type)) return 'text';
  if (typeof sample === 'string') return 'text';
  if (typeof sample === 'number') return 'number';
  if (typeof sample === 'boolean') return 'boolean';
  return 'complex';
}

/** The column of a field the core describes (`FieldInfo`): its type, choices, range, unit and read-only flag. */
export function columnOf(info: FieldInfo, sample?: unknown): Column {
  const range = (typeof info.range === 'object' && info.range !== null ? info.range : {}) as Record<string, unknown>;
  const column: Column = {
    key: info.key,
    type: info.type,
    kind: kindOfType(info.type, info.choices, sample),
    choices: info.choices ?? null,
    readOnly: info.read_only,
  };
  const min = numberOf(range['min']);
  const max = numberOf(range['max']);
  if (min !== undefined) column.min = min;
  if (max !== undefined) column.max = max;
  if (info.unit) column.unit = info.unit;
  return column;
}

/** The columns of the grid: exactly those of the `channelsGet` result, in its order. */
export function columnsOf(result: ChannelsGetResult): Column[] {
  const first = (result.entries[0] ?? {}) as Rec;
  return result.columns.map((c) => columnOf(c, first[c.key]));
}

/** The address of an entry as `channelsSet` / `channelsDelete` take it: the entry's `slot`, or its position. */
export function slotOf(list: ChannelList, entry: Rec, position: number): number | undefined {
  if (list.address === 'position') return position;
  const slot = entry['slot'];
  if (typeof slot === 'number') return slot;
  const own = entry[list.address];
  return typeof own === 'number' ? own : undefined;
}

export function cellText(entry: Rec, column: Column): string {
  const v = entry[column.key];
  if (v === undefined) return '';
  if (typeof v === 'string') return v;
  if (typeof v === 'boolean') return v ? 'yes' : 'no';
  return shortValue(v);
}

export type Parsed = { ok: true; value: string | number | boolean } | { ok: false; error: string };

/** Turn the text of an input into the value of a column: its type, enum choices and range. The core checks again. */
export function parseCell(column: Column, input: string | boolean): Parsed {
  if (column.readOnly) return { ok: false, error: `${column.key} is read only` };
  switch (column.kind) {
    case 'boolean':
      return { ok: true, value: Boolean(input) };
    case 'choice': {
      const text = String(input);
      if (column.choices?.includes(text)) return { ok: true, value: text };
      return { ok: false, error: `"${text}" is not one of ${(column.choices ?? []).join(', ')}` };
    }
    case 'number': {
      const text = String(input).trim();
      const n = Number(text);
      if (text === '' || !Number.isFinite(n)) return { ok: false, error: `"${text}" is not a number` };
      if (column.min !== undefined && n < column.min) return { ok: false, error: `at least ${column.min}` };
      if (column.max !== undefined && n > column.max) return { ok: false, error: `at most ${column.max}` };
      return { ok: true, value: n };
    }
    case 'text':
      return { ok: true, value: String(input) };
    case 'complex':
      return { ok: false, error: 'this value is not edited here' };
  }
}

/** The values of `edited` that differ from the entry: what to pass to `channelsSet`. */
export function changedValues(entry: Rec, edited: Record<string, string | number | boolean>): Record<string, string | number | boolean> {
  const out: Record<string, string | number | boolean> = {};
  for (const [k, v] of Object.entries(edited)) if (entry[k] !== v) out[k] = v;
  return out;
}

/** A hint for an input: the range and the unit. */
export function rangeText(column: { min?: number; max?: number; unit?: string }): string {
  const parts: string[] = [];
  if (column.min !== undefined && column.max !== undefined) parts.push(`${column.min} to ${column.max}`);
  else if (column.min !== undefined) parts.push(`at least ${column.min}`);
  else if (column.max !== undefined) parts.push(`at most ${column.max}`);
  if (column.unit) parts.push(column.unit);
  return parts.join(', ');
}
