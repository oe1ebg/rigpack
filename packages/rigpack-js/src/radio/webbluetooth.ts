// Web Bluetooth packet transport (SPEC R12, R10; ADR 0037, ADR 0038). It connects the GATT server, takes the service and the
// two characteristics of the pack's `ble` declaration, and reads one notification or indication as one packet. It writes
// only slices of a `SendFrame` the pump issued, of at most the MTU minus 3 bytes, and adds no byte, header or rule. The
// browser does not report the MTU, so it is the declared minimum unless the host passes a larger one. The browser types
// are structural.
import { takeFrame } from './frame.js';
import type { SendFrame } from './frame.js';
import { TransportFailure, messageOf } from './transport.js';
import type { BleLink, Control, MappedRequest, RadioLink, Transport } from './transport.js';

/** The largest ATT MTU. */
const MAX_MTU = 517;
/** The longest delay a timer takes. */
const MAX_DELAY = 2 ** 31 - 1;

type Listener = (event: unknown) => void;

/** What of a `BluetoothRemoteGATTCharacteristic` this transport uses. */
export interface WebBluetoothCharacteristicLike {
  readonly properties: { write?: boolean; writeWithoutResponse?: boolean; notify?: boolean; indicate?: boolean };
  readonly value?: { buffer: ArrayBufferLike; byteOffset: number; byteLength: number } | null;
  writeValueWithResponse(value: Uint8Array<ArrayBuffer>): Promise<void>;
  writeValueWithoutResponse(value: Uint8Array<ArrayBuffer>): Promise<void>;
  startNotifications(): Promise<unknown>;
  stopNotifications(): Promise<unknown>;
  addEventListener(type: 'characteristicvaluechanged', listener: Listener): void;
  removeEventListener(type: 'characteristicvaluechanged', listener: Listener): void;
}

/** What of a Web Bluetooth `BluetoothDevice` this transport uses. */
export interface WebBluetoothDeviceLike {
  readonly gatt?: {
    connect(): Promise<{
      getPrimaryService(uuid: string): Promise<{ getCharacteristic(uuid: string): Promise<WebBluetoothCharacteristicLike> }>;
    }>;
    disconnect(): void;
  } | null;
  addEventListener(type: 'gattserverdisconnected', listener: Listener): void;
  removeEventListener(type: 'gattserverdisconnected', listener: Listener): void;
}

export interface WebBluetoothOptions {
  /** An MTU the host knows the device negotiates: from the declared minimum to 517. Without it, the declared minimum. */
  mtu?: number;
}

// a frame goes to a characteristic once
const written = new WeakSet<SendFrame>();

function gone(e: unknown): boolean {
  return (e as { name?: unknown } | null)?.name === 'NetworkError' || /disconnect|not connected/i.test(messageOf(e));
}

function failure(e: unknown, operation: string): TransportFailure {
  if (e instanceof TransportFailure) return e;
  return gone(e)
    ? new TransportFailure('disconnected', `the device is gone: ${messageOf(e)}`, operation)
    : new TransportFailure('io', `${operation}: ${messageOf(e)}`, operation);
}

/** The failure of a look-up of the declared layout: it names what is not offered, unless the device is gone. */
function missing(e: unknown, what: string): TransportFailure {
  return gone(e)
    ? failure(e, 'open')
    : new TransportFailure('unsupported', `${what} is not offered: ${messageOf(e)}`, 'open');
}

function bleOf(link: RadioLink): BleLink {
  if (link.kind !== 'packet' || link.ble === undefined) {
    throw new TransportFailure('unsupported', 'this radio has no Bluetooth link', 'open');
  }
  return link.ble;
}

class WebBluetoothTransport implements Transport {
  readonly kind = 'packet';

  readonly #device: WebBluetoothDeviceLike;
  readonly #mtu: number | undefined;
  #slice = 0;
  #ble: BleLink | null = null;
  #write: WebBluetoothCharacteristicLike | null = null;
  #reply: WebBluetoothCharacteristicLike | null = null;
  #connected = false;
  #lost = false;
  #queue: Uint8Array[] = [];
  #wake: (() => void) | null = null;
  #start = globalThis.performance.now();

  constructor(device: WebBluetoothDeviceLike, options: WebBluetoothOptions) {
    this.#device = device;
    this.#mtu = options.mtu;
  }

  readonly #onValue: Listener = (event) => {
    const target = (event as { target?: WebBluetoothCharacteristicLike | null } | null)?.target;
    const v = target?.value ?? this.#reply?.value;
    if (!v) return;
    // a copy: the browser may reuse the buffer of the value
    this.#queue.push(new Uint8Array(v.buffer, v.byteOffset, v.byteLength).slice());
    this.#wake?.();
  };

  readonly #onDisconnected: Listener = () => {
    this.#lost = true;
    this.#wake?.();
  };

  async open(link: RadioLink): Promise<void> {
    const ble = bleOf(link);
    const mtu = this.#mtu ?? ble.minMtu;
    if (!Number.isInteger(mtu) || mtu < ble.minMtu) {
      throw new TransportFailure('unsupported', `the MTU ${mtu} is below the declared minimum ${ble.minMtu}`, 'open');
    }
    if (mtu > MAX_MTU) {
      throw new TransportFailure('unsupported', `the MTU ${mtu} is above the largest MTU ${MAX_MTU}`, 'open');
    }
    await this.#release();
    const gatt = this.#device.gatt;
    if (!gatt) throw new TransportFailure('unsupported', 'the device has no GATT server', 'open');
    try {
      this.#device.addEventListener('gattserverdisconnected', this.#onDisconnected);
      this.#connected = true;
      const server = await gatt.connect();
      const serviceId = ble.service.toLowerCase();
      const service = await server.getPrimaryService(serviceId).catch((e: unknown) => {
        throw missing(e, `the service ${serviceId}`);
      });
      const characteristic = async (uuid: string, property: keyof WebBluetoothCharacteristicLike['properties']) => {
        const id = uuid.toLowerCase();
        const found = await service.getCharacteristic(id).catch((e: unknown) => {
          throw missing(e, `the characteristic ${id}`);
        });
        if (found.properties[property] !== true) {
          throw new TransportFailure('unsupported', `the characteristic ${id} does not offer ${property}`, 'open');
        }
        return found;
      };
      const write = await characteristic(ble.writeCharacteristic, ble.writeKind === 'withResponse' ? 'write' : 'writeWithoutResponse');
      const reply = await characteristic(ble.replyCharacteristic, ble.replyKind);
      this.#reply = reply;
      reply.addEventListener('characteristicvaluechanged', this.#onValue);
      await reply.startNotifications();
      this.#write = write;
    } catch (e) {
      await this.#release();
      throw failure(e, 'open');
    }
    this.#ble = ble;
    this.#slice = mtu - 3;
    this.#start = globalThis.performance.now();
  }

  /** The open link; a closed or lost one fails as disconnected. */
  #live(operation: string): { ble: BleLink; write: WebBluetoothCharacteristicLike } {
    if (this.#lost) throw new TransportFailure('disconnected', 'the device is gone', operation);
    if (this.#ble === null || this.#write === null) {
      throw new TransportFailure('disconnected', 'the device is closed', operation);
    }
    return { ble: this.#ble, write: this.#write };
  }

  async send(frame: SendFrame): Promise<void> {
    const bytes = takeFrame(frame);
    if (written.has(frame)) throw new TypeError('refused: not a frame of the pump (it was sent already)');
    this.#live('write');
    written.add(frame);
    try {
      for (let at = 0; at < bytes.length; at += this.#slice) {
        const { ble, write } = this.#live('write');
        const part = new Uint8Array(bytes.subarray(at, at + this.#slice));
        if (ble.writeKind === 'withResponse') await write.writeValueWithResponse(part);
        else await write.writeValueWithoutResponse(part);
      }
    } catch (e) {
      throw failure(e, 'write');
    }
  }

  async receive(deadline: number): Promise<Uint8Array> {
    for (;;) {
      this.#live('read');
      const value = this.#queue.shift();
      if (value !== undefined) return value;
      const left = deadline - this.now();
      if (left <= 0) throw new TransportFailure('timeout', 'nothing arrived by the deadline', 'read');
      let timer: ReturnType<typeof setTimeout> | undefined;
      await new Promise<void>((resolve) => {
        timer = setTimeout(resolve, Math.min(left, MAX_DELAY));
        this.#wake = resolve;
      });
      clearTimeout(timer);
      this.#wake = null;
    }
  }

  now(): number {
    return Math.round(globalThis.performance.now() - this.#start);
  }

  async apply(control: Control): Promise<void> {
    this.#live('control');
    switch (control.kind) {
      case 'timeout':
        return;
      case 'purge':
        this.#queue = [];
        return;
      default:
        throw new TransportFailure('unsupported', `a Bluetooth link has no ${control.kind} control`, 'control');
    }
  }

  vendorRequests(): MappedRequest[] {
    return [];
  }

  async vendor(): Promise<Uint8Array> {
    throw new TransportFailure('unsupported', 'a Bluetooth link has no vendor requests', 'vendor');
  }

  async close(): Promise<void> {
    await this.#release();
  }

  async #release(): Promise<void> {
    const reply = this.#reply;
    const lost = this.#lost;
    this.#reply = null;
    this.#write = null;
    this.#ble = null;
    this.#lost = false;
    this.#queue = [];
    this.#wake?.();
    // first, so that our own disconnect is not taken for a lost device
    this.#device.removeEventListener('gattserverdisconnected', this.#onDisconnected);
    if (reply !== null) {
      reply.removeEventListener('characteristicvaluechanged', this.#onValue);
      if (!lost) {
        try {
          await reply.stopNotifications();
        } catch {
          // the device is gone already
        }
      }
    }
    if (this.#connected) {
      this.#connected = false;
      try {
        this.#device.gatt?.disconnect();
      } catch {
        // disconnecting a device that went away is not an error
      }
    }
  }
}

/** A packet transport on a Web Bluetooth device the user picked (see [[requestBluetoothDevice]]). */
export function webBluetooth(device: WebBluetoothDeviceLike, options: WebBluetoothOptions = {}): Transport {
  return new WebBluetoothTransport(device, options);
}

/** The filters of `navigator.bluetooth.requestDevice` for a radio's link: its declared service. */
export function bluetoothFilters(link: RadioLink): { services: string[] }[] {
  return [{ services: [bleOf(link).service.toLowerCase()] }];
}

/** `navigator.bluetooth.requestDevice` with the declared service of a radio (a user gesture is needed). */
export async function requestBluetoothDeviceFor(link: RadioLink): Promise<WebBluetoothDeviceLike> {
  const bluetooth = (
    globalThis as { navigator?: { bluetooth?: { requestDevice(o: unknown): Promise<WebBluetoothDeviceLike> } } }
  ).navigator?.bluetooth;
  if (!bluetooth) {
    throw new TransportFailure('unsupported', 'this browser has no Web Bluetooth (navigator.bluetooth)', 'open');
  }
  return bluetooth.requestDevice({ filters: bluetoothFilters(link) });
}
