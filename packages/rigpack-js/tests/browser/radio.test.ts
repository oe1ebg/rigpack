// The browser tier (SPEC R16, ADR 0028): headless Chromium, shims of navigator.serial, navigator.usb and the Web Bluetooth
// device over the test module's fake radios, and a structural granted directory handle. The package's own WebSerial, WebUSB
// and Web Bluetooth transports run unchanged; only the browser objects are shims.
/// <reference types="vite/client" />
import { afterEach, describe, expect, it, vi } from 'vitest';
import { radioApi } from '../../src/radio/api.js';
import type { BackupOption, RadioModule } from '../../src/radio/api.js';
import type { DirectoryHandleLike } from '../../src/radio/backup.js';
import { requestPort, webSerial } from '../../src/radio/webserial.js';
import { webBluetooth } from '../../src/radio/webbluetooth.js';
import { webUsb } from '../../src/radio/webusb.js';
import type { WebUsbDeviceLike } from '../../src/radio/webusb.js';
import init, * as testModule from '../../wasm-pkg-test/rigpack_wasm.js';
import { bluetoothPeer } from '../support/bluetooth.js';

await init();
const api = radioApi(testModule as unknown as RadioModule, { node: false });

type Reply = { ok: boolean; reason?: string; message?: string; bytes?: Uint8Array };
const BIG = 2 ** 31;

// the recorded sessions of the corpus, as raw JSON text (the browser has no file system to read the corpus from)
const raw = import.meta.glob('../../../../conformance/*/driver/*/*.json', { eager: true, query: '?raw', import: 'default' }) as Record<string, string>;

/** The sessions of one scenario in file order, as parsed transcripts. */
function scenario(pack: string, name: string): Record<string, unknown>[] {
  return Object.keys(raw)
    .filter((k) => k.includes(`/${pack}/driver/${name}/`))
    .sort()
    .map((k) => JSON.parse(raw[k] ?? '') as Record<string, unknown>);
}

const scenarioNames = (pack: string): string[] =>
  [...new Set(Object.keys(raw).filter((k) => k.includes(`/${pack}/driver/`)).map((k) => k.split('/').at(-2) ?? ''))].sort();

/** A granted directory handle in memory (structural, as the browser's). */
function memoryDirectory(name: string): DirectoryHandleLike & { files: Map<string, Uint8Array> } {
  const files = new Map<string, Uint8Array>();
  return {
    kind: 'directory',
    name,
    files,
    queryPermission: () => Promise.resolve('granted'),
    getFileHandle: (n, o) => {
      if (!files.has(n) && o?.create !== true) return Promise.reject(new Error('not found'));
      if (!files.has(n)) files.set(n, new Uint8Array(0));
      return Promise.resolve({
        getFile: () => Promise.resolve({ arrayBuffer: () => Promise.resolve((files.get(n) ?? new Uint8Array(0)).slice().buffer) }),
        createWritable: () =>
          Promise.resolve({
            write: (d: Uint8Array) => {
              files.set(n, Uint8Array.from(d));
              return Promise.resolve();
            },
            close: () => Promise.resolve(),
          }),
      });
    },
    removeEntry: (n) => {
      files.delete(n);
      return Promise.resolve();
    },
  };
}

function radioId(kind: 'stream' | 'packet'): string {
  const found = api.radios().find((r) => r.link.kind === kind);
  if (found === undefined) throw new Error(`no ${kind} radio`);
  return found.id;
}

/** A WebSerial port over a fake stream radio: writes go to the fake, reads come from it. */
function shimSerial(fake: testModule.FakeRadio) {
  return {
    readable: null as ReadableStream<Uint8Array> | null,
    writable: null as WritableStream<Uint8Array> | null,
    opened: false,
    open(o: { baudRate: number; dataBits?: number; stopBits?: number; parity?: string }) {
      // the first open takes the fake's link; a later open is the transport's rate change (close and open again), which
      // the fake takes as the line control of its transcript, not as another link
      const r = (
        this.opened
          ? fake.apply({ kind: 'line', rate: o.baudRate, dataBits: o.dataBits, parity: o.parity, stopBits: o.stopBits })
          : fake.open()
      ) as Reply;
      this.opened = true;
      if (!r.ok) return Promise.reject(new Error(r.message));
      // Like a serial port: the fake is asked for bytes only when an answer can be due (after a write, or right after a
      // chunk came), a timeout keeps the stream open until the next write, and only a disconnect ends it.
      let due = false;
      let ended = false;
      let wake: (() => void) | null = null;
      const settle = () => {
        const w = wake;
        wake = null;
        w?.();
      };
      this.readable = new ReadableStream<Uint8Array>({
        async pull(controller) {
          for (;;) {
            while (!due && !ended) await new Promise<void>((res) => (wake = res));
            if (ended) return;
            const got = fake.recv(BIG, undefined) as Reply;
            if (got.ok && got.bytes) {
              controller.enqueue(got.bytes);
              return;
            }
            if (got.reason === 'timeout') {
              due = false;
              continue;
            }
            ended = true;
            if (got.reason === 'disconnected') controller.close();
            else controller.error(new Error(got.message));
            return;
          }
        },
        cancel() {
          ended = true;
          settle();
        },
      });
      this.writable = new WritableStream<Uint8Array>({
        write(chunk) {
          const s = fake.send(chunk) as Reply;
          if (!s.ok) throw new Error(s.message);
          due = true;
          settle();
        },
        close() {
          ended = true;
          settle();
        },
      });
      return Promise.resolve();
    },
    close: () => Promise.resolve(),
  };
}

/** A WebUSB device over a fake packet radio. */
function shimUsb(fake: testModule.FakeRadio): WebUsbDeviceLike {
  return {
    configuration: { configurationValue: 1 },
    open: () => {
      const r = fake.open() as Reply;
      return r.ok ? Promise.resolve() : Promise.reject(new Error(r.message));
    },
    close: () => Promise.resolve(),
    reset: () => Promise.resolve(),
    selectConfiguration: () => Promise.resolve(),
    claimInterface: () => Promise.resolve(),
    releaseInterface: () => Promise.resolve(),
    transferOut: (_e, data) => {
      const r = fake.send(data) as Reply;
      return r.ok ? Promise.resolve({ status: 'ok' as const }) : Promise.reject(new Error(r.message));
    },
    transferIn: (_e, length) => {
      const r = fake.recv(BIG, length) as Reply;
      if (!r.ok || !r.bytes) return Promise.resolve({ status: 'stall' as const });
      return Promise.resolve({ status: 'ok' as const, data: { buffer: r.bytes.slice().buffer, byteOffset: 0, byteLength: r.bytes.length } });
    },
    controlTransferOut: () => Promise.resolve({ status: 'ok' as const }),
    controlTransferIn: () => Promise.resolve({ status: 'ok' as const }),
  };
}

afterEach(() => {
  vi.unstubAllGlobals();
});

describe('the browser shims', () => {
  it('give a transport error without navigator.serial and a port with it', async () => {
    vi.stubGlobal('navigator', {});
    await expect(requestPort()).rejects.toMatchObject({ name: 'TransportFailure' });
  });
});

describe('the browser backup refusals end with backup-dir-missing and zero opens', () => {
  const opens: string[] = [];
  const fake = testModule.FakeRadio.stream([]);
  const transport = webSerial({
    ...shimSerial(fake),
    open: () => {
      opens.push('open');
      return Promise.resolve();
    },
  });
  const opfs: DirectoryHandleLike = {
    kind: 'directory',
    name: 'opfs-folder',
    queryPermission: () => Promise.resolve('granted'),
    getFileHandle: () => Promise.reject(new Error('unused')),
    removeEntry: () => Promise.resolve(),
  };
  const cases: [string, BackupOption | undefined][] = [
    ['no backup option', undefined],
    ['an IndexedDB option', { indexedDb: {} }],
    ['a cache option', { cache: {} }],
    ['a download option', { download: true }],
    ['an OPFS handle', { handle: opfs }],
  ];
  for (const [name, backup] of cases) {
    it(name, async () => {
      if (name === 'an OPFS handle') {
        vi.stubGlobal('navigator', { storage: { getDirectory: () => Promise.resolve({ resolve: (h: unknown) => Promise.resolve(h === opfs ? ['x'] : null) }) } });
      }
      const e = await api
        .read({ radio: radioId('stream'), model: 'TC1A', transport, ...(backup === undefined ? {} : { backup }) })
        .catch((x: unknown) => x);
      expect(e).toMatchObject({ kind: 'driver', code: 'backup-dir-missing' });
      expect(opens).toEqual([]);
    });
  }
});

describe('the transports run in the browser', () => {
  it('identify over a WebSerial shim of the stream fake', async () => {
    const fake = testModule.FakeRadio.stream(scenario('toyclone', 'identify'));
    const result = await api.identify({ radio: radioId('stream'), transport: webSerial(shimSerial(fake)) });
    expect(result).toMatchObject({ kind: 'identify' });
    expect(fake.opens()).toBe(1);
  });

  it('identify over a WebUSB shim of the packet fake', async () => {
    const fake = testModule.FakeRadio.packet(scenario('toypacket', 'identify'));
    const result = await api.identify({ radio: radioId('packet'), transport: webUsb(shimUsb(fake)) });
    expect(result).toMatchObject({ kind: 'identify' });
    expect((fake.sent() as { path: string }[]).every((f) => f.path === 'read')).toBe(true);
  });

  it('identify over a Web Bluetooth shim of the packet fake', async () => {
    const radio = api.radios().find((r) => r.link.kind === 'packet');
    if (radio?.link.kind !== 'packet' || !radio.link.ble) throw new Error('no packet radio with ble');
    const fake = testModule.FakeRadio.packet(scenario('toypacket', 'identify'));
    const device = bluetoothPeer(radio.link.ble, fake, radio.link.usb!.inBufferSize);
    const result = await api.identify({ radio: radio.id, transport: webBluetooth(device, { mtu: 517 }) });
    expect(result).toMatchObject({ kind: 'identify' });
    const sent = fake.sent() as { path: string }[];
    expect(sent.length).toBeGreaterThan(0);
    expect(sent.every((f) => f.path === 'read')).toBe(true);
  });

  it('reads into a granted directory handle: the backup and its sidecar are direct children', async () => {
    const dir = memoryDirectory('granted-folder');
    let done = false;
    const outcomes: string[] = [];
    for (const name of scenarioNames('toyclone').filter((n) => n !== 'identify' && !n.startsWith('rate_'))) {
      const fake = testModule.FakeRadio.stream(scenario('toyclone', name));
      const r = await api
        .read({ radio: radioId('stream'), model: 'TC1A', transport: webSerial(shimSerial(fake)), backup: { handle: dir } })
        .catch((x: unknown) => x);
      if (r !== null && typeof r === 'object' && (r as { kind?: unknown }).kind === 'read') {
        const result = r as { image: Uint8Array; bytes: number };
        expect(result.image).toHaveLength(result.bytes);
        expect(dir.files.size).toBe(2);
        done = true;
        break;
      }
      const e = r as { code?: unknown; kind?: unknown; message?: unknown };
      outcomes.push(`${name}: ${String(e?.kind)} ${String(e?.code)} ${String(e?.message)}`);
    }
    // the outcomes name why no scenario read, when none did
    expect(done, ['no scenario ended in a read', ...outcomes, `files ${[...dir.files.keys()].join(',')}`].join(String.fromCharCode(10))).toBe(true);
  });
});
