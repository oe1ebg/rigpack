// Assertions on one byte fixture of the conformance corpus, shared by the integration tests. They use the package by its
// name, as a user does; none of them branches on a format or a pack.
import { inflateSync } from 'node:zlib';
import { expect } from 'vitest';
import * as rigpack from 'rigpack-js';
import { conformanceDir, hex, readBytes, readJson } from './conformance.js';
import type { FixtureCase } from './conformance.js';

export type Json = null | boolean | number | string | Json[] | { [k: string]: Json };

/** A document with every `b64z` entry replaced by its decoded bytes: two encoders make different zlib streams. */
export function b64zNormalised(v: unknown): unknown {
  if (Array.isArray(v)) return v.map(b64zNormalised);
  if (typeof v === 'object' && v !== null) {
    const out: Record<string, unknown> = {};
    for (const [k, x] of Object.entries(v)) {
      out[k === 'b64z' && typeof x === 'string' ? 'decoded_hex' : k] =
        k === 'b64z' && typeof x === 'string' ? inflateSync(Buffer.from(x, 'base64')).toString('hex') : b64zNormalised(x);
    }
    return out;
  }
  return v;
}

interface FindingRow {
  code: string;
  severity: string;
  rule: string;
  offset?: number | null;
  region: string;
}

export function rows(findings: FindingRow[]): (string | number | null)[][] {
  return findings.map((f) => [f.code, f.severity, f.rule, f.offset ?? null, f.region]);
}

const stem = (file: string): string => file.slice(0, file.lastIndexOf('.'));

export function load(c: FixtureCase): { data: Uint8Array; sidecar: (kind: string) => string[] } {
  return { data: readBytes(c.pack, c.folder, c.file), sidecar: (kind) => [c.pack, c.folder, `${stem(c.file)}.${kind}.json`] };
}

export function expectDetectMatchesSidecar(c: FixtureCase): void {
  const { data, sidecar } = load(c);
  const want = readJson<Record<string, unknown>>(...sidecar('detect'));
  const got = rigpack.detect(data) as unknown as Record<string, unknown>;
  for (const key of ['pack', 'format', 'layout', 'radio', 'size', 'model', 'model_status']) {
    expect(got[key] ?? null, key).toEqual(want[key] ?? null);
  }
  expect(Object.keys(rigpack.info(data)).length).toBeGreaterThan(0);
}

export function expectExportsEqualSidecars(c: FixtureCase): void {
  const { data, sidecar } = load(c);
  for (const [mode, lossless] of [
    ['plain', false],
    ['lossless', true],
  ] as const) {
    const doc = rigpack.exportDocument(data, { lossless });
    expect(b64zNormalised(doc), mode).toEqual(b64zNormalised(readJson(...sidecar(mode))));
  }
}

export function expectLosslessBuildIsByteIdentical(c: FixtureCase): void {
  const { data } = load(c);
  const built = rigpack.build(rigpack.exportDocument(data, { lossless: true }), { template: data });
  expect(hex(built.data)).toBe(hex(data));
  expect(built.errors).toBe(0);
}

export function expectRegionsTileAndDump(c: FixtureCase): void {
  const { data } = load(c);
  const regions = rigpack.regions(data);
  const keys = regions.map((r) => r.key);
  expect(keys.length).toBeGreaterThan(0);
  expect(new Set(keys).size).toBe(keys.length);
  for (const key of keys.slice(0, 6)) {
    const d = rigpack.dump(data, key);
    expect(d.region).toBe(key);
  }
  expect(rigpack.diff(data, data).differs).toBe(false);
}

export function expectRecordedFindings(c: FixtureCase): void {
  const { data, sidecar } = load(c);
  const want = readJson<{ case?: string; findings: FindingRow[] }>(...sidecar('findings'));
  if (c.folder !== 'files') expect(want.case).toBe(c.name);
  expect(rows(rigpack.check(data).findings as unknown as FindingRow[])).toEqual(rows(want.findings));
}

export function expectYamlRoundTrip(c: FixtureCase): void {
  const { data } = load(c);
  const doc = rigpack.exportDocument(data, { lossless: true });
  expect(rigpack.documentFromYaml(rigpack.documentToYaml(doc))).toEqual(doc);
}

export { conformanceDir };
