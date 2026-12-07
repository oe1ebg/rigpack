// A fake GATT peer of the tests: it plays the packet transcripts of `conformance/toypacket/ble/`, one per open, as a packet
// transport on a virtual clock. One `send` event is one written value (at most the MTU minus 3 bytes), one `recv` event one
// notification. Data-free.
import { readdirSync } from 'node:fs';
import path from 'node:path';
import { takeFrame } from '../../src/radio/frame.js';
import type { SendFrame } from '../../src/radio/frame.js';
import { TransportFailure } from '../../src/radio/transport.js';
import type { MappedRequest, Transport } from '../../src/radio/transport.js';
import { conformanceDir, hex, readJson } from './conformance.js';

export interface RadioEventRow {
  session: string;
  id: string;
  at_ms: number;
  hex: string;
}

interface GattEvent {
  send?: string;
  recv?: string;
  at?: number;
  disconnect?: boolean;
}

/** The sessions of a scenario in order, and the events they hold; `quiet` takes the event frames out. */
export function bleScenario(name: string, quiet = false): { scripts: GattEvent[][]; events: RadioEventRow[] } {
  const dir = path.join(conformanceDir, 'toypacket', 'ble', name);
  const scripts: GattEvent[][] = [];
  const events: RadioEventRow[] = [];
  for (const file of readdirSync(dir).filter((f) => f.endsWith('-gatt.json')).sort()) {
    const doc = readJson<{ events: GattEvent[]; driver: { events: RadioEventRow[] } }>('toypacket', 'ble', name, file);
    const frames = new Set(doc.driver.events.map((e) => e.hex));
    scripts.push(quiet ? doc.events.filter((e) => e.recv === undefined || !frames.has(e.recv)) : doc.events);
    if (!quiet) events.push(...doc.driver.events);
  }
  return { scripts, events };
}

export class GattPeer implements Transport {
  readonly kind = 'packet';
  #script: GattEvent[] = [];
  #at = 0;
  #now = 0;
  #opened = 0;

  constructor(private readonly scripts: GattEvent[][]) {}

  open(): Promise<void> {
    const next = this.scripts[this.#opened];
    if (next === undefined) return Promise.reject(new TransportFailure('io', 'no further transcript', 'open'));
    this.#opened += 1;
    this.#script = next;
    this.#at = 0;
    this.#now = 0;
    return Promise.resolve();
  }

  send(frame: SendFrame): Promise<void> {
    const bytes = takeFrame(frame);
    let done = 0;
    while (done < bytes.length) {
      const part = this.#script[this.#at]?.send;
      if (part === undefined || hex(bytes.subarray(done, done + part.length / 2)) !== part) {
        return Promise.reject(new TransportFailure('io', 'not the recorded value', 'write'));
      }
      done += part.length / 2;
      this.#at += 1;
    }
    return Promise.resolve();
  }

  receive(deadline: number): Promise<Uint8Array> {
    const next = this.#script[this.#at];
    if (next?.disconnect === true) return Promise.reject(new TransportFailure('disconnected', 'gone', 'read'));
    if (next?.recv === undefined || (next.at ?? 0) > deadline) {
      this.#now = Math.max(this.#now, deadline);
      return Promise.reject(new TransportFailure('timeout', 'nothing arrived', 'read'));
    }
    this.#at += 1;
    this.#now = Math.max(this.#now, next.at ?? 0);
    return Promise.resolve(Uint8Array.from(next.recv.match(/../g) ?? [], (b) => parseInt(b, 16)));
  }

  now(): number {
    return this.#now;
  }

  apply(): Promise<void> {
    return Promise.resolve();
  }

  vendorRequests(): MappedRequest[] {
    return [];
  }

  vendor(): Promise<Uint8Array> {
    return Promise.reject(new TransportFailure('unsupported', 'no vendor requests on a fake', 'vendor'));
  }

  close(): Promise<void> {
    return Promise.resolve();
  }
}
