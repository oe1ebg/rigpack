import type { CheckReport } from 'rigpack-js';
import { describe, expect, it } from 'vitest';
import { summarize, whereOf } from '../../src/logic/findings.js';
import { finding } from './support.js';

const report = (findings: Array<Record<string, unknown>>): CheckReport => ({ ok: findings.length === 0, findings, notes: [], format: 'x' }) as unknown as CheckReport;

describe('findings', () => {
  it('has no findings for no report', () => {
    expect(summarize(null)).toMatchObject({ headline: 'no findings', level: 'ok', items: [] });
  });

  it('puts errors first and counts both severities', () => {
    const s = summarize(report([finding({ severity: 'warning', code: 'w' }), finding({ code: 'e' })]));
    expect(s.items.map((i) => i.code)).toEqual(['e', 'w']);
    expect(s).toMatchObject({ errors: 1, warnings: 1, level: 'error', headline: '1 error, 1 warning' });
    expect(summarize(report([finding({ severity: 'warning' })])).level).toBe('warning');
  });

  it('says where a finding is', () => {
    expect(whereOf(finding({ path: 'a.b', region: 'r', offset: 255 }) as never)).toBe('a.b · r · offset 0xFF');
    expect(whereOf(finding({ offset: null, region: '' }) as never)).toBe('');
  });
});
