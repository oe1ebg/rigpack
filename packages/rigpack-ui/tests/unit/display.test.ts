import { describe, expect, it } from 'vitest';
import { OTHER_GROUP, displayRange, fromDisplay, groupFields, headerText, labelOf, toDisplay } from '../../src/logic/display.js';

const MHZ = { divisor: 1_000_000, decimals: 4 };

describe('toDisplay and fromDisplay', () => {
  it('shows the declared decimals and keeps every further digit', () => {
    expect(toDisplay(145_500_000, MHZ)).toBe('145.5000');
    expect(toDisplay(145_512_345, MHZ)).toBe('145.512345');
    expect(toDisplay(0, MHZ)).toBe('0.0000');
    expect(toDisplay(-1_500_000, MHZ)).toBe('-1.5000');
    expect(toDisplay(7, undefined)).toBe('7');
    expect(toDisplay(1.5, MHZ)).toBe('1.5');
  });

  it('shows a divisor that is not a power of ten without losing the value', () => {
    expect(toDisplay(1, { divisor: 8, decimals: 0 })).toBe('0.125');
    expect(fromDisplay('0.125', { divisor: 8, decimals: 0 })).toEqual({ ok: true, value: 1 });
  });

  it('round-trips every integer of a set that covers the limits and nonzero last digits', () => {
    const values = [0, 1, 7, 9, 10, 99, 100_001, 144_999_999, 145_000_001, 999_999_999, 4_294_967_295, 9_007_199_254_740_991];
    for (let v = 1; v < 3_000_000; v += 99_991) values.push(v);
    for (const v of values) {
      expect(fromDisplay(toDisplay(v, MHZ), MHZ), String(v)).toEqual({ ok: true, value: v });
      if (v !== 0) expect(fromDisplay(toDisplay(-v, MHZ), MHZ), String(-v)).toEqual({ ok: true, value: -v });
    }
  });

  it('refuses text that is not a whole document value, not a number or out of range', () => {
    expect(fromDisplay('145.5000001', MHZ)).toMatchObject({ ok: false });
    expect(fromDisplay('abc', MHZ)).toMatchObject({ ok: false });
    expect(fromDisplay('', MHZ)).toMatchObject({ ok: false });
    expect(fromDisplay('1e3', MHZ)).toMatchObject({ ok: false });
    expect(fromDisplay('99999999999999999999', undefined)).toMatchObject({ ok: false, error: 'the value is too large' });
    expect(fromDisplay('1', MHZ, 2_000_000)).toMatchObject({ ok: false, error: 'at least 2.0000' });
    expect(fromDisplay('3', MHZ, undefined, 2_000_000)).toMatchObject({ ok: false, error: 'at most 2.0000' });
    expect(fromDisplay('1,5', MHZ)).toEqual({ ok: true, value: 1_500_000 });
    expect(fromDisplay('12', undefined)).toEqual({ ok: true, value: 12 });
  });
});

describe('labels, ranges and groups', () => {
  it('falls back to the key and shows the unit in the header', () => {
    expect(labelOf('rx_hz', undefined)).toBe('rx_hz');
    expect(labelOf('rx_hz', { label: 'Receive' })).toBe('Receive');
    expect(headerText('rx_hz', { label: 'Receive', display_unit: 'MHz' })).toBe('Receive (MHz)');
    expect(headerText('rx_hz', undefined)).toBe('rx_hz');
  });

  it('gives the range in the display unit', () => {
    const p = { display_unit: 'MHz', display_format: MHZ };
    expect(displayRange(1_000_000, 2_000_000, p, 'Hz')).toBe('1.0000 to 2.0000 MHz');
    expect(displayRange(1_000_000, undefined, p)).toBe('at least 1.0000 MHz');
    expect(displayRange(undefined, 5, undefined, 'dB')).toBe('at most 5 dB');
    expect(displayRange(undefined, undefined, undefined)).toBe('');
  });

  it('shows the document unit only for a range without a display format', () => {
    expect(displayRange(1_000_000, 2_000_000, { display_format: MHZ }, 'Hz')).toBe('1.0000 to 2.0000');
    expect(displayRange(1, 5, { display_unit: 'dB' }, 'Hz')).toBe('1 to 5 dB');
    expect(displayRange(1, 5, {}, 'Hz')).toBe('1 to 5 Hz');
  });

  it('groups declared groups first, the rest in one group of their own, and orders within a group', () => {
    const fields = [
      { key: 'a' },
      { key: 'b', group: 'G', order: 2 },
      { key: 'c', group: 'G', order: 1 },
      { key: 'd', group: 'G' },
      { key: 'e', order: 5 },
      { key: 'f', order: 1 },
    ];
    expect(groupFields(fields).map((g) => [g.group, g.items.map((i) => i.key)])).toEqual([
      ['G', ['c', 'b', 'd']],
      [OTHER_GROUP, ['f', 'e', 'a']],
    ]);
  });

  it('merges a declared group with the text of the ungrouped group into one last group, ordered as a whole', () => {
    const fields = [
      { key: 'a', group: OTHER_GROUP },
      { key: 'b', group: 'G' },
      { key: 'c' },
      { key: 'd', group: OTHER_GROUP, order: 2 },
      { key: 'e', order: 1 },
    ];
    expect(groupFields(fields).map((g) => [g.group, g.items.map((i) => i.key)])).toEqual([
      ['G', ['b']],
      [OTHER_GROUP, ['e', 'd', 'a', 'c']],
    ]);
  });

  it('puts a declared group with that text last also without an ungrouped field', () => {
    expect(groupFields([{ key: 'a', group: OTHER_GROUP }, { key: 'b', group: 'G' }]).map((g) => g.group)).toEqual(['G', OTHER_GROUP]);
  });
});
