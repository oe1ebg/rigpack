import { describe, expect, it } from 'vitest';
import { formatBytes, hex, hexByte, isRedacted, plural, shortValue } from '../../src/logic/format.js';

describe('format', () => {
  it('formats hex and sizes', () => {
    expect(hex(255)).toBe('0x0000FF');
    expect(hexByte(10)).toBe('0A');
    expect(formatBytes(12)).toBe('12 bytes');
    expect(formatBytes(2048)).toBe('2.0 KiB');
    expect(formatBytes(3 * 1024 * 1024)).toBe('3.00 MiB');
  });

  it('shows a value on one line and cuts long ones', () => {
    expect(shortValue(undefined)).toBe('(absent)');
    expect(shortValue('a')).toBe('"a"');
    expect(shortValue({ a: 1 })).toBe('{"a":1}');
    expect(shortValue('x'.repeat(100), 10)).toHaveLength(10);
  });

  it('knows the redaction marker by the value: exactly one key redacted equal to true', () => {
    expect(isRedacted({ redacted: true })).toBe(true);
    for (const v of [{ redacted: false }, { redacted: true, x: 1 }, { redacted: 1 }, {}, { x: true }, 'redacted', null, undefined, 0, 1, true, false, [], [true], ['redacted']]) {
      expect(isRedacted(v)).toBe(false);
    }
  });

  it('pluralises', () => {
    expect(plural(1, 'finding')).toBe('1 finding');
    expect(plural(2, 'finding')).toBe('2 findings');
    expect(plural(2, 'entry', 'entries')).toBe('2 entries');
  });
});
