// Doubles of the radio unit tier: a scripted session, a recording transport, an in-memory backup target. Data-free; no path
// here is a literal home or system temp path.
import { mkdtempSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import type { BackupTarget, StoreResult } from '../../src/radio/backup.js';
import type { EndOut, SessionLike, StepOut } from '../../src/radio/pump.js';
import { TransportFailure } from '../../src/radio/transport.js';
import type { Control, MappedRequest, RadioLink, Transport } from '../../src/radio/transport.js';
import { takeFrame, takeVendor } from '../../src/radio/frame.js';
import type { SendFrame, VendorCall, VendorRequestData } from '../../src/radio/frame.js';

export const streamLink: Extract<RadioLink, { kind: 'stream' }> = {
  kind: 'stream',
  serial: { rate: 9600, dataBits: 8, parity: 'even', stopBits: 2, interFrameMs: 0 },
};

export const packetLink: Extract<RadioLink, { kind: 'packet' }> = {
  kind: 'packet',
  usb: {
    match: { vendorId: 4660, productId: 22136 },
    interface: 1,
    endpointOut: 2,
    endpointIn: 0x83,
    inBufferSize: 64,
    inHeaderBytes: 0,
    sendTimeoutMs: 100,
    recvTimeoutMs: 100,
    zeroLengthPackets: false,
    resetOnStart: false,
  },
};

/** A fresh directory under the platform's temp folder. */
export function tempDir(): string {
  return mkdtempSync(path.join(tmpdir(), 'rigpack-js-'));
}

/** A session that answers `start` and each `step` with the next scripted output, and records the events it got. */
export class ScriptedSession implements SessionLike {
  readonly events: Record<string, unknown>[] = [];
  freed = 0;
  #at = 0;

  constructor(private readonly script: (StepOut | EndOut)[]) {}

  start(): StepOut | EndOut {
    return this.#next();
  }

  step(event: Record<string, unknown>): StepOut | EndOut {
    this.events.push(event);
    return this.#next();
  }

  free(): void {
    this.freed += 1;
  }

  #next(): StepOut | EndOut {
    const out = this.script[this.#at];
    this.#at += 1;
    if (out === undefined) throw new Error('the script ran out');
    return out;
  }
}

export const okEnd = (result: Record<string, unknown> = {}, image?: Uint8Array): EndOut => ({
  kind: 'end',
  ok: true,
  result,
  ...(image === undefined ? {} : { image }),
});

export const errorEnd = (code: string, message = 'refused', exit?: number): EndOut => ({
  kind: 'end',
  ok: false,
  error: { code, message },
  ...(exit === undefined ? {} : { exit }),
});

/** A transport that records what it was asked and fails where told to. */
export class RecordingTransport implements Transport {
  readonly calls: string[] = [];
  readonly sent: Uint8Array[] = [];
  readonly vendored: VendorRequestData[] = [];
  readonly controls: Control[] = [];
  closed = 0;
  clock = 0;
  received: Uint8Array[] = [new Uint8Array([1, 2, 3])];
  fail: Partial<Record<'open' | 'send' | 'receive' | 'apply' | 'vendor' | 'map' | 'close', unknown>> = {};
  mapped: MappedRequest[] = [];

  constructor(readonly kind: 'stream' | 'packet' = 'stream') {}

  open(link: RadioLink, receive: number | null): Promise<void> {
    this.calls.push(`open:${link.kind}:${String(receive)}`);
    return this.#maybe('open');
  }

  async send(frame: SendFrame): Promise<void> {
    this.calls.push('send');
    await this.#maybe('send');
    this.sent.push(takeFrame(frame));
  }

  async receive(deadline: number): Promise<Uint8Array> {
    this.calls.push(`receive:${String(deadline)}`);
    await this.#maybe('receive');
    return this.received.shift() ?? new Uint8Array(0);
  }

  now(): number {
    this.clock += 1;
    return this.clock;
  }

  async apply(control: Control): Promise<void> {
    this.calls.push(`apply:${control.kind}`);
    await this.#maybe('apply');
    this.controls.push(control);
  }

  vendorRequests(control: Control): MappedRequest[] {
    this.calls.push(`map:${control.kind}`);
    if (this.fail.map !== undefined) throw this.fail.map;
    return this.mapped;
  }

  async vendor(call: VendorCall): Promise<Uint8Array> {
    this.calls.push('vendor');
    await this.#maybe('vendor');
    this.vendored.push(takeVendor(call));
    return new Uint8Array(0);
  }

  close(): Promise<void> {
    this.closed += 1;
    return this.#maybe('close');
  }

  #maybe(what: keyof RecordingTransport['fail']): Promise<void> {
    const f = this.fail[what];
    return f === undefined ? Promise.resolve() : Promise.reject(f instanceof Error ? f : new Error(String(f)));
  }
}

export const timeout = (): TransportFailure => new TransportFailure('timeout', 'nothing arrived');

/** A backup target that records its calls. */
export class MemoryTarget implements BackupTarget {
  readonly folders: string[] = [];
  readonly stored: [string, Uint8Array][] = [];
  usable = true;
  result: StoreResult = { kind: 'stored' };

  folder(path: string): Promise<boolean> {
    this.folders.push(path);
    return Promise.resolve(this.usable);
  }

  store(path: string, bytes: Uint8Array): Promise<StoreResult> {
    this.stored.push([path, bytes]);
    return Promise.resolve(this.result);
  }
}
