// Doubles of the unit tier: a small fake API object that satisfies `RigpackApi` and a recording Platform. Everything is made up;
// no file and no built module is read.
import type { RadioInfo, RigpackDocument } from 'rigpack-js';
import type { OpenedFile, Platform, RigpackApi, SaveRequest } from '../../src/logic/platform.js';

export const DOC = { radio: 'Made Up 1', pack: 'madeup', source: { format: 'madeup_img' } } as unknown as RigpackDocument;
export const EDITED = { ...DOC, edited: true } as unknown as RigpackDocument;

export const finding = (over: Record<string, unknown> = {}): Record<string, unknown> => ({
  code: 'made-up-code',
  severity: 'error',
  rule: 'made_up_rule',
  offset: 255,
  region: 'made_up_region',
  message: 'made-up message',
  ...over,
});

export const RADIOS: RadioInfo[] = [
  {
    id: 'made-a',
    name: 'Made Up A',
    link: { kind: 'stream', serial: { rate: 1000, dataBits: 8, parity: 'none', stopBits: 1, interFrameMs: 0 } },
    models: [
      { code: 'ma1', name: 'Model One' },
      { code: 'ma2', name: 'Model Two' },
    ],
  },
  {
    id: 'made-b',
    name: 'Made Up B',
    link: {
      kind: 'packet',
      usb: {
        match: { vendorId: 1, productId: 2 },
        interface: 3,
        endpointOut: 4,
        endpointIn: 5,
        inBufferSize: 6,
        inHeaderBytes: 0,
        sendTimeoutMs: 7,
        recvTimeoutMs: 8,
        zeroLengthPackets: false,
        resetOnStart: false,
      },
    },
    models: [{ code: 'mb1', name: 'Model B One' }],
  },
] as unknown as RadioInfo[];

/** The second made-up radio with a Bluetooth link besides its USB link. */
export const BLE_RADIOS: RadioInfo[] = [
  RADIOS[0]!,
  {
    ...RADIOS[1]!,
    link: {
      ...(RADIOS[1]!.link as Extract<RadioInfo['link'], { kind: 'packet' }>),
      ble: {
        service: 'made-up-service',
        writeCharacteristic: 'made-up-write',
        replyCharacteristic: 'made-up-reply',
        writeKind: 'withoutResponse',
        replyKind: 'notify',
        minMtu: 23,
      },
    },
  },
];

export const COLUMNS = [
  { key: 'label', type: 'text', choices: null, range: null, unit: null, read_only: false },
  { key: 'mode', type: 'u8', choices: ['alpha', 'beta'], range: null, unit: null, read_only: false },
  { key: 'level', type: 'u8', choices: null, range: { min: 0, max: 9 }, unit: 'steps', read_only: false },
  { key: 'derived', type: 'u8', choices: null, range: null, unit: null, read_only: true },
];

export const SETTINGS = [
  { key: 'volume', type: 'u8', choices: null, range: { min: 0, max: 9 }, unit: 'steps', read_only: false, value: 4 },
  { key: 'theme', type: 'u8', choices: ['light', 'dark'], range: null, unit: null, read_only: false, value: 'light' },
  { key: 'serial_no', type: 'u16le', choices: null, range: null, unit: null, read_only: true, value: 7 },
];

type Fn = (...args: unknown[]) => unknown;

export type FakeApi = RigpackApi & { calls: Record<string, unknown[][]> };

/** A fake API object: every function records its arguments in `calls`; `over` replaces functions by name. */
export function fakeApi(over: Partial<Record<keyof RigpackApi, Fn>> = {}): FakeApi {
  const calls: Record<string, unknown[][]> = {};
  const base: Record<Exclude<keyof RigpackApi, 'write'>, Fn> = {
    detect: (bytes) => {
      if ((bytes as Uint8Array)[0] === 0x7b) throw Object.assign(new Error('not a known file'), { name: 'RigpackError', kind: 'unknown_format' });
      return { pack: 'madeup', format: 'madeup_img', layout: 'main', radio: 'Made Up 1', size: (bytes as Uint8Array).length, attributes: {}, notes: ['made-up note'] };
    },
    check: () => ({ format: 'madeup_img', findings: [finding(), finding({ severity: 'warning', code: 'made-up-warning', offset: 16, region: 'other_region' })], notes: [], ok: false }),
    info: () => ({ format: 'madeup_img', layout: 'main', widget_count: 3 }),
    exportDocument: () => DOC,
    build: () => ({ bytes: 3, sha256: 'x', notes: [], errors: 0, warnings: 0, data: new Uint8Array([1, 2, 3]) }),
    diff: () => ({ radio: 'Made Up 1', named: [{ path: 'a.b', old: 1, new: 2 }], ranges: [{ offset: 16, length: 2, region: 'other_region' }], bytes_skipped: null, differs: true }),
    dump: () => ({ hex: '' }),
    regions: () => [
      { key: 'r1', name: 'First', kind: 'structure', format: 'madeup_img', offset: 0, size: 8, parent: null, space: 'file' },
      { key: 'r2', name: 'Second', kind: 'decoded', format: 'madeup_img', offset: 8, size: 4, parent: null, space: 'file' },
    ],
    documentToYaml: () => 'made: up\n',
    documentFromYaml: () => DOC,
    channelLists: (pack) => ({ pack, lists: [{ list: 'madeup.list_a', path: 'a', address: 'slot', fixed_size: null, create: true, delete: true }] }),
    channelsGet: (_doc, list) => ({
      pack: 'madeup',
      list,
      count: 2,
      columns: COLUMNS,
      entries: [
        { slot: 0, label: 'One', mode: 'alpha', level: 3, derived: 1 },
        { slot: 1, label: 'Two', mode: 'beta', level: 4, derived: 2 },
      ],
    }),
    channelsSet: (_doc, list, slot, values) => ({ document: EDITED, list, slot, created: false, changed: Object.keys(values as object), applied: true, findings: [], data: new Uint8Array(18).fill(4) }),
    channelsDelete: (_doc, list, slots) => ({ document: EDITED, list, removed: (slots as number[]).length, slots, applied: true, findings: [], data: new Uint8Array(18).fill(4) }),
    channelsAdd: (_doc, list) => ({ document: EDITED, list, slot: 2, changed: ['label'], effects: [], applied: true, findings: [], data: new Uint8Array(18).fill(5) }),
    channelsDuplicate: (_doc, list, slot) => ({ document: EDITED, list, from: slot, slot: 3, applied: true, findings: [], data: new Uint8Array(18).fill(6) }),
    channelsMove: (_doc, list, slot, to) => ({ document: EDITED, list, from: slot, to, applied: true, findings: [], data: new Uint8Array(18).fill(7) }),
    channelsSetMany: (_doc, list, items) => ({
      document: EDITED,
      list,
      entries: (items as Array<{ slot: number; values: Record<string, unknown> }>).map((i) => ({ slot: i.slot, changed: Object.keys(i.values), effects: [] })),
      applied: true,
      findings: [],
      data: new Uint8Array(18).fill(8),
    }),
    settingsGet: () => ({ pack: 'madeup', setting: null, settings: SETTINGS }),
    settingsSet: (_doc, setting, value) => ({ document: EDITED, setting, old: 4, new: value, applied: true, findings: [], data: new Uint8Array(18).fill(5) }),
    radios: () => RADIOS,
    identify: async () => ({ kind: 'identify', model: 'ma1' }),
    read: async () => ({ kind: 'read', image: new Uint8Array([9, 8, 7, 6]) }),
  };
  const api: Record<string, unknown> = { calls };
  // `write` is an optional key: a fake API object has it only when a test gives it
  const names = [...(Object.keys(base) as Array<keyof RigpackApi>), ...(over.write ? (['write'] as const) : [])];
  for (const name of names) {
    const impl = over[name] ?? base[name as keyof typeof base];
    api[name] = (...args: unknown[]) => {
      (calls[name] ??= []).push(args);
      return impl(...args);
    };
  }
  return api as unknown as FakeApi;
}

export type FakePlatform = Platform & { saved: SaveRequest[]; requested: RadioInfo[]; ways: unknown[]; opens: number };

/** A recording Platform: `files` are handed out by `openFile` in order (then nothing, as a cancelled dialog). */
export function fakePlatform(
  options: { files?: Array<OpenedFile | null>; transport?: unknown; backup?: Platform['backup'] } = {},
): FakePlatform {
  const files = [...(options.files ?? [])];
  const platform: FakePlatform = {
    saved: [],
    requested: [],
    ways: [],
    opens: 0,
    openFile: async () => {
      platform.opens += 1;
      return files.shift() ?? null;
    },
    saveFile: async (request) => {
      platform.saved.push(request);
    },
    requestTransport: async (radio, way) => {
      platform.requested.push(radio);
      platform.ways.push(way);
      return (options.transport === undefined ? { kind: 'stream' } : options.transport) as never;
    },
  };
  if (options.backup !== undefined) platform.backup = options.backup;
  return platform;
}

export const file = (name: string, bytes: number[] = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18]): OpenedFile => ({
  name,
  bytes: new Uint8Array(bytes),
});

export const textFile = (name: string, text: string): OpenedFile => ({ name, bytes: new Uint8Array(new TextEncoder().encode(text)) });

/** A rule that locks `level` while `mode` is not beta, and a setting `lockedVol` that is locked while `theme` is not dark. */
export const CONDITION = { field: 'mode', op: 'eq', value: 'beta', values: null };
export const RULE_COLUMNS = COLUMNS.map((c) =>
  c.key === 'level' ? { ...c, editable: false, blocked_by: 'mode', condition: CONDITION, effects: [] } : { ...c, editable: !c.read_only, blocked_by: null, condition: null, effects: [] },
);
export const RULE_SETTINGS = [
  { ...SETTINGS[0], editable: false, blocked_by: 'theme', condition: { field: 'theme', op: 'eq', value: 'dark', values: null }, effects: [] },
  {
    ...SETTINGS[1],
    editable: true,
    blocked_by: null,
    condition: null,
    effects: [{ target: 'volume', action: 'set', value: 8, when: { op: 'eq', value: 'dark', values: null } }],
  },
  { ...SETTINGS[2], editable: false, blocked_by: null, condition: null, effects: [] },
];
export const EFFECTS = [{ target: 'volume', action: 'set', old: 4, new: 8, cause: 'theme' }];
