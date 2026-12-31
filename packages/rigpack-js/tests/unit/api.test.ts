// Unit tier: the functions through the built module, on files made up in the tests (data-free).
import { describe, expect, it } from 'vitest';
import '../support/init.js';
import * as rigpack from '../../src/index.js';
import { RigpackError } from '../../src/index.js';
import { blankContainer, blankImage, containerWithAnError, imageWithAFinding } from '../support/synthetic.js';

function kindOf(f: () => unknown): string {
  try {
    f();
  } catch (e) {
    expect(e).toBeInstanceOf(RigpackError);
    return (e as RigpackError).kind;
  }
  throw new Error('did not throw');
}

describe('reading a file', () => {
  it('detects, checks and describes it', () => {
    const image = blankImage();
    expect(rigpack.detect(image).pack).toBe('toyclone');
    expect(rigpack.check(image).ok).toBe(true);
    expect(Object.keys(rigpack.info(image)).length).toBeGreaterThan(0);
    expect(rigpack.regions(image).length).toBeGreaterThan(0);
  });

  it('counts every finding as an error with strict', () => {
    const f = imageWithAFinding();
    expect(rigpack.check(f).findings).toHaveLength(1);
    expect(rigpack.check(f, { strict: true }).ok).toBe(false);
    expect(rigpack.check(blankImage(), { strict: true }).ok).toBe(true);
    expect(rigpack.check(blankImage(), {}).ok).toBe(true);
  });

  it('dumps a region, as hex or decoded', () => {
    const image = blankImage();
    const key = rigpack.regions(image)[0]?.key ?? '';
    expect(rigpack.dump(image, key).region).toBe(key);
    const decodable = rigpack.regions(image).filter((r) => r.kind === 'decoded');
    expect(decodable.length).toBeGreaterThan(0);
    const decoded = rigpack.dump(image, decodable[0]?.key ?? '', { decoded: true });
    expect(typeof decoded).toBe('object');
  });

  it('throws request for an unknown region', () => {
    expect(kindOf(() => rigpack.dump(blankImage(), 'no_such_region'))).toBe('request');
    expect(kindOf(() => rigpack.dump(blankImage(), 'no_such_region', { decoded: true }))).toBe('request');
  });

  it('compares two files', () => {
    const a = blankImage();
    const b = blankImage();
    b[30] = 1;
    expect(rigpack.diff(a, a).differs).toBe(false);
    expect(rigpack.diff(a, b).differs).toBe(true);
  });
});

describe('documents', () => {
  it('goes through YAML and back', () => {
    const doc = rigpack.exportDocument(blankImage(), { lossless: true });
    expect(rigpack.documentFromYaml(rigpack.documentToYaml(doc))).toEqual(doc);
    expect(typeof rigpack.documentToYaml(doc)).toBe('string');
  });

  it('exports plain and lossless, and builds them over the file', () => {
    const image = blankImage();
    for (const lossless of [false, true]) {
      const doc = rigpack.exportDocument(image, { lossless });
      const built = rigpack.build(doc, { template: image });
      expect(Buffer.from(built.data).equals(Buffer.from(image))).toBe(true);
      expect(built.errors).toBe(0);
    }
  });

  it('refuses a document value without quoting it, in the message or in the error object', () => {
    const mark = 'ZQXMARK';
    const image = blankImage();
    type Doc = { channels: Record<string, unknown>[]; settings: Record<string, unknown> };
    const edits: [string, (d: Doc) => void][] = [
      ['channels[3]', (d) => (d.channels[3]!.name = mark + mark)],
      ['channels[2]', (d) => (d.channels[2]!.mode = mark)],
      ['squelch', (d) => (d.settings.squelch = mark)],
      ['squelch', (d) => (d.settings.squelch = 97531864209)],
      ['lock_code', (d) => (d.settings.lock_code = mark)],
    ];
    for (const [place, edit] of edits) {
      const doc = rigpack.exportDocument(image, { lossless: true }) as unknown as Doc;
      doc.settings.lock_code = 1234;
      edit(doc);
      let error: unknown;
      try {
        rigpack.build(doc as never, { template: image, force: true });
      } catch (e) {
        error = e;
      }
      expect(error).toBeInstanceOf(RigpackError);
      const shown = `${(error as Error).message} ${JSON.stringify(error)}`;
      expect(shown).toContain(place);
      expect(shown).not.toContain(mark);
      expect(shown).not.toContain('97531864209');
    }
  });

  it('needs a file for a secret the document hides, as a template or not', () => {
    const doc = rigpack.exportDocument(blankImage(), { lossless: true });
    expect(kindOf(() => rigpack.build(doc))).toBe('document');
    expect(kindOf(() => rigpack.build(doc, { template: doc }))).toBe('document');
    expect(kindOf(() => rigpack.build(doc, { to: 'tc_image' }))).toBe('document');
  });

  it('refuses a built file with errors unless forced', () => {
    const c = containerWithAnError();
    const doc = rigpack.exportDocument(c, { lossless: true });
    expect(kindOf(() => rigpack.build(doc, { template: c }))).toBe('refused');
    expect(kindOf(() => rigpack.build(doc, { template: c, force: false }))).toBe('refused');
    const forced = rigpack.build(doc, { template: c, force: true });
    expect(forced.errors).toBeGreaterThan(0);
    expect(forced.data.length).toBe(c.length);
  });
});

describe('convert', () => {
  it('builds over the defaults of a model', () => {
    const got = rigpack.convert(blankContainer(), 'toyclone', 'tc_image', { model: 'TC1A', params: { model: 'TC1A' } });
    expect(got.data.length).toBe(blankImage().length);
    expect(got.format).toBe('tc_image');
  });

  it('builds over a template', () => {
    const got = rigpack.convert(blankImage(), 'toyclone', 'tc_container', { template: blankContainer() });
    expect(got.data.length).toBe(blankContainer().length);
  });

  it('takes the parameters of the rule over a template', () => {
    const template = blankImage();
    const got = rigpack.convert(blankImage(), 'toyclone', 'tc_image', { template, params: { offset_scale: 2 } });
    expect(got.data.length).toBe(template.length);
    expect(kindOf(() => rigpack.convert(blankImage(), 'toyclone', 'tc_image', { template }))).toBe('request');
    expect(
      kindOf(() => rigpack.convert(blankImage(), 'toyclone', 'tc_image', { template, params: { offset_scale: 9 } })),
    ).toBe('request');
  });

  it('takes the pack options of the target', () => {
    const base = { model: 'TC1A', params: { model: 'TC1A' } };
    const c = blankContainer();
    expect(rigpack.convert(c, 'toyclone', 'tc_image', { ...base, options: { region: 'a' } }).format).toBe('tc_image');
    expect(() => rigpack.convert(c, 'toyclone', 'tc_image', { ...base, options: { colour: 'a' } })).toThrow(/colour/);
    expect(kindOf(() => rigpack.convert(c, 'toyclone', 'tc_image', { ...base, options: { colour: 'a' } }))).toBe('request');
    expect(kindOf(() => rigpack.convert(c, 'toyclone', 'tc_image', { ...base, options: { region: 2 } as never }))).toBe('request');
  });

  it('needs exactly one of template and model', () => {
    const c = blankContainer();
    expect(kindOf(() => rigpack.convert(c, 'toyclone', 'tc_image'))).toBe('request');
    expect(kindOf(() => rigpack.convert(c, 'toyclone', 'tc_image', { template: blankImage(), model: 'TC1A' }))).toBe('request');
    expect(kindOf(() => rigpack.convert(c, 'toyclone', 'tc_image', { model: 'TC1A', params: [] as never }))).toBe('request');
  });

  it('is refused on errors unless forced', () => {
    const c = containerWithAnError();
    const options = { template: c };
    expect(kindOf(() => rigpack.convert(blankImage(), 'toyclone', 'tc_container', options))).toBe('refused');
    const forced = rigpack.convert(blankImage(), 'toyclone', 'tc_container', { ...options, force: true });
    expect(forced.errors).toBeGreaterThan(0);
  });
});

describe('arguments', () => {
  it('rejects what is not bytes', () => {
    for (const bad of ['text', [1, 2], null, undefined, {}]) {
      expect(kindOf(() => rigpack.detect(bad as never))).toBe('request');
    }
    expect(kindOf(() => rigpack.diff(blankImage(), 'x' as never))).toBe('request');
  });

  it('accepts a Buffer', () => {
    expect(rigpack.detect(Buffer.from(blankImage())).pack).toBe('toyclone');
  });

  it('rejects an unknown option name, and an options value that is not an object', () => {
    expect(kindOf(() => rigpack.check(blankImage(), { loose: true } as never))).toBe('request');
    expect(kindOf(() => rigpack.exportDocument(blankImage(), { strict: true } as never))).toBe('request');
    expect(kindOf(() => rigpack.check(blankImage(), 'strict' as never))).toBe('request');
    expect(kindOf(() => rigpack.check(blankImage(), [] as never))).toBe('request');
    expect(kindOf(() => rigpack.dump(blankImage(), 'x', { decoded: 'yes' } as never))).toBe('request');
  });

  it('rejects an option of the wrong type', () => {
    expect(kindOf(() => rigpack.check(blankImage(), { strict: 1 } as never))).toBe('request');
    const doc = rigpack.exportDocument(blankImage());
    expect(kindOf(() => rigpack.build(doc, { to: 5 } as never))).toBe('request');
    expect(kindOf(() => rigpack.build(doc, { template: 'x' } as never))).toBe('request');
  });

  it('rejects text arguments that are not text and documents that are not objects', () => {
    expect(kindOf(() => rigpack.documentFromYaml(5 as never))).toBe('request');
    expect(kindOf(() => rigpack.documentToYaml([] as never))).toBe('request');
    expect(kindOf(() => rigpack.build(null as never))).toBe('request');
    expect(kindOf(() => rigpack.convert('x' as never, 'toyclone', 'tc_image', { model: 'TC1A' }))).toBe('request');
    expect(kindOf(() => rigpack.convert(blankContainer(), 5 as never, 'tc_image', { model: 'TC1A' }))).toBe('request');
    expect(kindOf(() => rigpack.convert(blankContainer(), 'toyclone', 'tc_image', { model: 'TC1A', params: 3 as never }))).toBe(
      'request',
    );
  });
});

describe('the dictionaries (ADR 0031)', () => {
  it('looks a key up by key or identifier, with limit and pack', () => {
    const r = rigpack.dictLookup('rd_ident');
    expect(r.count).toBeGreaterThanOrEqual(1);
    expect(r.entries[0]?.dictionary).toBe('toyclone/protocol');
    expect(rigpack.dictLookup('RD_IDENT', { pack: 'toyclone' }).count).toBe(1);
    expect(rigpack.dictLookup('structure', { limit: 0 }).entries).toHaveLength(1);
    expect(rigpack.dictLookup('no-such-key-anywhere')).toEqual({ count: 0, entries: [] });
  });

  it('searches for every word, with limit and pack', () => {
    const r = rigpack.dictSearch('ident', { limit: 2 });
    expect(r.total).toBeGreaterThanOrEqual(r.shown);
    expect(r.hits).toHaveLength(r.shown);
    expect(rigpack.dictSearch('ident zzzzzz')).toEqual({ total: 0, shown: 0, hits: [] });
    expect(rigpack.dictSearch('ident', { pack: 'toypacket' }).hits.every((h) => h.dictionary.startsWith('toypacket/'))).toBe(true);
  });

  it('reports the versions of the kit, the schemas and the packs', () => {
    const v = rigpack.specVersion();
    expect(v.packs.map((p) => p.id)).toEqual(['toyclone', 'toypacket', 'toypacketble']);
    expect(Object.keys(v.schemas)).toContain('binding_api.schema.json');
    const minor = (s: string): string => s.split('.').slice(0, 2).join('.');
    expect(minor(v.binding_api_version)).toBe(minor(String(v.schemas['binding_api.schema.json'])));
  });

  it('describes a command key, and a hex frame with the verdicts of the registered radio', () => {
    const d = rigpack.commandDescribe('toyclone', 'ident_line');
    expect(d.command).toMatchObject({ key: 'ident_line' });
    expect(d.read_path).toBeUndefined();
    const h = rigpack.commandDescribe('toyclone', '54433f0d0a');
    expect(h.command).toBeNull();
    expect(h.read_path).toMatchObject({ verdict: 'admitted', reason: 'admitted', rule: 'rd_ident' });
    expect(h.write_path?.verdict).toBe('admitted');
  });

  it('throws request for an empty key, an unknown pack, a frame that is no key and bad options', () => {
    expect(kindOf(() => rigpack.dictLookup(' '))).toBe('request');
    expect(kindOf(() => rigpack.dictLookup('x', { pack: 'nope' }))).toBe('request');
    expect(kindOf(() => rigpack.dictSearch(' '))).toBe('request');
    expect(kindOf(() => rigpack.dictSearch('x', { pack: 'nope' }))).toBe('request');
    expect(kindOf(() => rigpack.commandDescribe('nope', 'ident'))).toBe('request');
    expect(kindOf(() => rigpack.commandDescribe('toyclone', 'no-such-key'))).toBe('request');
    expect(kindOf(() => rigpack.dictLookup('x', { limit: 1.5 }))).toBe('request');
    expect(kindOf(() => rigpack.dictLookup('x', { bogus: 1 } as never))).toBe('request');
    expect(kindOf(() => rigpack.dictLookup(7 as never))).toBe('request');
  });
});

describe('the serial link', () => {
  const ports = [
    { name: 'p1', kind: 'usb', usb_vendor: 'F00D', usb_product: 'beef' },
    { name: 'toy-modem1', description: 'A Toy Modem' },
    { name: 'p3' },
  ];

  it('classifies ports in order, with no key but the five of a verdict', () => {
    const out = rigpack.classifyPorts(ports);
    expect(out.map((p) => p.class)).toEqual(['programming', 'excluded', 'unclassified']);
    expect(out.map((p) => p.offered)).toEqual([true, false, false]);
    expect(out.map((p) => p.packs)).toEqual([['toyclone'], ['toypacket'], []]);
    for (const p of out) expect(Object.keys(p).sort()).toEqual(['class', 'name', 'offered', 'packs', 'reason']);
    expect(rigpack.classifyPorts([])).toEqual([]);
  });

  it('gives the link settings of toyclone', () => {
    expect(rigpack.linkSettings('toyclone')).toEqual({
      pack: 'toyclone',
      default_baud: 19200,
      allowed_bauds: [19200, 25000, 12500],
      data_bits: 8,
      parity: 'even',
      stop_bits: 1,
      flow_control: 'none',
      details: { inter_frame_ms: 10 },
    });
  });

  it('throws request for malformed ports and an unknown pack, and unsupported for a pack without a serial line', () => {
    expect(kindOf(() => rigpack.classifyPorts('x' as never))).toBe('request');
    expect(kindOf(() => rigpack.classifyPorts([{ name: '' }]))).toBe('request');
    expect(kindOf(() => rigpack.classifyPorts([{ name: 'a', usb_vendor: '12' }]))).toBe('request');
    expect(kindOf(() => rigpack.classifyPorts([7 as never]))).toBe('request');
    expect(kindOf(() => rigpack.linkSettings('nope'))).toBe('request');
    expect(kindOf(() => rigpack.linkSettings(7 as never))).toBe('request');
    expect(kindOf(() => rigpack.linkSettings('toypacket'))).toBe('unsupported');
  });
});

/** A document whose parts a test changes. */
interface MutableDocument {
  settings: Record<string, unknown>;
  source?: unknown;
}

describe('the document schema (ADR 0033 WP6)', () => {
  it('gives the schema of a format and validates an export against it', () => {
    const schema = rigpack.documentSchema('tc_image');
    expect(schema['$schema']).toBe('https://json-schema.org/draft/2020-12/schema');
    const lossless = rigpack.documentSchema('tc_image', { lossless: true, pack: 'toyclone' });
    expect(JSON.stringify(lossless)).toContain('unknown_hex');
    const exact = rigpack.documentSchema('tc_image', { layout: 'a' });
    expect((exact['x-rigpack'] as { layout: string }).layout).toBe('a');
    const doc = rigpack.exportDocument(blankImage());
    const ok = rigpack.validateDocument(doc);
    expect(ok.valid).toBe(true);
    expect(ok.violations).toEqual([]);
    expect(rigpack.validateDocument(rigpack.exportDocument(blankImage(), { lossless: true }), { lossless: true }).valid).toBe(
      true,
    );
  });

  it('reports a defect with its path and keyword and never repeats the value', () => {
    const doc = rigpack.exportDocument(blankImage()) as unknown as MutableDocument;
    doc.settings.squelch = 'loud-secret-text';
    const r = rigpack.validateDocument(doc as never);
    expect(r.valid).toBe(false);
    expect(r.violations.map((v) => [v.path, v.keyword])).toEqual([['/settings/squelch', 'type']]);
    expect(JSON.stringify(r)).not.toContain('loud-secret-text');
  });

  it('throws request for an unknown format, pack, layout or option and document for a document without a format', () => {
    expect(kindOf(() => rigpack.documentSchema('no_such_format'))).toBe('request');
    expect(kindOf(() => rigpack.documentSchema('tc_image', { layout: 'zz' }))).toBe('request');
    expect(kindOf(() => rigpack.documentSchema('tc_image', { bogus: 1 } as never))).toBe('request');
    const doc = rigpack.exportDocument(blankImage()) as unknown as MutableDocument;
    expect(kindOf(() => rigpack.validateDocument(doc as never, { pack: 'nope' }))).toBe('request');
    expect(kindOf(() => rigpack.validateDocument(doc as never, { format: 'no_such_format' }))).toBe('request');
    expect(kindOf(() => rigpack.validateDocument(doc as never, { bogus: 1 } as never))).toBe('request');
    delete doc.source;
    expect(kindOf(() => rigpack.validateDocument(doc as never))).toBe('document');
    expect(rigpack.validateDocument(doc as never, { format: 'tc_image' }).violations.map((v) => v.keyword)).toEqual([
      'required',
    ]);
  });
});
