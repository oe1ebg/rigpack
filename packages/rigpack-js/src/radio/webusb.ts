// WebUSB packet transport (SPEC R12, R10; ADR 0013). It selects the configuration and claims the interface of the pack's
// USB settings, does `transferOut` and `transferIn` on the pack's endpoints with the receive size of the open step, does
// control transfers only for the vendor steps of the core, applies reset, maps no vendor requests, and opens the same device
// again on a reopen step. It sends only a `SendFrame` or a `VendorCall` the pump issued. The browser types are structural.
import { takeFrame, takeVendor } from './frame.js';
import type { SendFrame, VendorCall } from './frame.js';
import { TransportFailure, messageOf } from './transport.js';
import type { Control, MappedRequest, RadioLink, Transport, UsbLink } from './transport.js';

type Status = 'ok' | 'stall' | 'babble';

/** What of a WebUSB `USBDevice` this transport uses. */
export interface WebUsbDeviceLike {
  readonly configuration?: { configurationValue: number } | null;
  open(): Promise<void>;
  close(): Promise<void>;
  reset(): Promise<void>;
  selectConfiguration(value: number): Promise<void>;
  claimInterface(number: number): Promise<void>;
  releaseInterface(number: number): Promise<void>;
  transferOut(endpoint: number, data: Uint8Array): Promise<{ status: Status; bytesWritten?: number }>;
  transferIn(endpoint: number, length: number): Promise<{ status: Status; data?: { buffer: ArrayBuffer; byteOffset: number; byteLength: number } }>;
  controlTransferOut(
    setup: { requestType: 'vendor'; recipient: 'device'; request: number; value: number; index: number },
    data?: Uint8Array,
  ): Promise<{ status: Status }>;
  controlTransferIn(
    setup: { requestType: 'vendor'; recipient: 'device'; request: number; value: number; index: number },
    length: number,
  ): Promise<{ status: Status; data?: { buffer: ArrayBuffer; byteOffset: number; byteLength: number } }>;
}

type InResult = Awaited<ReturnType<WebUsbDeviceLike['transferIn']>>;

/** An endpoint address without its direction bit, as WebUSB names an endpoint. */
const endpointNumber = (address: number): number => address & 0x7f;

function gone(e: unknown): boolean {
  const n = (e as { name?: unknown } | null)?.name;
  return n === 'NotFoundError' || n === 'NetworkError' || /disconnect|no device|not found/i.test(messageOf(e));
}

function failure(e: unknown, operation: string): TransportFailure {
  if (e instanceof TransportFailure) return e;
  return gone(e)
    ? new TransportFailure('disconnected', `the device is gone: ${messageOf(e)}`, operation)
    : new TransportFailure('io', `${operation}: ${messageOf(e)}`, operation);
}

class WebUsbTransport implements Transport {
  readonly kind = 'packet';

  readonly #device: WebUsbDeviceLike;
  #usb: UsbLink | null = null;
  #receive = 0;
  #start = globalThis.performance.now();
  #pending: Promise<InResult> | null = null;
  #claimed = false;

  constructor(device: WebUsbDeviceLike) {
    this.#device = device;
  }

  async open(link: RadioLink, receive: number | null): Promise<void> {
    if (link.kind !== 'packet') throw new TransportFailure('unsupported', 'a USB device needs a packet link', 'open');
    await this.#release();
    const u = link.usb;
    try {
      await this.#device.open();
      if (this.#device.configuration === null || this.#device.configuration === undefined) {
        await this.#device.selectConfiguration(1);
      }
      await this.#device.claimInterface(u.interface);
      this.#claimed = true;
      if (u.resetOnStart) await this.#device.reset();
    } catch (e) {
      throw failure(e, 'open');
    }
    this.#usb = u;
    this.#receive = receive ?? u.inBufferSize;
    this.#start = globalThis.performance.now();
  }

  #settings(): UsbLink {
    if (this.#usb === null) throw new TransportFailure('disconnected', 'the device is closed');
    return this.#usb;
  }

  async send(frame: SendFrame): Promise<void> {
    const bytes = takeFrame(frame);
    const u = this.#settings();
    try {
      const r = await this.#device.transferOut(endpointNumber(u.endpointOut), bytes);
      if (r.status !== 'ok') throw new TransportFailure('io', `transfer out: ${r.status}`, 'write');
      if (u.zeroLengthPackets) await this.#device.transferOut(endpointNumber(u.endpointOut), new Uint8Array(0));
    } catch (e) {
      throw failure(e, 'write');
    }
  }

  async receive(deadline: number): Promise<Uint8Array> {
    const u = this.#settings();
    // one transfer stays pending across calls, so a packet that arrives after a timeout is not lost
    this.#pending ??= this.#device.transferIn(endpointNumber(u.endpointIn), this.#receive);
    let timer: ReturnType<typeof setTimeout> | undefined;
    const timeout = new Promise<'timeout'>((resolve) => {
      timer = setTimeout(() => resolve('timeout'), Math.max(0, deadline - this.now()));
    });
    try {
      const got = await Promise.race([this.#pending, timeout]);
      if (got === 'timeout') throw new TransportFailure('timeout', 'nothing arrived by the deadline', 'read');
      this.#pending = null;
      if (got.status !== 'ok') throw new TransportFailure('io', `transfer in: ${got.status}`, 'read');
      const d = got.data;
      return d === undefined ? new Uint8Array(0) : new Uint8Array(d.buffer.slice(d.byteOffset, d.byteOffset + d.byteLength));
    } catch (e) {
      if (!(e instanceof TransportFailure && e.reason === 'timeout')) this.#pending = null;
      throw failure(e, 'read');
    } finally {
      clearTimeout(timer);
    }
  }

  now(): number {
    return Math.round(globalThis.performance.now() - this.#start);
  }

  async apply(control: Control): Promise<void> {
    this.#settings();
    switch (control.kind) {
      case 'reset':
        try {
          await this.#device.reset();
        } catch (e) {
          throw failure(e, 'control');
        }
        return;
      case 'timeout':
        return;
      case 'purge':
        throw new TransportFailure('unsupported', 'a USB device has no purge control', 'control');
      default:
        throw new TransportFailure('unsupported', `a USB device has no ${control.kind} control`, 'control');
    }
  }

  vendorRequests(): MappedRequest[] {
    return [];
  }

  async vendor(call: VendorCall): Promise<Uint8Array> {
    const r = takeVendor(call);
    this.#settings();
    const setup = { requestType: 'vendor', recipient: 'device', request: r.request, value: r.value, index: r.index } as const;
    try {
      if (r.direction === 'out') {
        const out = await this.#device.controlTransferOut(setup, r.data ?? new Uint8Array(0));
        if (out.status !== 'ok') throw new TransportFailure('io', `control transfer out: ${out.status}`, 'vendor');
        return new Uint8Array(0);
      }
      const got = await this.#device.controlTransferIn(setup, r.length ?? 0);
      if (got.status !== 'ok') throw new TransportFailure('io', `control transfer in: ${got.status}`, 'vendor');
      const d = got.data;
      return d === undefined ? new Uint8Array(0) : new Uint8Array(d.buffer.slice(d.byteOffset, d.byteOffset + d.byteLength));
    } catch (e) {
      throw failure(e, 'vendor');
    }
  }

  async close(): Promise<void> {
    await this.#release();
  }

  async #release(): Promise<void> {
    this.#pending = null;
    const u = this.#usb;
    this.#usb = null;
    if (this.#claimed && u !== null) {
      this.#claimed = false;
      try {
        await this.#device.releaseInterface(u.interface);
      } catch {
        // the device is gone already
      }
      try {
        await this.#device.close();
      } catch {
        // closing a device that went away is not an error
      }
    }
  }
}

/** A packet transport on a WebUSB device the user picked (see [[requestUsbDevice]]). */
export function webUsb(device: WebUsbDeviceLike): Transport {
  return new WebUsbTransport(device);
}

/** The filters of `navigator.usb.requestDevice` for a packet link: its USB match. */
export function usbFilters(link: RadioLink): { vendorId: number; productId: number }[] {
  if (link.kind !== 'packet') throw new TransportFailure('unsupported', 'this radio has no USB link', 'open');
  return [{ vendorId: link.usb.match.vendorId, productId: link.usb.match.productId }];
}

/** `navigator.usb.requestDevice` with the filters of a radio's USB match (a user gesture is needed). */
export async function requestUsbDeviceFor(link: RadioLink): Promise<WebUsbDeviceLike> {
  const usb = (globalThis as { navigator?: { usb?: { requestDevice(o: unknown): Promise<WebUsbDeviceLike> } } }).navigator
    ?.usb;
  if (!usb) throw new TransportFailure('unsupported', 'this browser has no WebUSB (navigator.usb)', 'open');
  return usb.requestDevice({ filters: usbFilters(link) });
}
