// View model of the channel grid. Which lists exist, how an entry is addressed, and the columns, their types, enum choices and
// read-only flags all come from the API object at run time (`channelLists`, `channelsGet`). Nothing here names a list, a column or an
// enum of any radio.
import type { ChannelList, ChannelsGetResult, ColumnReference, ListLimits, FieldCondition, FieldEffect, FieldInfo, LockedField } from 'rigpack-js';
import type { Rec } from './doc.js';
import { displayRange, fromDisplay, toDisplay } from './display.js';
import type { Presentation } from './display.js';
import { REDACTED_TEXT, displayValue, isRedacted } from './format.js';

export type FieldKind = 'text' | 'number' | 'boolean' | 'choice' | 'complex' | 'redacted';

export interface Column extends Presentation {
  key: string;
  type: string;
  kind: FieldKind;
  /** The document names of an enum, in order; `null` when the field is not an enum. */
  choices: string[] | null;
  min?: number;
  max?: number;
  unit?: string;
  readOnly: boolean;
  /** False for a read-only field and, for a setting, while its condition does not hold (the core's `editable`). */
  editable: boolean;
  /** The document key of the condition field that blocks the field; `null` when none does. */
  blockedBy: string | null;
  /** Why the field is locked, naming the condition field; `null` when it is not. */
  reason: string | null;
  /** The declared side effects of a change of the field, one text each (the hint next to its control). */
  effects: string[];
  /** The references of the field and the limits of its member list, as the core returns them. */
  references?: ColumnReference[];
  limits?: ListLimits;
}

/** What the dependency rules add to a `FieldInfo`: the keys of schema 0.1.12, read as optional so an older result still works. */
type Declared = Partial<Pick<FieldInfo, 'editable' | 'blocked_by' | 'condition' | 'effects'>>;

const OPS: Record<string, string> = { eq: 'be', ne: 'not be', in: 'be one of', not_in: 'not be one of' };

/** The condition as words: `language must be en`. */
export function conditionText(c: Pick<FieldCondition, 'field' | 'op' | 'value' | 'values'>): string {
  const shown = c.op === 'in' || c.op === 'not_in' ? (c.values ?? []).map(String).join(', ') : String(c.value);
  return `${c.field} must ${OPS[c.op] ?? c.op} ${shown}`;
}

/** Why a field is locked: the blocking field, and the condition when the core declares it. */
export function reasonText(blockedBy: string, condition?: FieldCondition | null): string {
  return condition && condition.field === blockedBy ? `locked: ${conditionText(condition)}` : `locked by ${blockedBy}`;
}

/** One text per declared side effect: `sets power to 1 when mode is AM`, `resets dwell_ms`. */
export function describeEffects(
  effects: readonly FieldEffect[] | undefined,
  secrets: ReadonlySet<string> = new Set(),
  ownSecret = false,
): string[] {
  return (effects ?? []).map((e) => {
    const value = secrets.has(e.target) ? REDACTED_TEXT : String(e.value);
    const what = e.action === 'reset' ? `resets ${e.target}` : `sets ${e.target} to ${value}`;
    const w = e.when;
    if (!w) return what;
    const shown = ownSecret
      ? REDACTED_TEXT
      : w.op === 'in' || w.op === 'not_in'
        ? (w.values ?? []).map(String).join(', ')
        : String(w.value);
    return `${what} when it ${w.op === 'eq' || w.op === 'in' ? 'becomes' : 'does not become'} ${shown}`;
  });
}

/** The fields of the entry in `slot` that their condition locks: key -> reason, from the `locked` list of `channelsGet`. */
export function lockedKeys(result: ChannelsGetResult | null, slot: number | undefined): Map<string, string> {
  const out = new Map<string, string>();
  if (!result || slot === undefined) return out;
  const locked: readonly LockedField[] = (result as { locked?: LockedField[] }).locked ?? [];
  for (const l of locked) {
    if (l.slot !== slot) continue;
    const column = result.columns.find((c) => c.key === l.key);
    out.set(l.key, reasonText(l.blocked_by, (column as Declared | undefined)?.condition));
  }
  return out;
}

function numberOf(v: unknown): number | undefined {
  return typeof v === 'number' && Number.isFinite(v) ? v : undefined;
}

/** The kind of input a field of a type needs; the type string is the pack's, `sample` (a value the field holds) is the fallback. */
export function kindOfType(type: string, choices: readonly string[] | null | undefined, sample?: unknown): FieldKind {
  if (isRedacted(sample)) return 'redacted';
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
export function columnOf(info: FieldInfo, sample?: unknown, secrets: ReadonlySet<string> = new Set()): Column {
  const range = (typeof info.range === 'object' && info.range !== null ? info.range : {}) as Record<string, unknown>;
  const declared: Declared = info;
  const blockedBy = typeof declared.blocked_by === 'string' ? declared.blocked_by : null;
  const column: Column = {
    key: info.key,
    type: info.type,
    kind: kindOfType(info.type, info.choices, sample),
    choices: info.choices ?? null,
    readOnly: info.read_only,
    editable: !info.read_only && declared.editable !== false && !isRedacted(sample),
    blockedBy,
    reason: blockedBy === null ? null : reasonText(blockedBy, declared.condition),
    effects: describeEffects(declared.effects, secrets, kindOfType(info.type, info.choices, sample) === 'redacted'),
  };
  const min = numberOf(range['min']);
  const max = numberOf(range['max']);
  if (min !== undefined) column.min = min;
  if (max !== undefined) column.max = max;
  if (info.unit) column.unit = info.unit;
  if (info.references) column.references = info.references;
  if (info.limits) column.limits = info.limits;
  const shown: Presentation = info;
  if (shown.label !== undefined) column.label = shown.label;
  if (shown.display_unit !== undefined) column.display_unit = shown.display_unit;
  if (shown.display_format !== undefined) column.display_format = shown.display_format;
  if (shown.group !== undefined) column.group = shown.group;
  if (shown.order !== undefined) column.order = shown.order;
  return column;
}

/** The columns of the grid: exactly those of the `channelsGet` result, in its order. */
export function columnsOf(result: ChannelsGetResult): Column[] {
  const entries = result.entries as Rec[];
  const first = (entries[0] ?? {}) as Rec;
  // a column holding the redaction marker in any entry is a redacted column, whatever the first entry holds
  const sampleOf = (key: string): unknown => entries.find((e) => isRedacted(e[key]))?.[key] ?? first[key];
  const secrets = new Set(result.columns.filter((c) => isRedacted(sampleOf(c.key))).map((c) => c.key));
  return result.columns.map((c) => columnOf(c, sampleOf(c.key), secrets));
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
  if (column.kind === 'redacted' || isRedacted(v)) return displayValue(v, true);
  if (typeof v === 'string') return v;
  if (typeof v === 'boolean') return v ? 'yes' : 'no';
  return displayValue(v, false);
}

/** The text of a cell as the advanced shell shows it: a number with a display format in display units, the rest as `cellText`. */
export function shownText(entry: Rec, column: Column): string {
  const v = entry[column.key];
  if (typeof v === 'number' && column.display_format && column.kind === 'number') return toDisplay(v, column.display_format);
  return cellText(entry, column);
}

export type Parsed = { ok: true; value: string | number | boolean } | { ok: false; error: string };

/**
 * Turn the text of an input into the value of a column: its type, enum choices and range. The core checks again. A field that
 * is not editable (the column says so, or `lockedReason` for this entry) is refused here, before any call.
 */
export function parseCell(column: Column, input: string | boolean, lockedReason?: string | null, shown = false): Parsed {
  if (column.kind === 'redacted') return { ok: false, error: `${column.key} is secret and redacted, it is not edited` };
  if (column.readOnly) return { ok: false, error: `${column.key} is read only` };
  if (!column.editable) return { ok: false, error: `${column.key} is ${column.reason ?? 'not editable'}` };
  if (lockedReason) return { ok: false, error: `${column.key} is ${lockedReason}` };
  switch (column.kind) {
    case 'boolean':
      return { ok: true, value: Boolean(input) };
    case 'choice': {
      const text = String(input);
      if (column.choices?.includes(text)) return { ok: true, value: text };
      return { ok: false, error: `"${text}" is not one of ${(column.choices ?? []).join(', ')}` };
    }
    case 'number': {
      if (shown && column.display_format) return fromDisplay(String(input), column.display_format, column.min, column.max);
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

/** The hint of an input of the advanced shell: the range in the display unit when the field declares one. */
export function shownRange(column: { min?: number; max?: number; unit?: string } & Presentation): string {
  if (column.display_format || column.display_unit) return displayRange(column.min, column.max, column, column.unit);
  return rangeText(column);
}
