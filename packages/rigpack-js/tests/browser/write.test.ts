// The browser tier of the write (SPEC R16, ADR 0028 step 3): headless Chromium, shims of navigator.serial and navigator.usb
// over the test module's fake radios, and a structural granted directory handle that is not in the origin-private file
// system. The package's own WebSerial and WebUSB transports run unchanged; only the browser objects are shims.
/// <reference types="vite/client" />
import { describe, expect, it } from 'vitest';
import { radioApi } from '../../src/radio/api.js';
import type { RadioModule } from '../../src/radio/api.js';
import type { DirectoryHandleLike } from '../../src/radio/backup.js';
import { webSerial } from '../../src/radio/webserial.js';
import { webUsb } from '../../src/radio/webusb.js';
import type { WebUsbDeviceLike } from '../../src/radio/webusb.js';
import init, * as testModule from '../../wasm-pkg-test/rigpack_wasm.js';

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
    /** Set by the test when the transport's own open starts a session: the next port open takes the fake's next link. */
    fresh: true,
    open(o: { baudRate: number; dataBits?: number; stopBits?: number; parity?: string }) {
      // the first open takes the fake's link; a later open is the transport's rate change (close and open again), which
      // the fake takes as the line control of its transcript, not as another link
      const r = (
        this.opened && !this.fresh
          ? fake.apply({ kind: 'line', rate: o.baudRate, dataBits: o.dataBits, parity: o.parity, stopBits: o.stopBits })
          : fake.open()
      ) as Reply;
      this.opened = true;
      this.fresh = false;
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

// the images of the two success scenarios, fetched through the dev server (the browser has no file system)
const imageUrls = import.meta.glob(['../../../../conformance/toyclone/files/image_a_edit.tcimg', '../../../../conformance/toypacket/proto/radio_edit.tpimg'], {
  eager: true,
  query: '?url',
  import: 'default',
}) as Record<string, string>;

async function imageOf(name: string): Promise<Uint8Array> {
  const url = Object.entries(imageUrls).find(([k]) => k.endsWith(name))?.[1];
  if (url === undefined) throw new Error(`no image ${name}`);
  return new Uint8Array(await (await fetch(url)).arrayBuffer());
}

describe('a live write in the browser', () => {
  it('toyclone success over a WebSerial shim: the backup and its sidecar are in the granted handle before the first write-path send', async () => {
    const dir = memoryDirectory('granted-folder');
    const fake = testModule.FakeRadio.stream(scenario('toyclone', 'success'));
    const port = shimSerial(fake);
    const transport = webSerial(port);
    let atFirstWrite: number | undefined;
    const result = await api.write({
      radio: radioId('stream'),
      image: await imageOf('image_a_edit.tcimg'),
      transport: new Proxy(transport, {
        get(target, prop) {
          if (prop === 'open') {
            return (link: never, receive: never) => {
              port.fresh = true;
              return target.open(link, receive);
            };
          }
          if (prop === 'send') {
            return async (frame: never) => {
              await target.send(frame);
              const last = (fake.sent() as { path: string }[]).at(-1);
              if (atFirstWrite === undefined && last?.path === 'write') atFirstWrite = dir.files.size;
            };
          }
          const value = Reflect.get(target, prop, target) as unknown;
          return typeof value === 'function' ? (value as (...a: never[]) => unknown).bind(target) : value;
        },
      }),
      live: true,
      backup: { handle: dir },
    });
    expect(result).toMatchObject({ kind: 'written' });
    expect(atFirstWrite).toBe(2);
    expect(dir.files.size).toBe(2);
  });

  it('toypacket success over a WebUSB shim', async () => {
    const dir = memoryDirectory('granted-folder');
    const fake = testModule.FakeRadio.packet(scenario('toypacket', 'success'));
    const transport = webUsb(shimUsb(fake));
    let atFirstWrite: number | undefined;
    const result = await api.write({
      radio: radioId('packet'),
      image: await imageOf('radio_edit.tpimg'),
      transport: new Proxy(transport, {
        get(target, prop) {
          if (prop === 'send') {
            return async (frame: never) => {
              await target.send(frame);
              const last = (fake.sent() as { path: string }[]).at(-1);
              if (atFirstWrite === undefined && last?.path === 'write') atFirstWrite = dir.files.size;
            };
          }
          const value = Reflect.get(target, prop, target) as unknown;
          return typeof value === 'function' ? (value as (...a: never[]) => unknown).bind(target) : value;
        },
      }),
      live: true,
      backup: { handle: dir },
    });
    expect(result).toMatchObject({ kind: 'written' });
    expect(atFirstWrite).toBe(2);
    expect(dir.files.size).toBe(2);
  });

  it('refuses a live write without a handle with backup-dir-missing, and the shims are never opened', async () => {
    const opens: string[] = [];
    const serialFake = testModule.FakeRadio.stream([]);
    const serial = webSerial({
      ...shimSerial(serialFake),
      open: () => {
        opens.push('serial');
        return Promise.resolve();
      },
    });
    const usbFake = testModule.FakeRadio.packet([]);
    const usbShim = shimUsb(usbFake);
    const usb = webUsb({
      ...usbShim,
      open: () => {
        opens.push('usb');
        return Promise.resolve();
      },
    });
    for (const [kind, transport, image] of [
      ['stream', serial, await imageOf('image_a_edit.tcimg')],
      ['packet', usb, await imageOf('radio_edit.tpimg')],
    ] as const) {
      const e = await api.write({ radio: radioId(kind), image, transport, live: true }).catch((x: unknown) => x);
      expect(e).toMatchObject({ kind: 'driver', code: 'backup-dir-missing' });
    }
    expect(opens).toEqual([]);
    expect(serialFake.opens()).toBe(0);
    expect(usbFake.opens()).toBe(0);
  });
});
