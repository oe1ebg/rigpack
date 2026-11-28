// Node stream transport on the optional peer dependency `serialport` (>= 12), adapted from the seeded jayt transport
// (structure only). It opens a port by path with the settings of the radio's link, applies the controls the core admitted
// (line rate, modem lines, timeout) and sends only a `SendFrame` the pump issued. Nothing here imports `serialport` until a
// port is opened without an injected constructor, so the package works without it.
import { takeFrame } from './frame.js';
import type { SendFrame } from './frame.js';
import { TransportFailure, concat, messageOf } from './transport.js';
import type { Control, MappedRequest, RadioLink, SerialLink, Transport } from './transport.js';

/** What of a `serialport` `SerialPort` this transport uses. */
export interface NodeSerialPortLike {
  on(event: 'data', listener: (chunk: Uint8Array) => void): unknown;
  on(event: 'error', listener: (error: Error) => void): unknown;
  on(event: 'close', listener: () => void): unknown;
  open(callback: (error?: Error | null) => void): unknown;
  write(data: Uint8Array, callback: (error?: Error | null) => void): unknown;
  drain(callback: (error?: Error | null) => void): unknown;
  flush(callback: (error?: Error | null) => void): unknown;
  update(options: { baudRate: number }, callback: (error?: Error | null) => void): unknown;
  set(options: { dtr?: boolean; rts?: boolean }, callback: (error?: Error | null) => void): unknown;
  close(callback: (error?: Error | null) => void): unknown;
  readonly isOpen: boolean;
}

export interface NodeSerialPortOptions {
  path: string;
  baudRate: number;
  dataBits: number;
  stopBits: number;
  parity: 'none' | 'even' | 'odd';
  rtscts: boolean;
  xon: boolean;
  xoff: boolean;
  autoOpen: false;
}

export type NodeSerialPortConstructor = new (options: NodeSerialPortOptions) => NodeSerialPortLike;

/** Options of [[nodeSerial]]. */
export interface NodeSerialOptions {
  /** The `SerialPort` class of the `serialport` package; leave it out to import that package now. */
  SerialPort?: NodeSerialPortConstructor;
}

function promisify(call: (cb: (error?: Error | null) => void) => unknown): Promise<void> {
  return new Promise((resolve, reject) => {
    call((error) => (error ? reject(error) : resolve()));
  });
}

async function importSerialPort(): Promise<NodeSerialPortConstructor> {
  const name = 'serialport';
  try {
    const mod = (await import(/* @vite-ignore */ /* webpackIgnore: true */ name)) as {
      SerialPort?: NodeSerialPortConstructor;
    };
    if (!mod.SerialPort) throw new Error('the module has no SerialPort export');
    return mod.SerialPort;
  } catch (e) {
    throw new TransportFailure(
      'unsupported',
      `the optional peer dependency "serialport" (>= 12) is needed for the Node transport: ${messageOf(e)}`,
      'open',
    );
  }
}

class NodeSerialTransport implements Transport {
  readonly kind = 'stream';

  readonly #path: string;
  readonly #options: NodeSerialOptions;
  #port: NodeSerialPortLike | null = null;
  #start = globalThis.performance.now();
  #chunks: Uint8Array[] = [];
  #wake: (() => void) | null = null;
  #failure: TransportFailure | null = null;
  #open: SerialLink | null = null;

  constructor(path: string, options: NodeSerialOptions) {
    this.#path = path;
    this.#options = options;
  }

  async open(link: RadioLink): Promise<void> {
    if (link.kind !== 'stream') throw new TransportFailure('unsupported', 'a serial port needs a stream link', 'open');
    await this.#release();
    const s = link.serial;
    const Port = this.#options.SerialPort ?? (await importSerialPort());
    const port = new Port({
      path: this.#path,
      baudRate: s.rate,
      dataBits: s.dataBits,
      stopBits: s.stopBits,
      parity: s.parity,
      rtscts: s.flowControl === 'hardware',
      xon: s.flowControl === 'software',
      xoff: s.flowControl === 'software',
      autoOpen: false,
    });
    this.#chunks = [];
    this.#failure = null;
    port.on('data', (chunk) => {
      this.#chunks.push(Uint8Array.from(chunk));
      this.#wake?.();
    });
    port.on('error', (error) => {
      this.#failure = new TransportFailure('io', `serial I/O: ${error.message}`, 'read');
      this.#wake?.();
    });
    port.on('close', () => {
      if (this.#port === port) this.#failure = new TransportFailure('disconnected', 'the port is gone');
      this.#wake?.();
    });
    this.#port = port;
    try {
      await promisify((cb) => port.open(cb));
    } catch (e) {
      this.#port = null;
      throw new TransportFailure('io', `could not open ${this.#path}: ${messageOf(e)}`, 'open');
    }
    this.#open = s;
    this.#start = globalThis.performance.now();
  }

  async send(frame: SendFrame): Promise<void> {
    const bytes = takeFrame(frame);
    const port = this.#live();
    try {
      await promisify((cb) => port.write(bytes, cb));
      await promisify((cb) => port.drain(cb));
    } catch (e) {
      throw new TransportFailure('io', `serial write: ${messageOf(e)}`, 'write');
    }
  }

  async receive(deadline: number): Promise<Uint8Array> {
    this.#live();
    if (this.#chunks.length === 0) {
      let timer: ReturnType<typeof setTimeout> | undefined;
      await new Promise<void>((resolve) => {
        this.#wake = resolve;
        timer = setTimeout(resolve, Math.max(0, deadline - this.now()));
      });
      clearTimeout(timer);
      this.#wake = null;
    }
    // a failure that came after the last bytes still lets those bytes be read first
    if (this.#chunks.length === 0) {
      this.#live();
      throw new TransportFailure('timeout', 'nothing arrived by the deadline', 'read');
    }
    const bytes = concat(this.#chunks);
    this.#chunks = [];
    return bytes;
  }

  now(): number {
    return Math.round(globalThis.performance.now() - this.#start);
  }

  async apply(control: Control): Promise<void> {
    const port = this.#live();
    try {
      switch (control.kind) {
        case 'line':
          if (
            this.#open !== null &&
            (control.dataBits !== this.#open.dataBits ||
              control.parity !== this.#open.parity ||
              control.stopBits !== this.#open.stopBits)
          ) {
            throw new TransportFailure('unsupported', 'only the rate of an open serial port can change', 'control');
          }
          await promisify((cb) => port.update({ baudRate: control.rate }, cb));
          return;
        case 'modem':
          await promisify((cb) => port.set({ dtr: control.dtr, rts: control.rts }, cb));
          return;
        case 'timeout':
          // reads wait for the deadline of the step; this transport has no other timeout
          return;
        case 'reset':
          throw new TransportFailure('unsupported', 'a serial port has no reset', 'control');
        case 'purge':
          // the core has drained and kept the pending bytes; this drops what is still held and writes nothing
          this.#chunks = [];
          await promisify((cb) => port.flush(cb));
          return;
      }
    } catch (e) {
      if (e instanceof TransportFailure) throw e;
      throw new TransportFailure('io', `serial control: ${messageOf(e)}`, 'control');
    }
  }

  vendorRequests(): MappedRequest[] {
    return [];
  }

  vendor(): Promise<Uint8Array> {
    return Promise.reject(new TransportFailure('unsupported', 'a serial port has no vendor requests', 'vendor'));
  }

  async close(): Promise<void> {
    await this.#release();
  }

  #live(): NodeSerialPortLike {
    const port = this.#port;
    if (port === null) throw new TransportFailure('disconnected', 'the port is closed');
    if (this.#failure && this.#chunks.length === 0) throw this.#failure;
    return port;
  }

  async #release(): Promise<void> {
    const port = this.#port;
    this.#port = null;
    this.#open = null;
    if (port?.isOpen) {
      try {
        await promisify((cb) => port.close(cb));
      } catch {
        // closing a port that went away is not an error
      }
    }
  }
}

/** A stream transport on the serial port at `path` (needs the optional peer dependency `serialport`). */
export function nodeSerial(path: string, options: NodeSerialOptions = {}): Transport {
  return new NodeSerialTransport(path, options);
}
