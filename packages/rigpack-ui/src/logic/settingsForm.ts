// The settings form model, built at run time from `settingsGet`: the field type, enum choices, range, unit and read-only flag of
// each setting. There is no generated menu and no setting name or enum of any radio here.
import type { ColumnReference, ListLimits, SettingInfo, SettingsGetResult } from 'rigpack-js';
import { columnOf, shownRange } from './channels.js';
import type { FieldKind } from './channels.js';
import { OTHER_GROUP, fromDisplay, groupFields, labelOf, toDisplay } from './display.js';
import type { Grouped, Presentation } from './display.js';
import { isRedacted } from './format.js';

export interface SettingField extends Presentation {
  key: string;
  type: string;
  kind: FieldKind;
  choices: string[] | null;
  min?: number;
  max?: number;
  unit?: string;
  readOnly: boolean;
  /** False while the field's condition does not hold (and for a read-only field). */
  editable: boolean;
  /** Why the field is locked, naming the condition field; `null` when it is editable. */
  reason: string | null;
  /** The declared side effects of a change of the setting, one text each. */
  effects: string[];
  value: unknown;
  references?: ColumnReference[];
  limits?: ListLimits;
}

export function fieldOf(info: SettingInfo, secrets: ReadonlySet<string> = new Set()): SettingField {
  const c = columnOf(info, info.value, secrets);
  const field: SettingField = {
    key: c.key,
    type: c.type,
    kind: c.kind,
    choices: c.choices,
    readOnly: c.readOnly,
    editable: c.editable,
    reason: c.reason,
    effects: c.effects,
    value: info.value,
  };
  if (c.min !== undefined) field.min = c.min;
  if (c.max !== undefined) field.max = c.max;
  if (c.unit !== undefined) field.unit = c.unit;
  if (c.references !== undefined) field.references = c.references;
  if (c.limits !== undefined) field.limits = c.limits;
  if (c.label !== undefined) field.label = c.label;
  if (c.display_unit !== undefined) field.display_unit = c.display_unit;
  if (c.display_format !== undefined) field.display_format = c.display_format;
  if (c.group !== undefined) field.group = c.group;
  if (c.order !== undefined) field.order = c.order;
  return field;
}

/** The form of a `settingsGet` result: one field per setting, in the core's order. */
export function formOf(result: SettingsGetResult | null): SettingField[] {
  const settings = result?.settings ?? [];
  const secrets = new Set(settings.filter((s) => isRedacted(s.value)).map((s) => s.key));
  return settings.map((s) => fieldOf(s, secrets));
}

/** The keys of the settings the core reports as redacted (secret): the field data decides, never the shape of a value. */
export function secretKeys(result: SettingsGetResult | null): Set<string> {
  return new Set(formOf(result).filter((f) => f.kind === 'redacted').map((f) => f.key));
}

export type Coerced = { ok: true; value: string | number | boolean } | { ok: false; error: string };

/**
 * Turn what the user typed or picked into the value of a setting, checking what the core says about the field (choices, range).
 * A refused value gives the message before any call; `settingsSet` checks again.
 */
export function coerceSetting(field: SettingField, input: string | boolean): Coerced {
  if (field.kind === 'redacted' || isRedacted(field.value)) return { ok: false, error: `${field.key} is secret and redacted, it is not edited` };
  if (field.readOnly) return { ok: false, error: `${field.key} is read only` };
  if (!field.editable) return { ok: false, error: `${field.key} is ${field.reason ?? 'not editable'}` };
  switch (field.kind) {
    case 'boolean':
      return { ok: true, value: Boolean(input) };
    case 'choice': {
      const text = String(input);
      if (field.choices?.includes(text)) return { ok: true, value: text };
      return { ok: false, error: `"${text}" is not one of ${(field.choices ?? []).join(', ')}` };
    }
    case 'number': {
      // a field with a display format is typed in its display unit
      if (field.display_format) return fromDisplay(String(input), field.display_format, field.min, field.max);
      const text = String(input).trim();
      const n = Number(text);
      if (text === '' || !Number.isFinite(n)) return { ok: false, error: `"${text}" is not a number` };
      if (field.min !== undefined && n < field.min) return { ok: false, error: `at least ${field.min}` };
      if (field.max !== undefined && n > field.max) return { ok: false, error: `at most ${field.max}` };
      return { ok: true, value: n };
    }
    case 'text':
      return { ok: true, value: String(input) };
    case 'complex':
      return { ok: false, error: 'this setting is not edited in the form' };
  }
}

/** A choice setting that holds a raw number instead of one of the names (a code the dictionary has no name for). */
export function isRawChoice(field: SettingField): boolean {
  return field.kind === 'choice' && typeof field.value === 'number';
}

export const rangeHint = shownRange;

/** The text of a setting's input: a number with a display format in display units. */
export function inputText(field: SettingField): string {
  return typeof field.value === 'number' && field.display_format ? toDisplay(field.value, field.display_format) : String(field.value);
}

/** The settings under their declared groups and in their declared order. */
export function settingGroups(fields: readonly SettingField[]): Grouped<SettingField>[] {
  return groupFields(fields);
}

/** The fields that every word of the query matches, in the label, the key or the group text, without regard to case. Values never match. */
export function searchSettings(fields: readonly SettingField[], query: string): SettingField[] {
  const words = query.toLowerCase().split(/\s+/).filter(Boolean);
  return fields.filter((f) => {
    const texts = [labelOf(f.key, f), f.key, f.group || OTHER_GROUP].map((t) => t.toLowerCase());
    return words.every((w) => texts.some((t) => t.includes(w)));
  });
}

/** The contextual help of a setting, from its field data only. It holds no value. */
export interface SettingHelp {
  heading: string;
  /** The document key, when it differs from the heading. */
  key: string | null;
  group: string;
  type: string;
  /** Further sentences, in order. */
  lines: string[];
}

export function helpOf(field: SettingField): SettingHelp {
  const heading = labelOf(field.key, field);
  const lines: string[] = [];
  if (field.kind === 'redacted') lines.push('This setting is secret and is not edited here.');
  else {
    if (field.choices) lines.push(`Choices: ${field.choices.join(', ')}.`);
    const range = field.kind === 'number' ? rangeHint(field) : '';
    if (range) lines.push(`${field.min === undefined && field.max === undefined ? 'Unit' : 'Range'}: ${range}.`);
  }
  if (field.reason && !field.readOnly) lines.push(`${field.reason}.`);
  if (field.readOnly) lines.push('This setting is read only.');
  if (field.effects.length > 0) lines.push(`A change ${field.effects.join('; ')}.`);
  return { heading, key: heading === field.key ? null : field.key, group: field.group || OTHER_GROUP, type: field.type, lines };
}
