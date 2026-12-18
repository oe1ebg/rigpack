// Unit tier: the pack options of export and build (ADR 0047), on a file made up in the test (data-free).
import { describe, expect, it } from 'vitest';
import '../support/init.js';
import * as rigpack from '../../src/index.js';
import { RigpackError } from '../../src/index.js';
import { blankImage } from '../support/synthetic.js';

function refusal(f: () => unknown): RigpackError {
  try {
    f();
  } catch (e) {
    expect(e).toBeInstanceOf(RigpackError);
    return e as RigpackError;
  }
  throw new Error('did not throw');
}

describe('pack options', () => {
  it('passes them to export and build', () => {
    const image = blankImage();
    const plain = rigpack.exportDocument(image, { lossless: true });
    expect(rigpack.exportDocument(image, { lossless: true, options: { region: 'a' } })).toEqual(plain);
    const shifted = rigpack.exportDocument(image, { lossless: true, options: { region: 'b' } });
    expect(JSON.stringify(shifted)).toContain('"tx_hz":');
    expect(JSON.stringify(plain)).not.toContain('"tx_hz":');
    const built = rigpack.build(shifted, { template: image, options: { region: 'b' }, force: true });
    expect(built.data).toEqual(image);
    expect(refusal(() => rigpack.build(shifted, { template: image })).message).toContain('tx_hz');
  });

  it('refuses an unknown option, a refused value and a value that is no string', () => {
    const image = blankImage();
    for (const [options, named] of [
      [{ colour: 'red' }, 'colour'],
      [{ region: 'c' }, 'region'],
      [{ region: 2 }, 'region'],
    ] as const) {
      const e = refusal(() => rigpack.exportDocument(image, { options }));
      expect(e.kind).toBe('request');
      expect(e.message).toContain(named);
    }
  });
});
