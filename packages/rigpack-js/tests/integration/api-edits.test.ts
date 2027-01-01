// Integration tier: the api edit cases of the corpus (`<pack>/api_edits/<case>.json`, SPEC R21, ADR 0030) through the built
// package: the same calls and expected files that the Rust runner replays through the codec.
import { describe, expect, it } from 'vitest';
import * as rigpack from 'rigpack-js';
import { PACKS, apiEditCases, hex, readBytes, readJson } from '../support/conformance.js';

const CASES = apiEditCases();

type Call =
  | { fn: 'channels_set'; list: string; slot: number; values: Record<string, unknown> }
  | { fn: 'channels_delete'; list: string; slots: number[] }
  | { fn: 'channels_add'; list: string; values: Record<string, unknown>; at?: number }
  | { fn: 'channels_duplicate'; list: string; slot: number; at?: number }
  | { fn: 'channels_move'; list: string; slot: number; to: number }
  | { fn: 'channels_set_many'; list: string; items: { slot: number; values: Record<string, unknown> }[] }
  | { fn: 'settings_set'; setting: string; value: unknown };

interface Finding {
  code: string;
  severity: string;
  offset: number;
  region: string;
}

interface Case {
  base: string;
  call: Call;
  covers: string[];
  outcome:
    | { kind: 'bytes'; file: string; effects?: unknown[] }
    | { kind: 'refused'; findings: Finding[] }
    | { kind: 'error'; error: string };
}

/** The side effects of a result: its `effects`, or (set-many) those of its entries in order. */
function flat<T extends { effects?: unknown[]; entries?: { effects: unknown[] }[] }>(r: T): T & { effects: unknown[] } {
  return { ...r, effects: r.effects ?? (r.entries ?? []).flatMap((e) => e.effects) };
}

/** The call of a case on the lossless document of the base file; `template` is the file that holds its secrets. */
function run(
  c: Call,
  base: Uint8Array,
): { applied: boolean; findings: Finding[]; document: unknown; effects: unknown[]; data?: Uint8Array } {
  const document = rigpack.exportDocument(base, { lossless: true });
  const options = { template: base };
  const at = c.fn === 'channels_add' || c.fn === 'channels_duplicate' ? { ...options, ...(c.at === undefined ? {} : { at: c.at }) } : options;
  switch (c.fn) {
    case 'channels_add':
      return flat(rigpack.channelsAdd(document, c.list, c.values, at) as never);
    case 'channels_duplicate':
      return flat(rigpack.channelsDuplicate(document, c.list, c.slot, at) as never);
    case 'channels_move':
      return flat(rigpack.channelsMove(document, c.list, c.slot, c.to, options) as never);
    case 'channels_set_many':
      return flat(rigpack.channelsSetMany(document, c.list, c.items, options) as never);
    case 'channels_set':
      return rigpack.channelsSet(document, c.list, c.slot, c.values, options) as never;
    case 'channels_delete':
      return rigpack.channelsDelete(document, c.list, c.slots, options) as never;
    case 'settings_set':
      return rigpack.settingsSet(document, c.setting, c.value, options) as never;
  }
}

describe('api edit cases', () => {
  it('lists the cases of both packs, and each pack has an edit of every kind and a refusal', () => {
    expect(CASES.length).toBeGreaterThan(0);
    for (const pack of Object.keys(PACKS)) {
      const own = CASES.filter((c) => c.pack === pack).map((c) => readJson<Case>(pack, 'api_edits', `${c.name}.json`));
      expect(own.map((c) => c.call.fn).sort()).toEqual(expect.arrayContaining([
        'channels_add',
        'channels_delete',
        'channels_duplicate',
        'channels_move',
        'channels_set',
        'channels_set_many',
        'settings_set',
      ]));
      expect(own.some((c) => c.outcome.kind === 'refused')).toBe(true);
    }
  });

  it('covers the dependency rules of toypacket: a refusal, an applied edit and side effects', () => {
    const covers = new Set(CASES.filter((c) => c.pack === 'toypacket').flatMap((c) => readJson<Case>(c.pack, 'api_edits', `${c.name}.json`).covers));
    for (const kind of ['dependency-refused', 'dependency-applied', 'dependency-effects']) expect(covers.has(kind), kind).toBe(true);
  });

  it('reports the lock of a setting and of a channel field through the real core', () => {
    const base = readBytes('toypacket', 'files', 'image_a_basic.tpimg');
    const document = rigpack.exportDocument(base, { lossless: true });
    const volume = rigpack.settingsGet(document, { setting: 'volume', template: base }).settings[0];
    expect(volume).toMatchObject({ editable: false, blocked_by: 'language' });
    expect(volume?.condition).toMatchObject({ field: 'language', op: 'eq', value: 'en' });
    const lists = readBytes('toypacket', 'files', 'image_d_lists.tpimg');
    const got = rigpack.channelsGet(rigpack.exportDocument(lists, { lossless: true }), 'tp.channels', { template: lists });
    expect(got.locked).toEqual([
      { slot: 2, key: 'dwell_ms', blocked_by: 'mode' },
      { slot: 3, key: 'dwell_ms', blocked_by: 'mode' },
    ]);
    const free = got.columns.find((c) => c.key === 'freq_khz');
    expect(free).toMatchObject({ editable: true, blocked_by: null, condition: null, effects: [] });
  });

  it.each(CASES.map((c) => [`${c.pack}/${c.name}`, c] as const))('%s gives the recorded outcome', (_, c) => {
    const spec = readJson<Case>(c.pack, 'api_edits', `${c.name}.json`);
    const base = readBytes(c.pack, spec.base);
    const before = hex(base);
    if (spec.outcome.kind === 'error') {
      expect(() => run(spec.call, base)).toThrowError(expect.objectContaining({ kind: spec.outcome.error }) as Error);
      expect(hex(base), 'the input file is not changed').toBe(before);
      return;
    }
    const got = run(spec.call, base);
    expect(hex(base), 'the input file is not changed').toBe(before);
    if (spec.outcome.kind === 'bytes') {
      expect(got.applied).toBe(true);
      expect(got.findings).toEqual([]);
      if (spec.outcome.effects !== undefined) expect(got.effects, 'the reported side effects').toEqual(spec.outcome.effects);
      expect(hex(got.data ?? new Uint8Array())).toBe(hex(readBytes(c.pack, 'api_edits', spec.outcome.file)));
      // the document of the result is the document of the result file (its `source` facts still name the input file)
      const withoutSource = (d: unknown): Record<string, unknown> =>
        Object.fromEntries(Object.entries(d as Record<string, unknown>).filter(([k]) => k !== 'source'));
      expect(withoutSource(got.document)).toEqual(
        withoutSource(rigpack.exportDocument(got.data ?? new Uint8Array(), { lossless: true })),
      );
    } else {
      expect(got.applied).toBe(false);
      expect(got.document).toBeNull();
      expect(got.data).toBeUndefined();
      expect(got.findings.map((f) => [f.code, f.severity, f.offset, f.region])).toEqual(
        (spec.outcome as { findings: Finding[] }).findings.map((f) => [f.code, f.severity, f.offset, f.region]),
      );
    }
  });
});

describe('a delete that clears a reference (F41)', () => {
  const del = (name: string, slots: number[]) => {
    const base = readBytes('toypacket', 'files', name);
    const document = rigpack.exportDocument(base, { lossless: true });
    return rigpack.channelsDelete(document, 'tp.lists', slots, { template: base });
  };

  it('reports the effects of the referrer, none for a delete that clears nothing, and a refusal for a lock', () => {
    const done = del('image_d_lists.tpimg', [2]);
    expect(done.applied).toBe(true);
    expect(done.effects).toEqual([{ target: 'home', action: 'set', old: 3, new: 255, cause: 'home_list' }]);
    expect(del('image_d_lists.tpimg', [7]).effects).toEqual([]);
    const locked = del('image_d_lock.tpimg', [2]);
    expect(locked.applied).toBe(false);
    expect(locked.removed).toBe(0);
    expect(locked.document).toBeNull();
    expect(locked.effects).toEqual([]);
    expect(locked.findings.map((f) => f.code)).toEqual(['field-not-editable']);
  });
});

describe('the read side of the edit functions', () => {
  it.each(Object.keys(PACKS))('%s: lists, entries and settings agree with the dictionary', (pack) => {
    const lists = rigpack.channelLists(pack);
    expect(lists.pack).toBe(pack);
    expect(lists.lists.length).toBeGreaterThan(0);
    const spec = readJson<Case>(pack, 'api_edits', `${CASES.find((c) => c.pack === pack)?.name ?? ''}.json`);
    const base = readBytes(pack, spec.base);
    const document = rigpack.exportDocument(base, { lossless: true });
    // the groups of toypacket live in the named file, not in its images
    const named = readBytes('toypacket', 'files', 'named_a.tpn');
    // the marks, spots and crews live in the tagged images
    const tagged = readBytes('toypacket', 'files', 'image_d_tagged.tpimg');
    // the teams live in their own image
    const teams = readBytes('toypacket', 'files', 'image_d_teams.tpimg');
    // the dual rows live in their own file
    const dual = readBytes('toypacket', 'files', 'dual_a.tpd');
    // the numbered places live in their own file
    const numbered = readBytes('toypacket', 'files', 'numbered_a.tpq');
    for (const l of lists.lists) {
      const other = l.list === 'tp.numbered' ? numbered : l.list === 'tp.dual_rows' ? dual : l.list === 'tp.groups' ? named : l.list === 'tp.teams' ? teams : ['tp.marks', 'tp.spots', 'tp.crews'].includes(l.list) ? tagged : undefined;
      const [doc, file] = other ? [rigpack.exportDocument(other, { lossless: true }), other] : [document, base];
      const got = rigpack.channelsGet(doc, l.list, { template: file });
      expect(got.count).toBe(got.entries.length);
      expect(got.columns.length).toBeGreaterThan(0);
    }
    const all = rigpack.settingsGet(document, { template: base });
    expect(all.setting).toBeNull();
    expect(all.settings.length).toBeGreaterThan(0);
    const first = all.settings[0];
    expect(rigpack.settingsGet(document, { setting: first?.key ?? '', template: base }).settings).toEqual([first]);
  });

  it('refuses a document with redacted secrets and no template with the kind document', () => {
    const base = readBytes('toyclone', 'files', 'image_a_basic.tcimg');
    const document = rigpack.exportDocument(base, { lossless: true });
    expect(() => rigpack.channelsGet(document, 'tc.channels')).toThrowError(expect.objectContaining({ kind: 'document' }) as Error);
    expect(() => rigpack.channelsGet(document, 'nope', { template: base })).toThrowError(expect.objectContaining({ kind: 'request' }) as Error);
  });
});

describe('file-only note column', () => {
  it('channelsGet of a notes file lists the note column and gives each entry its note', () => {
    const base = readBytes('toyclone', 'files', 'notes_basic.tcn');
    const got = rigpack.channelsGet(rigpack.exportDocument(base, { lossless: true }), 'tc.channels', { template: base }) as unknown as {
      columns: { key: string; type: string; read_only: boolean }[];
      entries: { slot: number; note: string }[];
    };
    expect(got.columns.find((c) => c.key === 'note')).toMatchObject({ type: 'string', read_only: false });
    expect(Object.fromEntries(got.entries.filter((e) => e.note !== '').map((e) => [e.slot, e.note]))).toEqual({
      1: 'Net 20:00',
      3: 'Hilltop relay',
      40: 'Summit',
    });
    const image = readBytes('toyclone', 'files', 'image_a_basic.tcimg');
    const plain = rigpack.channelsGet(rigpack.exportDocument(image, { lossless: true }), 'tc.channels', { template: image }) as unknown as {
      columns: { key: string }[];
    };
    expect(plain.columns.some((c) => c.key === 'note')).toBe(false);
  });
});

describe('a place number never wraps (wasm32)', () => {
  // 2^32 + 6: a 32-bit conversion would turn it into the free slot 6
  const BIG = 4294967302;
  const values = { freq_khz: 145500, mode: 'fm' };

  function kinded(fn: () => unknown, message?: RegExp): void {
    expect(fn).toThrowError(expect.objectContaining({ kind: 'request' }) as Error);
    if (message) expect(fn).toThrowError(message);
  }

  it('toyclone: add, duplicate, move and set refuse it as out of range and change nothing', () => {
    const base = readBytes('toyclone', 'files', 'image_a_basic.tcimg');
    const before = hex(base);
    const document = rigpack.exportDocument(base, { lossless: true });
    const before_doc = JSON.stringify(document);
    const options = { template: base };
    const list = 'tc.channels';
    const live = rigpack.channelsGet(document, list, options).entries.map((e) => e.slot as number);
    expect(live).not.toContain(6);
    kinded(() => rigpack.channelsAdd(document, list, values, { ...options, at: BIG }), /out of range \(0\.\.100\)/);
    kinded(() => rigpack.channelsDuplicate(document, list, live[0] as number, { ...options, at: BIG }));
    kinded(() => rigpack.channelsMove(document, list, live[0] as number, BIG, options), new RegExp(`${BIG}.*\\(0\\.\\.100\\)`));
    kinded(() => rigpack.channelsSet(document, list, BIG, values, options));
    expect(hex(base)).toBe(before);
    expect(JSON.stringify(document)).toBe(before_doc);
  });

  it('toypacket: a position list refuses 2^32 plus a valid place', () => {
    const base = readBytes('toypacket', 'files', 'image_d_lists.tpimg');
    const before = hex(base);
    const document = rigpack.exportDocument(base, { lossless: true });
    const options = { template: base };
    const list = 'tp.channels';
    const len = rigpack.channelsGet(document, list, options).count as number;
    const big = 2 ** 32 + len;
    kinded(() => rigpack.channelsAdd(document, list, values, { ...options, at: big }));
    kinded(() => rigpack.channelsMove(document, list, 0, 2 ** 32 + 1, options));
    kinded(() => rigpack.channelsSet(document, list, big, values, options));
    expect(hex(base)).toBe(before);
  });
});

describe('the limits of the lists (ADR 0046)', () => {
  const read = (name: string) => readBytes('toypacket', 'files', name);
  const get = (name: string, list: string) => {
    const data = read(name);
    return rigpack.channelsGet(rigpack.exportDocument(data, { lossless: true }), list, { template: data });
  };

  it('gives the limits of the lists, of a list in a file and of a member column', () => {
    const lists = rigpack.channelLists('toypacket').lists;
    expect(lists[0]?.limits).toEqual({ minimum: 1 });
    expect(lists[1]?.limits).toEqual({ capacity: 6 });
    expect(get('image_a_basic.tpimg', 'tp.channels').limits).toEqual({ capacity: 8, minimum: 1 });
    expect(get('image_b_wide.tpimg', 'tp.channels').limits).toEqual({ capacity: 3, minimum: 1 });
    expect(get('image_c_narrow.tpimg', 'tp.channels').limits).toEqual({ minimum: 1 });
    const members = get('image_d_lists.tpimg', 'tp.lists').columns.find((c) => c.key === 'members');
    expect(members?.limits).toEqual({ capacity: 6, minimum: 1 });
  });
});

describe('eligible targets and the references of a column or a setting', () => {
  const file = (pack: string, name: string) => {
    const base = readBytes(pack, 'files', name);
    return { base, document: rigpack.exportDocument(base, { lossless: true }) };
  };
  const ne = (field: string, value: string) => [{ field, op: 'ne', value, values: null }];

  it('takes an eligible target and none, and refuses an ineligible one', () => {
    const { base, document } = file('toypacket', 'image_d_lists.tpimg');
    for (const [priority, applied] of [[5, true], [0, true], [3, false]] as const) {
      const r = rigpack.channelsSet(document, 'tp.lists', 5, { priority }, { template: base });
      expect(r.applied).toBe(applied);
      expect(r.findings.map((f) => (f as { code: string }).code)).toEqual(applied ? [] : ['ineligible-target']);
    }
  });

  it('gives one entry per reference', () => {
    const column = (name: string, list: string, key: string) => {
      const { base, document } = file('toypacket', name);
      return rigpack.channelsGet(document, list, { template: base }).columns.find((c) => c.key === key)?.references;
    };
    const member = { base: 0, none: [], target_key: 'target' };
    expect(column('image_d_tagged.tpimg', 'tp.crews', 'crew')).toEqual([
      { ...member, list: 'tp.marks', tag: { key: 'kind', value: 0 } },
      { ...member, list: 'tp.spots', tag: { key: 'kind', value: 1 }, eligible: ne('name', 'Sp1') },
    ]);
    const names = { name_key: 'name', substitute_key: 'freq_khz' };
    expect(column('image_d_lists.tpimg', 'tp.lists', 'members')).toStrictEqual([
      { list: 'tp.channels', base: 1, none: [0], ...names, eligible: ne('name', 'Air') },
    ]);
    expect(column('image_d_lists.tpimg', 'tp.lists', 'priority')).toStrictEqual([
      { list: 'tp.channels', base: 1, none: [0], ...names, eligible: ne('mode', 'AM') },
    ]);
    // marks and spots declare no name: neither key
    expect(column('image_d_teams.tpimg', 'tp.teams', 'lead')).toStrictEqual([{ list: 'tp.marks', base: 0, none: [255] }]);
    expect(column('image_d_teams.tpimg', 'tp.teams', 'members')).toStrictEqual([{ list: 'tp.marks', base: 0, none: [] }]);
    const { base, document } = file('toyclone', 'image_a_basic.tcimg');
    const got = rigpack.settingsGet(document, { setting: 'scan_list', template: base });
    expect(got.settings[0]?.references).toEqual([{ list: 'tc.channels', base: 0, none: [] }]);
  });
});
