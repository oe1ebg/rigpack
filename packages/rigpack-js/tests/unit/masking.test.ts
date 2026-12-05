// Unit tier: keyed masking (ADR 0033 WP5, schema 0.1.13) through the built module. The seeds of a plain build come from the
// host's Web Crypto; the test makes its input in memory (data-free) and checks the visible facts: a fresh seed on every
// build, the same plain values, and a fresh seed after an applied edit.
import { describe, expect, it } from 'vitest';
import '../support/init.js';
import * as rigpack from '../../src/index.js';

type Doc = Parameters<typeof rigpack.build>[0];

const plain = {
  radio: 'TP-1',
  pack: 'toypacket',
  layout: 'main',
  source: { format: 'tp_masked' },
  header: { magic: 'TPMK', model: 'TP1A' },
  settings: { callsign: 'OE1ABC', passcode: 'sesame', gain: 7 },
} as unknown as Doc;

/** The seeds of a masked file: the 4 bytes after the callsign and the 2 bytes after the passcode. */
function seeds(data: Uint8Array): string {
  return Buffer.from(data.slice(16, 20)).toString('hex') + Buffer.from(data.slice(26, 28)).toString('hex');
}

describe('keyed masking', () => {
  it('builds the same plain document twice with different stored seeds and the same plain values', () => {
    const a = rigpack.build(plain).data;
    const b = rigpack.build(plain).data;
    expect(a.length).toBe(29);
    expect(seeds(a)).not.toBe(seeds(b));
    const settings = (data: Uint8Array) => (rigpack.exportDocument(data) as unknown as { settings: object }).settings;
    expect(settings(a)).toEqual(settings(b));
    expect((settings(a) as { callsign: string }).callsign).toBe('OE1ABC');
    expect(settings(a)).not.toHaveProperty('callsign_seed');
  });

  it('keeps the stored seed in the lossless document and gives the file back', () => {
    const file = rigpack.build(plain).data;
    const lossless = rigpack.exportDocument(file, { lossless: true }) as unknown as { settings: Record<string, string> };
    expect(lossless.settings.callsign_seed).toHaveLength(8);
    expect(lossless.settings.passcode_seed).toHaveLength(4);
    const back = rigpack.build(lossless as unknown as Doc, { template: file }).data;
    expect(Buffer.from(back).equals(Buffer.from(file))).toBe(true);
  });

  it('stores a fresh seed after an applied settings edit and keeps the values', () => {
    const file = rigpack.build(plain).data;
    const doc = rigpack.exportDocument(file, { lossless: true });
    const edited = rigpack.settingsSet(doc, 'gain', 3, { template: file });
    expect(edited.applied).toBe(true);
    expect(seeds(edited.data as Uint8Array)).not.toBe(seeds(file));
    const after = rigpack.exportDocument(edited.data as Uint8Array) as unknown as { settings: Record<string, unknown> };
    expect(after.settings.gain).toBe(3);
    expect(after.settings.callsign).toBe('OE1ABC');
    // the seed is no setting
    const keys = rigpack.settingsGet(doc, { template: file }).settings.map((s) => s.key);
    expect(keys).toContain('callsign');
    expect(keys.some((k) => k.endsWith('_seed'))).toBe(false);
  });

  it('refuses a lossless seed of the wrong width without showing it', () => {
    const file = rigpack.build(plain).data;
    const lossless = rigpack.exportDocument(file, { lossless: true }) as unknown as { settings: Record<string, string> };
    lossless.settings.callsign_seed = 'abcd';
    let message = '';
    try {
      rigpack.build(lossless as unknown as Doc, { template: file });
    } catch (e) {
      message = (e as Error).message;
    }
    expect(message).not.toBe('');
    expect(message).toContain('callsign_seed');
    expect(message).not.toContain('abcd');
  });
});
