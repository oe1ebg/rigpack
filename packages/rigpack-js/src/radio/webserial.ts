// WebSerial stream transport (browsers), adapted from the seeded jayt transport. It opens a port the user picked with the
// settings of the radio's link, applies the controls the core admitted (a rate change closes and reopens the port) and sends
// only a `SendFrame` the pump issued. The browser types are described structurally, so the package needs no DOM typings.
import { takeFrame } from './frame.js';
import type { SendFrame } from './frame.js';
import { TransportFailure, messageOf } from './transport.js';
import type { Control, MappedRequest, RadioLink, SerialLink, Transport } from './transport.js';

/** What of a WebSerial `SerialPort` this transport uses. */
export interface WebSerialPortLike {
  readonly readable: ReadableStream<Uint8Array> | null;
  readonly writable: WritableStream<Uint8Array> | null;
  open(options: {
    baudRate: number;
    dataBits?: number;
    stopBits?: number;
    parity?: 'none' | 'even' | 'odd';
    flowControl?: 'none' | 'hardware';
    bufferSize?: number;
  }): Promise<void>;
  close(): Promise<void>;
  setSignals?(signals: { dataTerminalReady?: boolean; requestToSend?: boolean }): Promise<void>;
}

class WebSerialTransport implements Transport {
  readonly kind = 'stream';

  readonly #port: WebSerialPortLike;
  #link: SerialLink | null = null;
  #start = globalThis.performance.now();
  #reader: ReadableStreamDefaultReader<Uint8Array> | null = null;
  #writer: WritableStreamDefaultWriter<Uint8Array> | null = null;
  #pending: Promise<ReadableStreamReadResult<Uint8Array>> | null = null;

  constructor(port: WebSerialPortLike) {
    this.#port = port;
  }

  async open(link: RadioLink): Promise<void> {
    if (link.kind !== 'stream') throw new TransportFailure('unsupported', 'a serial port needs a stream link', 'open');
    if (link.serial.flowControl === 'software') {
      throw new TransportFailure('unsupported', 'WebSerial cannot do software flow control, which this radio asks for', 'open');
    }
    await this.#release();
    await this.#openWith(link.serial, link.serial.rate);
    this.#link = link.serial;
    this.#start = globalThis.performance.now();
  }

  async #openWith(s: SerialLink, rate: number): Promise<void> {
    try {
      await this.#port.open({
        baudRate: rate,
        dataBits: s.dataBits,
        stopBits: s.stopBits,
        parity: s.parity,
        flowControl: s.flowControl === 'hardware' ? 'hardware' : 'none',
      });
      if (!this.#port.readable || !this.#port.writable) throw new Error('the port has no streams after open');
      this.#reader = this.#port.readable.getReader();
      this.#writer = this.#port.writable.getWriter();
    } catch (e) {
      throw new TransportFailure('io', `could not open the port: ${messageOf(e)}`, 'open');
    }
  }

  async send(frame: SendFrame): Promise<void> {
    const bytes = takeFrame(frame);
    if (!this.#writer) throw new TransportFailure('disconnected', 'the port is closed');
    try {
      await this.#writer.write(bytes);
    } catch (e) {
      throw new TransportFailure('io', `serial write: ${messageOf(e)}`, 'write');
    }
  }

  async receive(deadline: number): Promise<Uint8Array> {
    if (!this.#reader) throw new TransportFailure('disconnected', 'the port is closed');
    // one read stays pending across calls, so bytes that arrive after a timeout are not lost
    this.#pending ??= this.#reader.read();
    let timer: ReturnType<typeof setTimeout> | undefined;
    const timeout = new Promise<'timeout'>((resolve) => {
      timer = setTimeout(() => resolve('timeout'), Math.max(0, deadline - this.now()));
    });
    try {
      const got = await Promise.race([this.#pending, timeout]);
      if (got === 'timeout') throw new TransportFailure('timeout', 'nothing arrived by the deadline', 'read');
      this.#pending = null;
      if (got.done) throw new TransportFailure('disconnected', 'the port is gone');
      return got.value;
    } catch (e) {
      if (e instanceof TransportFailure) {
        if (e.reason !== 'timeout') this.#pending = null;
        throw e;
      }
      this.#pending = null;
      throw new TransportFailure('io', `serial read: ${messageOf(e)}`, 'read');
    } finally {
      clearTimeout(timer);
    }
  }

  now(): number {
    return Math.round(globalThis.performance.now() - this.#start);
  }

  async apply(control: Control): Promise<void> {
    switch (control.kind) {
      case 'line': {
        const link = this.#link;
        if (link === null) throw new TransportFailure('disconnected', 'the port is closed');
        // WebSerial has no rate change on an open port: close and open again with the same settings
        await this.#release();
        await this.#openWith(link, control.rate);
        return;
      }
      case 'modem':
        if (!this.#port.setSignals) throw new TransportFailure('unsupported', 'this port has no modem lines', 'control');
        try {
          await this.#port.setSignals({ dataTerminalReady: control.dtr, requestToSend: control.rts });
        } catch (e) {
          throw new TransportFailure('io', `modem lines: ${messageOf(e)}`, 'control');
        }
        return;
      case 'timeout':
        return;
      case 'reset':
        throw new TransportFailure('unsupported', 'a serial port has no reset', 'control');
      case 'purge':
        // the core drained the pending bytes before this control; the Web Serial API has no input flush, and nothing is sent
        return;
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

  async #release(): Promise<void> {
    const reader = this.#reader;
    const writer = this.#writer;
    this.#reader = null;
    this.#writer = null;
    this.#pending = null;
    try {
      await reader?.cancel();
    } catch {
      // the stream is gone already
    }
    reader?.releaseLock();
    try {
      await writer?.close();
    } catch {
      // the stream is gone already
    }
    writer?.releaseLock();
    if (reader !== null || writer !== null) {
      try {
        await this.#port.close();
      } catch {
        // closing a port that went away is not an error
      }
    }
  }
}

/** A stream transport on a WebSerial port the user picked (see [[requestPort]]). */
export function webSerial(port: WebSerialPortLike): Transport {
  return new WebSerialTransport(port);
}

/** `navigator.serial.requestPort()` (a user gesture is needed); only here so callers need no DOM typings. */
export async function requestPort(
  filters: { usbVendorId?: number; usbProductId?: number }[] = [],
): Promise<WebSerialPortLike> {
  const serial = (globalThis as { navigator?: { serial?: { requestPort(o: unknown): Promise<WebSerialPortLike> } } })
    .navigator?.serial;
  if (!serial) throw new TransportFailure('unsupported', 'this browser has no WebSerial (navigator.serial)', 'open');
  return serial.requestPort({ filters });
}
