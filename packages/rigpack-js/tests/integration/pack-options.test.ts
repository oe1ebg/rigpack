// Integration tier: the pack options (ADR 0047) through the built package, over a conformance fixture.
import { describe, expect, it } from 'vitest';
import * as rigpack from 'rigpack-js';
import { readBytes } from '../support/conformance.js';

describe('the region option of toyclone', () => {
  it('builds the fixture from a region-b lossless export with region b only', () => {
    const data = readBytes('toyclone', 'files', 'banner_a.tcb');
    const options = { region: 'b' };
    const document = rigpack.exportDocument(data, { lossless: true, options });
    expect(JSON.stringify(document)).toContain('"tx_hz":');
    expect(rigpack.build(document, { template: data, options, force: true }).data).toEqual(data);
    expect(() => rigpack.build(document, { template: data })).toThrow(/tx_hz/);
  });
});
