import type { ChannelList, ChannelsGetResult } from 'rigpack-js';
import { describe, expect, it } from 'vitest';
import {
  cellText,
  changedValues,
  columnOf,
  columnsOf,
  conditionText,
  describeEffects,
  kindOfType,
  lockedKeys,
  parseCell,
  rangeText,
  shownRange,
  shownText,
  slotOf,
} from '../../src/logic/channels.js';
import type { Column } from '../../src/logic/channels.js';
import { COLUMNS } from './support.js';

const result = { pack: 'madeup', list: 'l', count: 1, columns: COLUMNS, entries: [{ slot: 0, label: 'One', mode: 'alpha', level: 3 }] } as unknown as ChannelsGetResult;
const col = (key: string): Column => {
  const c = columnsOf(result).find((x) => x.key === key);
  if (!c) throw new Error(key);
  return c;
};

describe('channels', () => {
  it('builds exactly the columns of the result, in order, with kind, choices, range and read-only flag', () => {
    const cols = columnsOf(result);
    expect(cols.map((c) => c.key)).toEqual(['label', 'mode', 'level', 'derived']);
    expect(cols.map((c) => c.kind)).toEqual(['text', 'choice', 'number', 'number']);
    expect(col('mode').choices).toEqual(['alpha', 'beta']);
    expect(col('level')).toMatchObject({ min: 0, max: 9, unit: 'steps' });
    expect(col('derived').readOnly).toBe(true);
    const other = { ...result, columns: [COLUMNS[3], COLUMNS[0]] } as unknown as ChannelsGetResult;
    expect(columnsOf(other).map((c) => c.key)).toEqual(['derived', 'label']);
  });

  it('derives the kind from the type, choices and a sample', () => {
    expect(kindOfType('bool', null)).toBe('boolean');
    expect(kindOfType('u16le', null)).toBe('number');
    expect(kindOfType('bcd_be', undefined)).toBe('number');
    expect(kindOfType('ascii', [])).toBe('text');
    expect(kindOfType('made_up', null, 'x')).toBe('text');
    expect(kindOfType('made_up', null, 1)).toBe('number');
    expect(kindOfType('made_up', null, true)).toBe('boolean');
    expect(kindOfType('made_up', null, {})).toBe('complex');
    expect(kindOfType('u8', ['a'])).toBe('choice');
    expect(columnOf({ key: 'k', type: 'u8', choices: null, range: { min: 'x' }, unit: null, read_only: false } as never).min).toBeUndefined();
  });

  it('parses a value by the column type, choices and range', () => {
    expect(parseCell(col('label'), 'abc')).toEqual({ ok: true, value: 'abc' });
    expect(parseCell(col('mode'), 'beta')).toEqual({ ok: true, value: 'beta' });
    expect(parseCell(col('mode'), 'gamma')).toMatchObject({ ok: false });
    expect(parseCell(col('level'), ' 7 ')).toEqual({ ok: true, value: 7 });
    expect(parseCell(col('level'), '10')).toEqual({ ok: false, error: 'at most 9' });
    expect(parseCell(col('level'), '-1')).toEqual({ ok: false, error: 'at least 0' });
    expect(parseCell(col('level'), 'x')).toMatchObject({ ok: false });
    expect(parseCell(col('level'), '')).toMatchObject({ ok: false });
    expect(parseCell(col('derived'), '1')).toEqual({ ok: false, error: 'derived is read only' });
    expect(parseCell({ ...col('label'), kind: 'boolean' }, true)).toEqual({ ok: true, value: true });
    expect(parseCell({ ...col('label'), kind: 'complex' }, 'x')).toMatchObject({ ok: false });
  });

  it('addresses an entry and shows a cell', () => {
    const list = (address: ChannelList['address']) => ({ list: 'l', path: 'p', address, fixed_size: null, create: true, delete: true }) as ChannelList;
    expect(slotOf(list('position'), { slot: 9 }, 4)).toBe(4);
    expect(slotOf(list('slot'), { slot: 9 }, 4)).toBe(9);
    expect(slotOf(list('id'), { id: 7 }, 4)).toBe(7);
    expect(slotOf(list('id'), {}, 4)).toBeUndefined();
    expect(cellText({ a: 'x', b: true, c: 2 }, { ...col('label'), key: 'a' })).toBe('x');
    expect(cellText({ b: true }, { ...col('label'), key: 'b' })).toBe('yes');
    expect(cellText({ b: false }, { ...col('label'), key: 'b' })).toBe('no');
    expect(cellText({ c: 2 }, { ...col('label'), key: 'c' })).toBe('2');
    expect(cellText({}, col('label'))).toBe('');
  });

  it('reports only the changed values and hints at ranges', () => {
    expect(changedValues({ a: 1, b: 'x' }, { a: 1, b: 'y' })).toEqual({ b: 'y' });
    expect(rangeText({ min: 0, max: 9, unit: 'steps' })).toBe('0 to 9, steps');
    expect(rangeText({ min: 1 })).toBe('at least 1');
    expect(rangeText({ max: 1 })).toBe('at most 1');
    expect(rangeText({})).toBe('');
  });
});

describe('channels: redacted values', () => {
  const M = { redacted: true };
  it('gives the redacted kind to a marker sample whatever the type or choices', () => {
    for (const type of ['bcd_be', 'u16le', 'text', 'bool']) expect(kindOfType(type, null, M)).toBe('redacted');
    expect(kindOfType('u8', ['a', 'b'], M)).toBe('redacted');
    expect(kindOfType('u8', null, { redacted: false })).toBe('number');
    const info = { key: 'k', type: 'bcd_be', choices: null, range: null, unit: null, read_only: false };
    expect(columnOf(info as never, M)).toMatchObject({ kind: 'redacted', editable: false });
  });

  it('shows a marker cell as redacted, finds the marker in a later entry, and refuses a redacted column', () => {
    const later = {
      ...result,
      columns: [COLUMNS[2]],
      entries: [{ slot: 0, level: 3 }, { slot: 1, level: M }],
    } as unknown as ChannelsGetResult;
    const c = columnsOf(later)[0]!;
    expect(c.kind).toBe('redacted');
    expect(cellText({ slot: 1, level: M }, c)).toBe('redacted');
    expect(cellText({ slot: 0, level: 3 }, columnOf(COLUMNS[2] as never))).toBe('3');
    expect(cellText({ slot: 1, level: M }, columnOf(COLUMNS[2] as never))).toBe('redacted');
    const r = parseCell(c, '5');
    expect(r.ok).toBe(false);
    if (!r.ok) expect(r.error).toMatch(/level.*(redacted|secret)/);
  });
});

describe('dependency rules (schema 0.1.12)', () => {
  const info = (extra: Record<string, unknown>) => ({ key: 'k', type: 'u8', choices: null, range: null, unit: null, read_only: false, ...extra }) as never;

  it('a field the core says is not editable is a locked column with a reason that names the condition field', () => {
    const c = columnOf(info({ editable: false, blocked_by: 'm', condition: { field: 'm', op: 'eq', value: 'a', values: null }, effects: [] }));
    expect(c).toMatchObject({ editable: false, blockedBy: 'm', reason: 'locked: m must be a', readOnly: false });
    expect(columnOf(info({ editable: false, blocked_by: 'm', condition: null, effects: [] })).reason).toBe('locked by m');
    expect(conditionText({ field: 'm', op: 'not_in', value: null, values: ['a', 'b'] } as never)).toBe('m must not be one of a, b');
    // an older result without the keys is editable
    expect(columnOf(info({}))).toMatchObject({ editable: true, blockedBy: null, reason: null, effects: [] });
    expect(columnOf(info({ read_only: true })).editable).toBe(false);
  });

  it('a parse of an edit on a locked field is refused without a call and names the condition field', () => {
    const locked = columnOf(info({ editable: false, blocked_by: 'm', condition: { field: 'm', op: 'eq', value: 'a', values: null }, effects: [] }));
    expect(parseCell(locked, '5')).toEqual({ ok: false, error: 'k is locked: m must be a' });
    const free = columnOf(info({}));
    expect(parseCell(free, '5')).toEqual({ ok: true, value: 5 });
    expect(parseCell(free, '5', 'locked by m')).toEqual({ ok: false, error: 'k is locked by m' });
  });

  it('lockedKeys lists the locked fields of one entry, with the reason from the column condition', () => {
    const result = {
      pack: 'p',
      list: 'l',
      count: 2,
      columns: [info({ key: 'dwell', editable: true, condition: { field: 'mode', op: 'ne', value: 'AM', values: null }, effects: [] })],
      entries: [],
      locked: [{ slot: 2, key: 'dwell', blocked_by: 'mode' }],
    } as never;
    expect(Object.fromEntries(lockedKeys(result, 2))).toEqual({ dwell: 'locked: mode must not be AM' });
    expect(lockedKeys(result, 1).size).toBe(0);
    expect(lockedKeys(result, undefined).size).toBe(0);
    expect(lockedKeys(null, 2).size).toBe(0);
  });

  it('hides the value a declared effect sets on a secret target, and the when-value of a secret field', () => {
    const eff = [{ target: 'lock_code', action: 'set', value: 4321, when: null }];
    expect(describeEffects(eff as never, new Set(['lock_code']))).toEqual(['sets lock_code to redacted']);
    expect(describeEffects(eff as never)).toEqual(['sets lock_code to 4321']);
    const when = [{ target: 'volume', action: 'set', value: 8, when: { op: 'eq', value: 'hunter2', values: null } }];
    expect(describeEffects(when as never, new Set(), true)[0]).not.toContain('hunter2');
    expect(describeEffects(when as never)[0]).toContain('hunter2');
  });

  it('shows a plain value of a redacted column as the placeholder', () => {
    const c = columnOf({ key: 'level', type: 'u8', choices: null, range: null, unit: null, read_only: false } as never, { redacted: true });
    expect(cellText({ slot: 1, level: 'hunter2' }, c)).toBe('redacted');
  });

  it('describes the declared side effects', () => {
    expect(
      describeEffects([
        { target: 'power', action: 'set', value: 1, when: { op: 'eq', value: 'AM', values: null } },
        { target: 'dwell', action: 'reset', value: null, when: { op: 'not_in', value: null, values: ['FM', 'NFM'] } },
        { target: 'x', action: 'reset', value: null, when: null },
      ] as never),
    ).toEqual(['sets power to 1 when it becomes AM', 'resets dwell when it does not become FM, NFM', 'resets x']);
    expect(describeEffects(undefined)).toEqual([]);
  });
});

describe('presentation data in a column', () => {
  const info = { key: 'freq', type: 'u32', choices: null, range: { min: 0, max: 999000000 }, unit: 'Hz', read_only: false, label: 'Frequency', display_unit: 'MHz', display_format: { divisor: 1000000, decimals: 3 }, group: 'Main', order: 1 };
  const column = columnOf(info as never, 145500000);

  it('carries the label, the display unit, the display format, the group and the order', () => {
    expect(column).toMatchObject({ label: 'Frequency', display_unit: 'MHz', group: 'Main', order: 1, display_format: { divisor: 1000000, decimals: 3 } });
  });

  it('shows and parses display units only where the advanced shell asks for it', () => {
    expect(cellText({ freq: 145500000 }, column)).toBe('145500000');
    expect(shownText({ freq: 145500000 }, column)).toBe('145.500');
    expect(parseCell(column, '145.5', null, true)).toEqual({ ok: true, value: 145500000 });
    expect(parseCell(column, '145500000')).toEqual({ ok: true, value: 145500000 });
    expect(parseCell(column, '0.0000001', null, true).ok).toBe(false);
    expect(shownRange(column)).toContain('MHz');
    expect(shownRange({ min: 1, max: 2, unit: 'Hz' })).toBe('1 to 2, Hz');
  });
});
