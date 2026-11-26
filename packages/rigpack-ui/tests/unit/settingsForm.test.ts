import type { SettingsGetResult } from 'rigpack-js';
import { describe, expect, it } from 'vitest';
import { coerceSetting, fieldOf, formOf, isRawChoice, rangeHint } from '../../src/logic/settingsForm.js';
import { SETTINGS } from './support.js';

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
