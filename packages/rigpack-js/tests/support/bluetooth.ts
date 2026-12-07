// A data-free fake of the Web Bluetooth objects: a device that offers a layout, records what is written, and notifies what
// its peer answers. Only types are imported from the package, so every tier of every package can use it.
import type { BleLink } from '../../src/radio/transport.js';
import type { WebBluetoothCharacteristicLike, WebBluetoothDeviceLike } from '../../src/radio/webbluetooth.js';

type Listener = (event: unknown) => void;
type Properties = WebBluetoothCharacteristicLike['properties'];

function named(name: string, message: string): Error {
  const e = new Error(message);
  e.name = name;
  return e;
}

export class FakeCharacteristic implements WebBluetoothCharacteristicLike {
  value: DataView | null = null;
  readonly writes: { method: 'withResponse' | 'withoutResponse'; data: Uint8Array }[] = [];
  readonly listeners = new Set<Listener>();
  started = 0;
  stopped = 0;
  failWrite: Error | null = null;
  onWrite: ((data: Uint8Array) => void) | null = null;

  constructor(public properties: Properties) {}

  writeValueWithResponse(value: Uint8Array): Promise<void> {
    return this.#write('withResponse', value);
  }
  writeValueWithoutResponse(value: Uint8Array): Promise<void> {
    return this.#write('withoutResponse', value);
  }
  startNotifications(): Promise<this> {
    this.started += 1;
    return Promise.resolve(this);
  }
  stopNotifications(): Promise<this> {
    this.stopped += 1;
    return Promise.resolve(this);
  }
  addEventListener(_type: string, listener: Listener): void {
    this.listeners.add(listener);
  }
  removeEventListener(_type: string, listener: Listener): void {
    this.listeners.delete(listener);
  }

  /** A notification (or indication) arrives. */
  notify(bytes: ArrayLike<number>): void {
    // the value is a view into a larger buffer, as a browser may hand it out
    const buffer = new Uint8Array(bytes.length + 2);
    buffer.set(bytes, 1);
    this.value = new DataView(buffer.buffer, 1, bytes.length);
    for (const listener of this.listeners) listener({ target: this });
  }

  async #write(method: 'withResponse' | 'withoutResponse', value: Uint8Array): Promise<void> {
    if (this.failWrite) throw this.failWrite;
    const data = Uint8Array.from(value);
    this.writes.push({ method, data });
    this.onWrite?.(data);
  }
}

/** A device that offers exactly the layout `ble` declares; a test changes `services` to offer another. */
export class FakeBluetoothDevice implements WebBluetoothDeviceLike {
  readonly calls: string[] = [];
  readonly listeners = new Set<Listener>();
  readonly write: FakeCharacteristic;
  readonly reply: FakeCharacteristic;
  readonly services = new Map<string, Map<string, FakeCharacteristic>>();
  failConnect: Error | null = null;
  onConnect: (() => void) | null = null;

  constructor(ble: BleLink) {
    this.write = new FakeCharacteristic(ble.writeKind === 'withResponse' ? { write: true } : { writeWithoutResponse: true });
    this.reply = new FakeCharacteristic(ble.replyKind === 'notify' ? { notify: true } : { indicate: true });
    this.services.set(
      ble.service.toLowerCase(),
      new Map([
        [ble.writeCharacteristic.toLowerCase(), this.write],
        [ble.replyCharacteristic.toLowerCase(), this.reply],
      ]),
    );
  }

  readonly gatt = {
    connect: async () => {
      this.calls.push('connect');
      if (this.failConnect) throw this.failConnect;
      this.onConnect?.();
      return {
        getPrimaryService: async (uuid: string) => {
          const service = this.services.get(uuid);
          if (!service) throw named('NotFoundError', 'no such service');
          return {
            getCharacteristic: async (id: string) => {
              const found = service.get(id);
              if (!found) throw named('NotFoundError', 'no such characteristic');
              return found;
            },
          };
        },
      };
    },
    disconnect: () => {
      this.calls.push('disconnect');
    },
  };

  addEventListener(_type: string, listener: Listener): void {
    this.listeners.add(listener);
  }
  removeEventListener(_type: string, listener: Listener): void {
    this.listeners.delete(listener);
  }

  /** The link is lost. */
  drop(): void {
    for (const listener of this.listeners) listener({ target: this });
  }
}

/** A fake `navigator.bluetooth` that always chooses `device` and records each request. */
export function fakeBluetooth(device: WebBluetoothDeviceLike): {
  requests: unknown[];
  requestDevice(options: unknown): Promise<WebBluetoothDeviceLike>;
} {
  const requests: unknown[] = [];
  return {
    requests,
    requestDevice: (options) => {
      requests.push(options);
      return Promise.resolve(device);
    },
  };
}

/** The part of the test module's packet fake radio the GATT peer uses. */
export interface PacketFake {
  open(): unknown;
  send(bytes: Uint8Array): unknown;
  recv(deadline: number, size?: number): unknown;
}

type Reply = { ok: boolean; message?: string; bytes?: Uint8Array };

/**
 * A fake GATT device over a packet fake radio: each written value is one packet for the fake, and each packet the fake
 * returns is one notification. `receive` is the receive size of the fake's packets.
 */
export function bluetoothPeer(ble: BleLink, fake: PacketFake, receive: number): FakeBluetoothDevice {
  const device = new FakeBluetoothDevice(ble);
  const drain = (): void => {
    for (;;) {
      const got = fake.recv(2 ** 31, receive) as Reply;
      if (!got.ok || !got.bytes) return;
      device.reply.notify(got.bytes);
    }
  };
  device.onConnect = () => {
    const r = fake.open() as Reply;
    if (!r.ok) throw new Error(r.message);
  };
  device.write.onWrite = (data) => {
    const r = fake.send(data) as Reply;
    if (!r.ok) throw new Error(r.message);
    drain();
  };
  return device;
}
