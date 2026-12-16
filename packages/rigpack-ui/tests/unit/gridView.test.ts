import { describe, expect, it } from 'vitest';
import type { Column } from '../../src/logic/channels.js';
import { ariaSort, gridRows, isVisible, moveRule, nextSort, viewIsChanged } from '../../src/state/gridView.js';

const col = (key: string, kind: Column['kind']): Column => ({ key, type: kind === 'number' ? 'u32' : 'text', kind, choices: null, readOnly: false, editable: true, blockedBy: null, reason: null, effects: [] });
const columns = [col('name', 'text'), col('hz', 'number')];
const entries = [
  { name: 'b', hz: 100 },
  { name: 'a', hz: 9 },
  { name: 'c', hz: 100 },
  { name: 'A2', hz: 20 },
];
const none = { find: '', sort: null, filters: {} };
const order = (o: Parameters<typeof gridRows>[2]): number[] => gridRows(entries, columns, o).rows.map((r) => r.index);

describe('gridRows', () => {
  it('keeps the stored order without a sort and counts the entries', () => {
    expect(order(none)).toEqual([0, 1, 2, 3]);
    expect(gridRows(entries, columns, { ...none, find: 'a' }).count).toBe('2 of 4 entries');
    expect(gridRows([entries[0] as never], columns, none).count).toBe('1 of 1 entry');
  });

  it('sorts numbers by document value and keeps the stored order of equal values, in both directions', () => {
    expect(order({ ...none, sort: { key: 'hz', direction: 'asc' } })).toEqual([1, 3, 0, 2]);
    expect(order({ ...none, sort: { key: 'hz', direction: 'desc' } })).toEqual([0, 2, 3, 1]);
    expect(order({ ...none, sort: { key: 'name', direction: 'asc' } })).toEqual([1, 3, 0, 2]);
  });

  it('combines the search and the filters, and ignores a filter on an unknown column', () => {
    expect(order({ find: 'a', sort: null, filters: { hz: '20' } })).toEqual([3]);
    expect(order({ find: '', sort: null, filters: { nope: 'x', name: ' ' } })).toEqual([0, 1, 2, 3]);
    expect(order({ find: '', sort: { key: 'nope', direction: 'asc' }, filters: {} })).toEqual([0, 1, 2, 3]);
  });

  it('tells which entries are visible', () => {
    const rows = gridRows(entries, columns, { ...none, find: 'c' }).rows;
    expect(isVisible(rows, 2)).toBe(true);
    expect(isVisible(rows, 0)).toBe(false);
  });
});

describe('sort state', () => {
  it('goes ascending, descending, back to the stored order, and starts again on another column', () => {
    const a = nextSort(null, 'x');
    expect(a).toEqual({ key: 'x', direction: 'asc' });
    const d = nextSort(a, 'x');
    expect(d).toEqual({ key: 'x', direction: 'desc' });
    expect(nextSort(d, 'x')).toBeNull();
    expect(nextSort(d, 'y')).toEqual({ key: 'y', direction: 'asc' });
    expect([ariaSort(a, 'x'), ariaSort(d, 'x'), ariaSort(a, 'y')]).toEqual(['ascending', 'descending', 'none']);
  });
});

describe('moveRule', () => {
  const list = (address: 'slot' | 'position' | 'id') => ({ list: 'l', path: 'p', address, fixed_size: null, create: true, delete: true });
  it('offers each action as the address allows and says why not', () => {
    expect(moveRule(list('position'), none)).toEqual({ step: true, to: true, reason: '' });
    expect(moveRule(list('position'), { ...none, find: 'x' })).toMatchObject({ step: false, to: true });
    expect(moveRule(list('position'), { ...none, find: 'x' }).reason).not.toBe('');
    expect(moveRule(list('slot'), none)).toMatchObject({ step: false, to: true });
    expect(moveRule(list('id'), none)).toMatchObject({ step: false, to: false });
    expect(moveRule(list('id'), none).reason).not.toBe('');
  });
  it('knows a changed view', () => {
    expect(viewIsChanged(none)).toBe(false);
    expect(viewIsChanged({ ...none, filters: { a: 'x' } })).toBe(true);
    expect(viewIsChanged({ ...none, sort: { key: 'a', direction: 'asc' } })).toBe(true);
  });
});
