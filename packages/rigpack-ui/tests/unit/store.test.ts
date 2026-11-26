import { describe, expect, it } from 'vitest';
import { writable } from '../../src/logic/store.js';

describe('store', () => {
  it('calls a subscriber at once and on every change, not on an equal value', () => {
    const s = writable(1);
    const seen: number[] = [];
    const off = s.subscribe((v) => seen.push(v));
    s.set(2);
    s.set(2);
    s.update((v) => v + 1);
    off();
    s.set(9);
    expect(seen).toEqual([1, 2, 3]);
    expect(s.get()).toBe(9);
  });
});
