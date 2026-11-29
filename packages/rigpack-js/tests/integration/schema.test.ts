// Integration tier: the generated document schemas (ADR 0033 WP6) through the built package: the plain and the lossless
// export of every fixture validates, and every invalid case of `<pack>/schema/` is refused with exactly its violations.
import { readdirSync } from 'node:fs';
import path from 'node:path';
import { describe, expect, it } from 'vitest';
import * as rigpack from 'rigpack-js';
import { PACKS, byteFiles, conformanceDir, readBytes, readJson } from '../support/conformance.js';

interface SchemaCase {
  format: string;
  lossless: boolean;
  document: never;
  mutated: string;
  violations: { path: string; keyword: string }[];
}

const CASES = Object.keys(PACKS).flatMap((pack) =>
  readdirSync(path.join(conformanceDir, pack, 'schema'))
    .filter((n) => n.endsWith('.json'))
    .sort()
    .map((n) => ({ pack, name: n.slice(0, -5) })),
);

describe('the generated document schemas', () => {
  it('validate the plain and the lossless export of every fixture', () => {
    let n = 0;
    for (const f of [...byteFiles('files')]) {
      const data = readBytes(f.pack, f.folder, f.file);
      for (const lossless of [false, true]) {
        const doc = rigpack.exportDocument(data, { lossless });
        const r = rigpack.validateDocument(doc, { lossless });
        expect(r.violations, `${f.name} ${lossless ? 'lossless' : 'plain'}`).toEqual([]);
        n += 1;
      }
    }
    expect(n).toBeGreaterThan(40);
  });

  it('refuse every invalid case with exactly its violations and never repeat the mutated value', () => {
    expect(CASES.length).toBeGreaterThanOrEqual(16);
    for (const c of CASES) {
      const k = readJson<SchemaCase>(c.pack, 'schema', `${c.name}.json`);
      const r = rigpack.validateDocument(k.document, { format: k.format, lossless: k.lossless });
      const got = r.violations.map((v) => `${v.path} ${v.keyword}`).sort();
      expect(got, c.name).toEqual(k.violations.map((v) => `${v.path} ${v.keyword}`).sort());
      if (k.mutated !== '') expect(JSON.stringify(r), c.name).not.toContain(k.mutated);
    }
  });
});
