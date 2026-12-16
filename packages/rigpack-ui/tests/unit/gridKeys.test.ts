import { describe, expect, it } from 'vitest';
import { rowKey } from '../../src/state/gridKeys.js';
import type { RowStep } from '../../src/state/gridKeys.js';

const order = [4, 0, 2, 1];

describe('state/gridKeys', () => {
  it('moves by one visible row, to the first and to the last, in the order of the view', () => {
    expect(rowKey(order, [0], 0, null, 'arrowdown')?.selection).toEqual([2]);
    expect(rowKey(order, [0], 0, null, 'arrowup')?.selection).toEqual([4]);
    expect(rowKey(order, [1], 1, null, 'arrowdown')?.selection).toEqual([1]);
    expect(rowKey(order, [0], 0, null, 'home')?.cursor).toBe(4);
    expect(rowKey(order, [0], 0, null, 'end')?.cursor).toBe(1);
    expect(rowKey(order, [], null, null, 'arrowdown')?.cursor).toBe(4);
    expect(rowKey(order, [], null, null, 'arrowup')?.cursor).toBe(1);
    expect(rowKey([], [], null, null, 'home')).toBeNull();
  });

  it('extends from the row where it started, takes the last row out again and stops at the ends', () => {
    const step = (s: RowStep, key: 'shift+arrowdown' | 'shift+arrowup') => rowKey(order, s.selection, s.cursor, s.range, key);
    const one = rowKey(order, [0], 0, null, 'shift+arrowdown')!;
    expect(one.selection).toEqual([0, 2]);
    const two = step(one, 'shift+arrowdown')!;
    expect(two.selection).toEqual([0, 2, 1]);
    expect(step(two, 'shift+arrowdown')).toBeNull();
    const back = step(two, 'shift+arrowup')!;
    expect(back.selection).toEqual([0, 2]);
    const start = step(back, 'shift+arrowup')!;
    expect(start.selection).toEqual([0]);
    expect(step(start, 'shift+arrowup')!.selection).toEqual([0, 4]);
    expect(rowKey(order, [4], 4, null, 'shift+arrowup')).toBeNull();
  });

  it('extends a selection that the mouse made from the row where it started', () => {
    const rows = [0, 1, 2, 3, 4, 5];
    // downwards: the current row is the last of the block
    expect(rowKey(rows, [0, 1, 2, 3], 3, null, 'shift+arrowdown')?.selection).toEqual([0, 1, 2, 3, 4]);
    expect(rowKey(rows, [0, 1, 2, 3], 3, null, 'shift+arrowup')?.selection).toEqual([0, 1, 2]);
    // upwards: the current row is the first of the block
    expect(rowKey(rows, [2, 3, 4, 1], 1, null, 'shift+arrowup')?.selection).toEqual([4, 3, 2, 1, 0]);
    // the current row is inside the block
    expect(rowKey(rows, [1, 3, 2], 2, null, 'shift+arrowdown')?.selection).toEqual([1, 2, 3]);
    // no contiguous block: the range starts at the current row
    expect(rowKey(rows, [0, 3], 3, null, 'shift+arrowdown')?.selection).toEqual([3, 4]);
  });
});
