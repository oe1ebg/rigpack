// The settings form model, built at run time from `settingsGet`: the field type, enum choices, range, unit and read-only flag of
// each setting. There is no generated menu and no setting name or enum of any radio here.
import type { SettingInfo, SettingsGetResult } from 'rigpack-js';
import { columnOf, rangeText } from './channels.js';
import type { FieldKind } from './channels.js';
import { isRedacted } from './format.js';

export interface SettingField {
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

export const rangeHint = rangeText;
