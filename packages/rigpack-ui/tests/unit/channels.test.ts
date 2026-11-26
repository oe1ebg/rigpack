import type { ChannelList, ChannelsGetResult } from 'rigpack-js';
import { describe, expect, it } from 'vitest';
import { cellText, changedValues, columnOf, columnsOf, kindOfType, parseCell, rangeText, slotOf } from '../../src/logic/channels.js';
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
