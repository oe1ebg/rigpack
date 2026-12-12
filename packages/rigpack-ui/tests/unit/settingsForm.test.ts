import type { SettingsGetResult } from 'rigpack-js';
import { describe, expect, it } from 'vitest';
import { coerceSetting, fieldOf, formOf, isRawChoice, rangeHint } from '../../src/logic/settingsForm.js';
import { RULE_SETTINGS, SETTINGS } from './support.js';

const form = formOf({ pack: 'madeup', setting: null, settings: SETTINGS } as unknown as SettingsGetResult);
const f = (key: string) => {
  const x = form.find((s) => s.key === key);
  if (!x) throw new Error(key);
  return x;
};

describe('settingsForm', () => {
  it('has one field per setting with its type data', () => {
    expect(formOf(null)).toEqual([]);
    expect(form.map((s) => s.key)).toEqual(['volume', 'theme', 'serial_no']);
    expect(f('theme')).toMatchObject({ kind: 'choice', choices: ['light', 'dark'], value: 'light' });
    expect(f('volume')).toMatchObject({ kind: 'number', min: 0, max: 9, unit: 'steps' });
    expect(f('serial_no').readOnly).toBe(true);
    expect(rangeHint(f('volume'))).toBe('0 to 9, steps');
    expect(fieldOf({ ...SETTINGS[0], value: 1 } as never).value).toBe(1);
  });

  it('refuses an out-of-range or non-choice value without a call', () => {
    expect(coerceSetting(f('volume'), '5')).toEqual({ ok: true, value: 5 });
    expect(coerceSetting(f('volume'), '10')).toEqual({ ok: false, error: 'at most 9' });
    expect(coerceSetting(f('volume'), '-2')).toEqual({ ok: false, error: 'at least 0' });
    expect(coerceSetting(f('volume'), 'x')).toMatchObject({ ok: false });
    expect(coerceSetting(f('theme'), 'dark')).toEqual({ ok: true, value: 'dark' });
    expect(coerceSetting(f('theme'), 'blue')).toMatchObject({ ok: false });
    expect(coerceSetting(f('serial_no'), '1')).toMatchObject({ ok: false });
    expect(coerceSetting({ ...f('volume'), kind: 'text' }, 'abc')).toEqual({ ok: true, value: 'abc' });
    expect(coerceSetting({ ...f('volume'), kind: 'boolean' }, true)).toEqual({ ok: true, value: true });
    expect(coerceSetting({ ...f('volume'), kind: 'complex' }, 'x')).toMatchObject({ ok: false });
  });

  it('marks a choice that holds a raw number', () => {
    expect(isRawChoice({ ...f('theme'), value: 3 })).toBe(true);
    expect(isRawChoice(f('theme'))).toBe(false);
  });
});

describe('settingsForm: redacted values', () => {
  const secret = { key: 'lock_code', type: 'bcd_be', choices: null, range: null, unit: null, read_only: false, value: { redacted: true } };
  const field = fieldOf(secret as never);

  it('gives the redacted kind, not editable, whatever the type', () => {
    expect(field).toMatchObject({ kind: 'redacted', editable: false });
    for (const type of ['u16le', 'text', 'bool']) expect(fieldOf({ ...secret, type } as never).kind).toBe('redacted');
    expect(fieldOf({ ...secret, choices: ['a', 'b'] } as never).kind).toBe('redacted');
    expect(fieldOf({ ...SETTINGS[0], value: 3 } as never).kind).toBe('number');
  });

  it('refuses any edit before a call, naming the setting and not the input', () => {
    for (const input of ['5', '', 'text', true, '12345']) {
      const r = coerceSetting(field, input);
      expect(r.ok).toBe(false);
      if (!r.ok) {
        expect(r.error).toContain('lock_code');
        expect(r.error).toMatch(/redacted|secret/);
        expect(r.error).not.toContain('12345');
      }
    }
    expect(coerceSetting({ ...f('volume'), value: { redacted: true } }, '5')).toMatchObject({ ok: false });
  });
});

describe('settingsForm: dependency rules', () => {
  const ruled = formOf({ pack: 'madeup', setting: null, settings: RULE_SETTINGS } as unknown as SettingsGetResult);
  const r = (key: string) => {
    const x = ruled.find((s) => s.key === key);
    if (!x) throw new Error(key);
    return x;
  };

  it('maps editable false to a disabled field with a reason that names the condition field', () => {
    expect(r('volume')).toMatchObject({ editable: false, reason: 'locked: theme must be dark' });
    expect(r('theme')).toMatchObject({ editable: true, reason: null, effects: ['sets volume to 8 when it becomes dark'] });
    expect(f('volume')).toMatchObject({ editable: true, reason: null, effects: [] });
  });

  it('refuses an edit of a disabled field before any call', () => {
    expect(coerceSetting(r('volume'), '5')).toEqual({ ok: false, error: 'volume is locked: theme must be dark' });
    expect(coerceSetting(r('theme'), 'dark')).toEqual({ ok: true, value: 'dark' });
  });
});
