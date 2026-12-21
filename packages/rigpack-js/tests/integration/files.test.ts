// Integration tier: the conformance file corpus through the built package (imported by its name, so dist/ and wasm-pkg/
// are used, not src/). Every list is built twice, from the manifest and from the directories, and the two must agree: a
// fixture that is missing or that nobody listed fails a test instead of being skipped.
import { describe, expect, it } from 'vitest';
import * as rigpack from 'rigpack-js';
import { PACKS, byteFiles, fromDirectory, fromManifest } from '../support/conformance.js';
import {
  expectDetectMatchesSidecar,
  expectExportsEqualSidecars,
  expectLosslessBuildIsByteIdentical,
  expectRecordedFindings,
  expectRegionsTileAndDump,
  expectYamlRoundTrip,
  load,
} from '../support/shared-files.js';

const FILES = byteFiles('files');
const CHECKS = byteFiles('check');
const id = (c: { pack: string; name: string }): string => `${c.pack}/${c.name}`;

describe('the corpus', () => {
  it('lists every collected fixture, and collects every listed one', () => {
    for (const pack of Object.keys(PACKS)) {
      for (const folder of ['files', 'check']) {
        const listed = fromManifest(pack, folder);
        expect(listed.length, `${pack}/${folder}`).toBeGreaterThan(0);
        expect(listed, `${pack}/${folder}`).toEqual(fromDirectory(pack, folder));
      }
    }
    const count = (folder: string): number => Object.keys(PACKS).reduce((n, p) => n + fromManifest(p, folder).length, 0);
    expect(FILES.length).toBe(count('files'));
    expect(CHECKS.length).toBe(count('check'));
  });
});

describe.each(FILES.map((c) => [id(c), c] as const))('files/%s', (_, c) => {
  it('is detected as its sidecar says', () => expectDetectMatchesSidecar(c));
  it('exports the documents of its sidecars', () => expectExportsEqualSidecars(c));
  it('exports (lossless) and builds back byte for byte', () => expectLosslessBuildIsByteIdentical(c));
  it('has regions that tile the file, and every region dumps', () => expectRegionsTileAndDump(c));
  it('round-trips its lossless document through YAML', () => expectYamlRoundTrip(c));
});

describe.each([...FILES, ...CHECKS].map((c) => [`${c.folder}/${id(c)}`, c] as const))('%s', (_, c) => {
  it('checks to the recorded findings', () => expectRecordedFindings(c));
});

describe('a built file with check errors', () => {
  it('is refused without force and returned with force', () => {
    let refused = 0;
    for (const c of CHECKS) {
      const { data } = load(c);
      let doc;
      try {
        doc = rigpack.exportDocument(data, { lossless: true });
      } catch {
        continue; // a mutant that does not even export has nothing to build
      }
      if (rigpack.check(data).findings.every((f) => f.severity !== 'error')) continue;
      let error: unknown;
      try {
        rigpack.build(doc, { template: data });
      } catch (e) {
        error = e;
      }
      if (error === undefined) continue; // the build repaired what the check found
      expect(error).toBeInstanceOf(rigpack.RigpackError);
      expect((error as rigpack.RigpackError).kind).toBe('refused');
      const forced = rigpack.build(doc, { template: data, force: true });
      expect(forced.data.length).toBeGreaterThan(0);
      expect(forced.errors).toBeGreaterThan(0);
      refused += 1;
    }
    expect(refused).toBeGreaterThan(0);
  });
});

describe('the notes of an import', () => {
  const wrong = CHECKS.find((c) => c.pack === 'toyclone' && c.name === 'load_length_wrong');
  const clean = FILES.find((c) => c.pack === 'toyclone' && c.name === 'container_a');
  const rewritten = [{ code: 'rewritten', path: 'container.load_len', from: 9999, to: 1734 }];
  const slim = (notes: ReadonlyArray<Record<string, unknown>>): unknown =>
    notes.map(({ code, path, from, to }) => ({ code, path, from, to }));

  it('returns the rewritten note of a wrong load length, with and without a template', () => {
    expect(wrong).toBeDefined();
    const { data } = load(wrong!);
    const doc = rigpack.exportDocument(data, { lossless: true });
    const withTemplate = rigpack.build(doc, { template: data });
    expect(slim(withTemplate.notes as never)).toEqual(rewritten);
    // without a template the redacted secret is replaced by its value
    (doc as unknown as { settings: Record<string, unknown> }).settings.lock_code = 1234;
    const bare = rigpack.build(doc);
    expect(slim(bare.notes as never)).toEqual(rewritten);
    expect(JSON.stringify(bare.notes)).not.toContain('1234');
  });

  it('returns no note for a clean container', () => {
    expect(clean).toBeDefined();
    const { data } = load(clean!);
    const doc = rigpack.exportDocument(data, { lossless: true });
    expect(rigpack.build(doc, { template: data }).notes).toEqual([]);
  });
});

