// Helpers of the integration tier: the real `RigpackApi` from the built rigpack-js package (`pnpm -r build` first), the radio
// API over the fake radios of rigpack-js's test module, the shared conformance corpus (`conformance/`), an in-memory Platform and
// a transport over a fake radio. Paths are relative to this file or under the platform's temporary folder.
import { existsSync, mkdtempSync, readFileSync, readdirSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import * as rigpack from 'rigpack-js';
import type { Control, MappedRequest, RadioInfo, RadioLink, Transport } from 'rigpack-js';
import { radioApi } from '../../../rigpack-js/dist/radio/api.js';
import type { RadioModule } from '../../../rigpack-js/dist/radio/api.js';
import { takeFrame } from '../../../rigpack-js/dist/radio/frame.js';
import type { SendFrame } from '../../../rigpack-js/dist/radio/frame.js';
import * as normalModule from '../../../rigpack-js/wasm-pkg/rigpack_wasm.js';
import init, * as testModule from '../../../rigpack-js/wasm-pkg-test/rigpack_wasm.js';
import { bluetoothPeer } from '../../../rigpack-js/tests/support/bluetooth.js';
import type { OpenedFile, Platform, RadioWay, RigpackApi, SaveRequest } from '../../src/logic/platform.js';

export const conformanceDir = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '../../../../conformance');
export const PACKS = ['toyclone', 'toypacket'] as const;
export type Pack = (typeof PACKS)[number];

await init({ module_or_path: readFileSync(path.resolve(path.dirname(fileURLToPath(import.meta.url)), '../../../rigpack-js/wasm-pkg-test/rigpack_wasm_bg.wasm')) });
// the file and edit functions run on the product's normal module, bound through initRigpack
await rigpack.initRigpack(
  normalModule,
  readFileSync(path.resolve(path.dirname(fileURLToPath(import.meta.url)), '../../../rigpack-js/wasm-pkg/rigpack_wasm_bg.wasm')),
);
const radios = radioApi(testModule as unknown as RadioModule);

/** The API object: the real file and edit functions of rigpack-js, and the radio functions over the test module's fake radios. */
export const api: RigpackApi = {
  detect: rigpack.detect,
  check: rigpack.check,
  info: rigpack.info,
  exportDocument: rigpack.exportDocument,
  build: rigpack.build,
  diff: rigpack.diff,
  dump: rigpack.dump,
  regions: rigpack.regions,
  documentToYaml: rigpack.documentToYaml,
  documentFromYaml: rigpack.documentFromYaml,
  channelLists: rigpack.channelLists,
  channelsGet: rigpack.channelsGet,
  channelsSet: rigpack.channelsSet,
  channelsDelete: rigpack.channelsDelete,
  channelsAdd: rigpack.channelsAdd,
  channelsDuplicate: rigpack.channelsDuplicate,
  channelsMove: rigpack.channelsMove,
  channelsSetMany: rigpack.channelsSetMany,
  settingsGet: rigpack.settingsGet,
  settingsSet: rigpack.settingsSet,
  radios: radios.radios,
  identify: radios.identify,
  read: radios.read,
  write: radios.write,
};

export function readBytes(...parts: string[]): Uint8Array {
  return new Uint8Array(readFileSync(path.join(conformanceDir, ...parts)));
}

export function readJson<T = unknown>(...parts: string[]): T {
  return JSON.parse(readFileSync(path.join(conformanceDir, ...parts), 'utf-8')) as T;
}

export const hex = (bytes: Uint8Array): string => Buffer.from(bytes).toString('hex');

/** A fresh folder under the platform's temporary folder. */
export function tempDir(): string {
  return mkdtempSync(path.join(tmpdir(), 'rigpack-ui-'));
}

export interface ApiEditCase {
  pack: Pack;
  name: string;
  base: string;
  call:
    | { fn: 'channels_set'; list: string; slot: number; values: Record<string, unknown> }
    | { fn: 'channels_delete'; list: string; slots: number[] }
    | { fn: 'settings_set'; setting: string; value: unknown }
    | { fn: 'channels_add'; list: string; values: Record<string, unknown>; at?: number }
    | { fn: 'channels_duplicate'; list: string; slot: number; at?: number }
    | { fn: 'channels_move'; list: string; slot: number; to: number }
    | { fn: 'channels_set_many'; list: string; items: Array<{ slot: number; values: Record<string, unknown> }> };
  outcome:
    | { kind: 'bytes'; file: string; effects?: Array<{ target: string; action: string; old: unknown; new: unknown; cause: string }> }
    | { kind: 'refused' }
    | { kind: 'error' };
}

/** The calls of the edit API that the session has no function for: none, the session has one for every call. */
export const CALLS_WITHOUT_SESSION: readonly string[] = [];

/** The edit case `<pack>/api_edits/<name>.json`. */
export function editCase(pack: Pack, name: string): ApiEditCase {
  return { pack, name, ...readJson<Omit<ApiEditCase, 'pack' | 'name'>>(pack, 'api_edits', `${name}.json`) };
}

export function baseOf(c: ApiEditCase): Uint8Array {
  return readBytes(c.pack, c.base);
}

export function expectedOf(c: ApiEditCase): Uint8Array {
  if (c.outcome.kind !== 'bytes') throw new Error(`${c.name}: the case has no expected file`);
  return readBytes(c.pack, 'api_edits', c.outcome.file);
}

/** An in-memory Platform: `files` are handed out by `openFile` in order, saves are recorded, the transport comes from `transport`. */
export interface MemoryPlatform extends Platform {
  saved: SaveRequest[];
  transports: number;
}

export function memoryPlatform(options: { files?: OpenedFile[]; transport?: (radio: RadioInfo, way?: RadioWay) => Transport; backup?: string } = {}): MemoryPlatform {
  const files = [...(options.files ?? [])];
  const platform: MemoryPlatform = {
    saved: [],
    transports: 0,
    openFile: async () => files.shift() ?? null,
    saveFile: async (request) => {
      platform.saved.push(request);
    },
    requestTransport: async (radio, way) => {
      platform.transports += 1;
      return options.transport ? options.transport(radio, way) : null;
    },
  };
  if (options.backup !== undefined) platform.backup = { dir: options.backup };
  return platform;
}

// ---- a transport over a fake radio of the test module ---------------------------------------------------------------------

type Reply = { ok: boolean; reason?: rigpack.FailureReason; message?: string; bytes?: Uint8Array };

function check(r: Reply, operation: string): Reply {
  if (!r.ok) throw new rigpack.TransportFailure(r.reason ?? 'io', r.message ?? 'failed', operation);
  return r;
}

/** A transport over a fake radio of the test module. It sends only what the module's gated frame is. */
export class FakeTransport implements Transport {
  #receive = 64;
  /** The files of the watched folder when the first write-path frame was sent (undefined: none was sent). */
  filesAtFirstWrite: string[] | undefined;
  constructor(
    readonly kind: 'stream' | 'packet',
    readonly fake: testModule.FakeRadio,
    readonly watch?: string,
  ) {}
  /** The paths of the frames sent so far, in order. */
  sentPaths(): string[] {
    return (this.fake.sent() as Array<{ path: string }>).map((s) => s.path);
  }
  open(_link: RadioLink, receive: number | null): Promise<void> {
    if (receive !== null) this.#receive = receive;
    check(this.fake.open() as Reply, 'open');
    return Promise.resolve();
  }
  send(frame: SendFrame): Promise<void> {
    check(this.fake.send(takeFrame(frame)) as Reply, 'write');
    if (this.filesAtFirstWrite === undefined && this.sentPaths().at(-1) === 'write' && this.watch !== undefined) {
      this.filesAtFirstWrite = existsSync(this.watch) ? readdirSync(this.watch) : [];
    }
    return Promise.resolve();
  }
  receive(deadline: number): Promise<Uint8Array> {
    const r = check(this.fake.recv(deadline, this.kind === 'packet' ? this.#receive : undefined) as Reply, 'read');
    return Promise.resolve(r.bytes ?? new Uint8Array(0));
  }
  now(): number {
    return this.fake.now();
  }
  apply(control: Control): Promise<void> {
    check((control.kind === 'reset' ? this.fake.reset() : this.fake.apply(control)) as Reply, 'control');
    return Promise.resolve();
  }
  vendorRequests(): MappedRequest[] {
    return [];
  }
  vendor(): Promise<Uint8Array> {
    return Promise.reject(new rigpack.TransportFailure('unsupported', 'no vendor requests on a fake', 'vendor'));
  }
  close(): Promise<void> {
    return Promise.resolve();
  }
}

/** The recorded sessions of a driver scenario in file order. */
export function sessionsOf(pack: Pack, scenario: string): Record<string, unknown>[] {
  const dir = path.join(conformanceDir, pack, 'driver', scenario);
  return readdirSync(dir)
    .filter((n) => n.endsWith('.json'))
    .sort()
    .map((n) => readJson<Record<string, unknown>>(pack, 'driver', scenario, n));
}

/** The image the first session of a scenario reads (the expected image of a read), as a corpus path. */
export function sessionImage(pack: Pack, scenario: string): string {
  return ((sessionsOf(pack, scenario)[0]?.['driver'] ?? {}) as { image?: string }).image ?? '';
}

/** A transport over the fake radio that replays the sessions of a scenario; a stream radio for toyclone, a packet radio for toypacket. */
export function fakeTransport(pack: Pack, scenario: string, watch?: string): FakeTransport {
  const list = sessionsOf(pack, scenario);
  return pack === 'toyclone'
    ? new FakeTransport('stream', testModule.FakeRadio.stream(list), watch)
    : new FakeTransport('packet', testModule.FakeRadio.packet(list), watch);
}

/** The pack whose radio a descriptor describes: the toyclone pack has a stream link, the toypacket pack a packet link. */
export function packOfRadio(radio: RadioInfo): Pack {
  return radio.link.kind === 'stream' ? 'toyclone' : 'toypacket';
}

/** `webBluetooth` over a fake GATT device on the packet fake radio that replays the sessions of a toypacket scenario. */
export function bluetoothTransport(radio: RadioInfo, scenario: string): Transport {
  if (radio.link.kind !== 'packet' || !radio.link.ble) throw new Error('the radio has no Bluetooth link');
  const fake = testModule.FakeRadio.packet(sessionsOf('toypacket', scenario));
  // an MTU of 517 keeps each frame in one write, as the packet fake expects
  return rigpack.webBluetooth(bluetoothPeer(radio.link.ble, fake, radio.link.usb?.inBufferSize ?? 514), { mtu: 517 });
}
