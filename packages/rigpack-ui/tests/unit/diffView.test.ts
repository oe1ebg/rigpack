import type { DiffReport } from 'rigpack-js';
import { describe, expect, it } from 'vitest';
import { REDACTED_TEXT } from '../../src/logic/format.js';
import { describeDiff } from '../../src/logic/diffView.js';

describe('diffView', () => {
  it('is empty without a report', () => {
    expect(describeDiff(null)).toEqual({ headline: '', named: [], ranges: [], skipped: null, differs: false });
  });

  it('lists the named values and the byte ranges', () => {
    const report = { radio: 'x', named: [{ path: 'a', old: 1, new: null }], ranges: [{ offset: 16, length: 2, region: 'r' }], bytes_skipped: 'too big', differs: true } as unknown as DiffReport;
    const v = describeDiff(report);
    expect(v.named).toEqual([{ path: 'a', old: '1', new: 'null' }]);
    expect(v.ranges).toEqual([{ offset: '0x000010', length: 2, region: 'r' }]);
    expect(v.headline).toBe('1 value differ; 1 byte range not explained by a value');
    expect(v.skipped).toBe('too big');
  });

  it('says that equal files are equal', () => {
    const report = { radio: 'x', named: [], ranges: [], bytes_skipped: null, differs: false } as unknown as DiffReport;
    expect(describeDiff(report).headline).toContain('identical');
  });
});

describe('diffView secret rows', () => {
  const rep = (named: unknown[]) => ({ radio: 'x', named, ranges: [], bytes_skipped: null, differs: true }) as unknown as DiffReport;
  const m = { redacted: true };
  const secrets = new Set(['pin']);

  it('shows the placeholder for the marker on both sides, or on one side, and says changed', () => {
    const v = describeDiff(rep([{ path: 'settings.pin', old: m, new: m }, { path: 'settings.pin', old: null, new: m }]));
    expect(v.named[0]).toEqual({ path: 'settings.pin', old: REDACTED_TEXT, new: REDACTED_TEXT, change: 'changed' });
    expect(v.named[1]).toEqual({ path: 'settings.pin', old: REDACTED_TEXT, new: REDACTED_TEXT, change: 'changed' });
  });

  it('hides plain values at a path the field data marks secret', () => {
    const v = describeDiff(rep([{ path: 'settings.pin', old: 1111, new: 2222 }, { path: 'settings.pin', old: 5, new: 5 }]), secrets);
    expect(v.named[0]).toEqual({ path: 'settings.pin', old: REDACTED_TEXT, new: REDACTED_TEXT, change: 'changed' });
    expect(v.named[1]?.change).toBe('unchanged');
    expect(JSON.stringify(v)).not.toMatch(/1111|2222/);
    expect(v.headline).toBe('2 values differ');
  });

  it('leaves a non-secret row as it was', () => {
    const v = describeDiff(rep([{ path: 'settings.vol', old: 1, new: 2 }]), secrets);
    expect(v.named).toEqual([{ path: 'settings.vol', old: '1', new: '2' }]);
  });

  it('follows the shared helpers: no key, no secret row', () => {
    const v = describeDiff(rep([{ path: 'settings.pin', old: 1, new: 2 }]), new Set());
    expect(v.named[0]?.old).toBe('1');
  });
});
