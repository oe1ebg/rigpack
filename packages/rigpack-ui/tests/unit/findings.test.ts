import type { CheckReport } from 'rigpack-js';
import { describe, expect, it } from 'vitest';
import { findingTarget, summarize, whereOf } from '../../src/logic/findings.js';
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

describe('findingTarget', () => {
  const lists = [
    { list: 'a.slots', path: 'slots', address: 'slot', fixed_size: null, create: true, delete: true },
    { list: 'a.pos', path: 'rows', address: 'position', fixed_size: null, create: true, delete: true },
    { list: 'a.ids', path: 'items', address: 'id', fixed_size: null, create: true, delete: true },
  ] as const;
  // what the core returns: only the slots in use
  const entries: Record<string, Array<Record<string, unknown>>> = {
    'a.slots': [{ slot: 4, v: 1 }, { slot: 9, v: 2 }],
    'a.pos': [{ v: 1 }, { v: 2 }],
    'a.ids': [{ id: 7, v: 1 }],
  };
  const target = (path: string) => findingTarget(lists, path, (l) => entries[l.list] ?? []);

  it('addresses an entry by slot, by position and by id', () => {
    expect(target('slots.9.v')).toEqual({ list: 'a.slots', slot: 9, field: 'v' });
    expect(target('slots.1.v')).toBeNull();
    expect(target('rows.1.v')).toEqual({ list: 'a.pos', slot: 1, field: 'v' });
    expect(target('items.0.v')).toEqual({ list: 'a.ids', slot: 7, field: 'v' });
  });

  it('has no target for a path that is not a field of an entry', () => {
    for (const p of ['', 'settings.volume', 'slots.1', 'slots.x.v', 'slots.5.v', 'slots.-1.v', 'slots.0.']) {
      expect(target(p), p).toBeNull();
    }
  });
});
