// Structural fakes of the ports the transports drive: a `serialport` port, a WebSerial port and a WebUSB device.
import type { NodeSerialPortConstructor, NodeSerialPortLike, NodeSerialPortOptions } from '../../src/radio/node-serial.js';
import type { WebSerialPortLike } from '../../src/radio/webserial.js';
import type { WebUsbDeviceLike } from '../../src/radio/webusb.js';

type Cb = (error?: Error | null) => void;

export class FakeSerialPort {
  readonly written: Uint8Array[] = [];
  readonly updates: number[] = [];
  flushes = 0;
  readonly signals: { dtr?: boolean; rts?: boolean }[] = [];
  options: NodeSerialPortOptions | null = null;
  opened = 0;
  closed = 0;
  isOpen = false;
  failOpen: Error | null = null;
  failWrite: Error | null = null;
  failUpdate: Error | null = null;
  listeners: { data?: (c: Uint8Array) => void; error?: (e: Error) => void; close?: () => void } = {};

  constructorFor(): NodeSerialPortConstructor {
    // eslint-disable-next-line @typescript-eslint/no-this-alias
    const fake = this;
    return class implements NodeSerialPortLike {
      constructor(options: NodeSerialPortOptions) {
        fake.options = options;
      }
      get isOpen(): boolean {
        return fake.isOpen;
      }
      on(event: 'data' | 'error' | 'close', listener: never): unknown {
        (fake.listeners as Record<string, unknown>)[event] = listener;
        return this;
      }
      open(cb: Cb): void {
        fake.opened += 1;
        if (fake.failOpen) return cb(fake.failOpen);
        fake.isOpen = true;
        cb();
      }
      write(data: Uint8Array, cb: Cb): void {
        if (fake.failWrite) return cb(fake.failWrite);
        fake.written.push(Uint8Array.from(data));
        cb();
      }
      drain(cb: Cb): void {
        cb();
      }
      flush(cb: Cb): void {
        fake.flushes += 1;
        cb();
      }
      update(o: { baudRate: number }, cb: Cb): void {
        if (fake.failUpdate) return cb(fake.failUpdate);
        fake.updates.push(o.baudRate);
        cb();
      }
      set(o: { dtr?: boolean; rts?: boolean }, cb: Cb): void {
        fake.signals.push(o);
        cb();
      }
      close(cb: Cb): void {
        fake.closed += 1;
        fake.isOpen = false;
        cb();
      }
    };
  }

  emit(bytes: number[]): void {
    this.listeners.data?.(Uint8Array.from(bytes));
  }
}

/** A WebSerial port over two controllable streams. */
export class FakeWebSerialPort implements WebSerialPortLike {
  readable: ReadableStream<Uint8Array> | null = null;
  writable: WritableStream<Uint8Array> | null = null;
  readonly written: Uint8Array[] = [];
  readonly opens: Parameters<WebSerialPortLike['open']>[0][] = [];
  closes = 0;
  signals: { dataTerminalReady?: boolean; requestToSend?: boolean }[] = [];
  noStreams = false;
  failOpen: Error | null = null;
  withSignals = true;
  #push: ((c: Uint8Array) => void) | null = null;
  #end: (() => void) | null = null;

  setSignals?: NonNullable<WebSerialPortLike['setSignals']>;

  constructor() {
    this.#fresh();
    if (this.withSignals) {
      this.setSignals = (s) => {
        this.signals.push(s);
        return Promise.resolve();
      };
    }
  }

  #fresh(): void {
    this.readable = new ReadableStream<Uint8Array>({
      start: (controller) => {
        this.#push = (c) => controller.enqueue(c);
        this.#end = () => controller.close();
      },
    });
    this.writable = new WritableStream<Uint8Array>({
      write: (chunk) => {
        this.written.push(Uint8Array.from(chunk));
      },
    });
  }

  open(options: Parameters<WebSerialPortLike['open']>[0]): Promise<void> {
    this.opens.push(options);
    if (this.failOpen) return Promise.reject(this.failOpen);
    if (this.noStreams) {
      this.readable = null;
      this.writable = null;
    } else if (this.opens.length > 1) {
      this.#fresh();
    }
    return Promise.resolve();
  }

  close(): Promise<void> {
    this.closes += 1;
    return Promise.resolve();
  }

  emit(bytes: number[]): void {
    this.#push?.(Uint8Array.from(bytes));
  }

  end(): void {
    this.#end?.();
  }
}

type Transfer = { status: 'ok' | 'stall' | 'babble'; data?: { buffer: ArrayBuffer; byteOffset: number; byteLength: number } };

/** A WebUSB device whose IN transfers are answered from a queue (or stay pending when the queue is empty). */
export class FakeUsbDevice implements WebUsbDeviceLike {
  configuration: { configurationValue: number } | null = null;
  readonly calls: string[] = [];
  readonly out: { endpoint: number; data: Uint8Array }[] = [];
  readonly controls: { request: number; value: number; index: number; data?: Uint8Array; length?: number }[] = [];
  readonly inRequests: { endpoint: number; length: number }[] = [];
  inQueue: (Transfer | Error)[] = [];
  outStatus: 'ok' | 'stall' | 'babble' = 'ok';
  controlStatus: 'ok' | 'stall' | 'babble' = 'ok';
  failOpen: Error | null = null;
  failOut: Error | null = null;
  failReset: Error | null = null;
  #waiting: ((t: Transfer) => void) | null = null;

  open(): Promise<void> {
    this.calls.push('open');
    return this.failOpen ? Promise.reject(this.failOpen) : Promise.resolve();
  }
  close(): Promise<void> {
    this.calls.push('close');
    return Promise.resolve();
  }
  reset(): Promise<void> {
    this.calls.push('reset');
    return this.failReset ? Promise.reject(this.failReset) : Promise.resolve();
  }
  selectConfiguration(value: number): Promise<void> {
    this.calls.push(`configuration:${String(value)}`);
    this.configuration = { configurationValue: value };
    return Promise.resolve();
  }
  claimInterface(n: number): Promise<void> {
    this.calls.push(`claim:${String(n)}`);
    return Promise.resolve();
  }
  releaseInterface(n: number): Promise<void> {
    this.calls.push(`release:${String(n)}`);
    return Promise.resolve();
  }
  transferOut(endpoint: number, data: Uint8Array): Promise<{ status: 'ok' | 'stall' | 'babble' }> {
    if (this.failOut) return Promise.reject(this.failOut);
    this.out.push({ endpoint, data: Uint8Array.from(data) });
    return Promise.resolve({ status: this.outStatus });
  }
  transferIn(endpoint: number, length: number): Promise<Transfer> {
    this.inRequests.push({ endpoint, length });
    const next = this.inQueue.shift();
    if (next instanceof Error) return Promise.reject(next);
    if (next) return Promise.resolve(next);
    return new Promise((resolve) => {
      this.#waiting = resolve;
    });
  }
  controlTransferOut(
    setup: { request: number; value: number; index: number },
    data?: Uint8Array,
  ): Promise<{ status: 'ok' | 'stall' | 'babble' }> {
    this.controls.push({ request: setup.request, value: setup.value, index: setup.index, ...(data === undefined ? {} : { data }) });
    return Promise.resolve({ status: this.controlStatus });
  }
  controlTransferIn(setup: { request: number; value: number; index: number }, length: number): Promise<Transfer> {
    this.controls.push({ request: setup.request, value: setup.value, index: setup.index, length });
    return Promise.resolve({ status: this.controlStatus, data: view([7, 7]) });
  }

  arrive(bytes: number[]): void {
    this.#waiting?.({ status: 'ok', data: view(bytes) });
    this.#waiting = null;
  }
}

export function view(bytes: number[]): { buffer: ArrayBuffer; byteOffset: number; byteLength: number } {
  const u = Uint8Array.from(bytes);
  return { buffer: u.buffer, byteOffset: 0, byteLength: u.length };
}
