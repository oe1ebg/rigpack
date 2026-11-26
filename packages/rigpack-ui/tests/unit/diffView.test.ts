import type { DiffReport } from 'rigpack-js';
import { describe, expect, it } from 'vitest';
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
