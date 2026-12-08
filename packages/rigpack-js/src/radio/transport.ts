// What a transport is and what it may fail with (SPEC R12; ADR 0028). A transport carries bytes and nothing else: it holds no
// rule. `send` takes only a `SendFrame` and `vendor` only a `VendorCall` (frame.ts), both of which only the pump makes from
// a step of the session core.
import type { RadioDescriptor } from '../generated/contract.js';
import type { SendFrame, VendorCall } from './frame.js';

/** The serial settings of a stream link, from the pack's compiled protocol. `flowControl` is only set when a link asks. */
export interface SerialLink {
  rate: number;
  dataBits: number;
  parity: 'none' | 'even' | 'odd';
  stopBits: number;
  interFrameMs: number;
  flowControl?: 'none' | 'hardware' | 'software';
}

/** The USB settings of a packet link, from the pack's compiled protocol. */
export interface UsbLink {
  match: { vendorId: number; productId: number };
  interface: number;
  endpointOut: number;
  endpointIn: number;
  inBufferSize: number;
  inHeaderBytes: number;
  sendTimeoutMs: number;
  recvTimeoutMs: number;
  zeroLengthPackets: boolean;
  resetOnStart: boolean;
}

/** The GATT settings of a packet link, from the pack's compiled protocol (ADR 0037). */
export interface BleLink {
  service: string;
  writeCharacteristic: string;
  replyCharacteristic: string;
  writeKind: 'withResponse' | 'withoutResponse';
  replyKind: 'notify' | 'indicate';
  minMtu: number;
}

/** How a radio is reached. A packet link without `usb` is reached only over Bluetooth, through its `ble`. */
export type RadioLink = { kind: 'stream'; serial: SerialLink } | { kind: 'packet'; usb?: UsbLink; ble?: BleLink };

/** A radio of the product, as `radios()` lists it: the contract's descriptor, its link narrowed to `RadioLink`. */
export type RadioInfo = Omit<RadioDescriptor, 'link'> & { link: RadioLink };

/** A line or modem setting the core admitted, as a step carries it. */
export type Control =
  | { kind: 'line'; rate: number; dataBits: number; parity: 'none' | 'even' | 'odd'; stopBits: number }
  | { kind: 'modem'; dtr: boolean; rts: boolean }
  | { kind: 'timeout'; ms: number }
  | { kind: 'reset' }
  | { kind: 'purge' };

/** An inert vendor request a transport maps a control to (none for the transports of this package). */
export interface MappedRequest {
  direction: 'in' | 'out';
  request: number;
  value: number;
  index: number;
  length?: number;
  data?: number[];
}

export type FailureReason = 'timeout' | 'disconnected' | 'unsupported' | 'io';

/** What a transport throws: the pump turns it into a failed or disconnected event and the core decides. */
export class TransportFailure extends Error {
  readonly reason: FailureReason;
  readonly operation: string | undefined;

  constructor(reason: FailureReason, message: string, operation?: string) {
    super(message);
    this.name = 'TransportFailure';
    this.reason = reason;
    this.operation = operation;
  }
}

/** A transport. The pump opens it (again, on a reopen step), drives it and closes it. */
export interface Transport {
  readonly kind: 'stream' | 'packet';
  /** Open the link, or open the same one again; `receive` is the receive size of a packet link. */
  open(link: RadioLink, receive: number | null): Promise<void>;
  /** Send the bytes of a send step. Anything but a frame the pump issued is refused. */
  send(frame: SendFrame): Promise<void>;
  /** What arrives by `deadline` on this transport's clock; a `timeout` failure when nothing does. */
  receive(deadline: number): Promise<Uint8Array>;
  /** The clock of the link, in milliseconds. */
  now(): number;
  /** Apply a control the core admitted. */
  apply(control: Control): Promise<void>;
  /** The vendor requests that carry out a control (none: these transports apply it themselves). */
  vendorRequests(control: Control): MappedRequest[];
  /** Perform the vendor request of a vendor step. */
  vendor(call: VendorCall): Promise<Uint8Array>;
  close(): Promise<void>;
}

/** The message of whatever was thrown. */
export function messageOf(e: unknown): string {
  return e instanceof Error ? e.message : String(e);
}

/** A failure for whatever was thrown (a `TransportFailure` stays as it is). */
export function failureOf(e: unknown, operation: string): TransportFailure {
  if (e instanceof TransportFailure) return e;
  return new TransportFailure('io', messageOf(e), operation);
}

const EMPTY = new Uint8Array(0);

/** The bytes of the chunks as one buffer. */
export function concat(chunks: Uint8Array[]): Uint8Array {
  if (chunks.length === 0) return EMPTY;
  if (chunks.length === 1) return chunks[0] as Uint8Array;
  const out = new Uint8Array(chunks.reduce((n, c) => n + c.length, 0));
  let at = 0;
  for (const c of chunks) {
    out.set(c, at);
    at += c.length;
  }
  return out;
}
