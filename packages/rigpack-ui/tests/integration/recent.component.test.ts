// @vitest-environment jsdom
// Integration tier: which session sources reach the host's recent-files list (the real session over the real rigpack-js).
import path from 'node:path';
import { describe, expect, it } from 'vitest';
import { recordOpens } from '../../src/logic/host.js';
import { createSession } from '../../src/logic/session.js';
import { PACKS, api, baseOf, editCase, memoryPlatform, readJson } from './support.js';

const firstCase = (pack: (typeof PACKS)[number]) => {
  const name = Object.keys(readJson<{ files: Record<string, unknown> }>('MANIFEST.json').files)
    .map((k) => k.split('/'))
    .filter((p) => p[0] === pack && p[1] === 'api_edits' && p[2]?.endsWith('.json'))
    .map((p) => (p[2] ?? '').slice(0, -'.json'.length))[0];
  return editCase(pack, name ?? '');
};

describe.each(PACKS)('%s: the recent-files list', (pack) => {
  const c = firstCase(pack);
  const bytes = baseOf(c);
  const name = path.basename(c.base);

  it('takes a file that is opened, not a radio image, an import or a revert', async () => {
    const session = createSession(api);
    const names: string[] = [];
    const stop = recordOpens(session, (f) => names.push(f.name));
    expect(session.open(name, bytes)).toBe(true);
    expect(names).toEqual([name]);
    // an image read from a radio
    expect(session.openImage('radio.img', bytes)).toBe(true);
    expect(names).toEqual([name]);
    // a revert
    expect(session.revert()).toBe(true);
    expect(names).toEqual([name]);
    // an import of a document as text, and as a file
    const text = api.documentToYaml(api.exportDocument(bytes, { lossless: true }));
    expect(session.importText(text, 'pasted.yaml')).toBe(true);
    expect(session.importFile({ name: 'doc.yaml', bytes: new TextEncoder().encode(text) })).toBe(true);
    expect(await session.importWith(memoryPlatform({ files: [{ name: 'doc2.yaml', bytes: new TextEncoder().encode(text) }] }))).toBe(true);
    expect(names).toEqual([name]);
    // a file opened after all of that is still recorded
    expect(session.open('later.bin', bytes)).toBe(true);
    expect(names).toEqual([name, 'later.bin']);
    stop();
  });
});
