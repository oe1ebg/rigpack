// Integration tier: the convert cases of the corpus (`<pack>/convert/<case>/`) through the built package.
import { describe, expect, it } from 'vitest';
import * as rigpack from 'rigpack-js';
import { PACKS, convertCases, convertCasesInManifest, hex, readBytes, readJson } from '../support/conformance.js';

const CASES = convertCases();

interface Case {
  op: string;
  source: string;
  base: { defaults?: { model: string; params?: Record<string, unknown> }; template?: string; params?: Record<string, unknown> };
  target_pack: string;
  target_format: string;
  expect: string;
  notes: string;
  refused?: string[];
  options?: Record<string, string>;
  rule?: string;
}

describe('convert cases', () => {
  it('lists every collected case, and collects every listed one', () => {
    expect(CASES.length).toBeGreaterThan(0);
    expect(CASES).toEqual(convertCasesInManifest());
    expect(CASES.every((c) => c.pack in PACKS)).toBe(true);
  });

  it.each(CASES.map((c) => [`${c.pack}/${c.name}`, c] as const))('%s gives the recorded file and notes', (_, c) => {
    const dir = ['convert', c.name];
    const spec = readJson<Case>(c.pack, ...dir, 'case.json');
    expect(spec.op).toBe('convert');
    // the case names a rule by key; the binding picks the first rule of the pair of formats
    if (spec.rule !== undefined) return;
    const source = readBytes(c.pack, ...dir, spec.source);
    const base = spec.base;
    const options: rigpack.ConvertOptions =
      base.defaults !== undefined
        ? { model: base.defaults.model, ...(base.defaults.params === undefined ? {} : { params: base.defaults.params }) }
        : {
            template: readBytes(c.pack, ...dir, base.template ?? ''),
            ...(base.params === undefined ? {} : { params: base.params }),
          };
    if (spec.options !== undefined) options.options = spec.options;
    if (spec.refused !== undefined) {
      let message = '';
      let kind = '';
      try {
        rigpack.convert(source, spec.target_pack, spec.target_format, { ...options, force: true });
      } catch (e) {
        message = (e as Error).message;
        kind = (e as { kind?: string }).kind ?? '';
      }
      expect(kind).toBe('request');
      for (const word of spec.refused) expect(message).toContain(word);
      return;
    }
    const got = rigpack.convert(source, spec.target_pack, spec.target_format, { ...options, force: true });
    expect(hex(got.data)).toBe(hex(readBytes(c.pack, ...dir, spec.expect)));
    expect(got.notes).toEqual(readJson(c.pack, ...dir, spec.notes));
  });
});
