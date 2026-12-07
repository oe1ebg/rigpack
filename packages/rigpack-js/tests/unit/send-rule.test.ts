// REQ-8: a transport can send only what the pump took from a send step, at the type level and at run time.
import { describe, expect, it } from 'vitest';
import * as pkg from '../../src/index.js';
import { SendFrame, VendorCall, issueFrame, issueVendor, takeFrame, takeVendor } from '../../src/radio/frame.js';
import { nodeSerial } from '../../src/radio/node-serial.js';
import type { Transport } from '../../src/radio/transport.js';
import { webBluetooth } from '../../src/radio/webbluetooth.js';
import { webSerial } from '../../src/radio/webserial.js';
import { webUsb } from '../../src/radio/webusb.js';
import { streamLink } from '../support/radio.js';
import { FakeSerialPort } from '../support/ports.js';

declare const transport: Transport;

// The type tests: these lines must not compile, and @ts-expect-error fails the typecheck when they do.
export function typeTests(): void {
  // @ts-expect-error a Uint8Array is not a frame
  void transport.send(new Uint8Array(1));
  // @ts-expect-error a structurally forged object is not a frame
  void transport.send({ bytes: new Uint8Array(1) });
  // @ts-expect-error an array of numbers is not a frame
  void transport.send([1, 2, 3]);
  // @ts-expect-error a frame cannot be made without the token that does not leave the module
  void new SendFrame(Symbol('forged'), new Uint8Array(1));
  // @ts-expect-error nor a vendor call
  void new VendorCall(Symbol('forged'), { direction: 'in', request: 1, value: 0, index: 0 });
  // @ts-expect-error a vendor call is not a frame
  void transport.send(issueVendor({ direction: 'in', request: 1, value: 0, index: 0 }));
  // @ts-expect-error a frame is not a vendor call
  void transport.vendor(issueFrame(new Uint8Array(1)));
}

describe('the send rule at run time', () => {
  it('refuses a forged object and a cast value before any byte reaches the port', async () => {
    const port = new FakeSerialPort();
    const t = nodeSerial('placeholder-port', { SerialPort: port.constructorFor() });
    await t.open(streamLink, null);
    const forged = { bytes: new Uint8Array([1]) } as unknown as SendFrame;
    await expect(t.send(forged)).rejects.toThrow(/not a frame of the pump/);
    await expect(t.send(new Uint8Array([1]) as unknown as SendFrame)).rejects.toThrow();
    const other = Object.create(SendFrame.prototype) as SendFrame;
    await expect(t.send(other)).rejects.toThrow(/not a frame of the pump/);
    expect(port.written).toEqual([]);
    await t.send(issueFrame(new Uint8Array([1, 2])));
    expect(port.written).toEqual([new Uint8Array([1, 2])]);
  });

  it('gives the bytes of a frame to one take only', () => {
    const frame = issueFrame(new Uint8Array([1, 2]));
    expect(takeFrame(frame)).toEqual(new Uint8Array([1, 2]));
    expect(() => takeFrame(frame)).toThrow(TypeError);
    expect(() => takeFrame(frame)).toThrow(/already taken/);
  });

  it('gives the request of a vendor call to one take only, and refuses forged and cast values', () => {
    const request = { direction: 'in', request: 1, value: 0, index: 0, length: 1 } as const;
    const call = issueVendor(request);
    // a cast to the other kind is refused and uses nothing up
    expect(() => takeFrame(call as unknown as SendFrame)).toThrow(/not a frame of the pump/);
    expect(takeVendor(call)).toEqual(request);
    expect(() => takeVendor(call)).toThrow(TypeError);
    expect(() => takeVendor(call)).toThrow(/already taken/);
    for (const other of [{ ...request }, new Uint8Array(1), Object.create(VendorCall.prototype) as object]) {
      expect(() => takeVendor(other as unknown as VendorCall)).toThrow(/not a vendor call of the pump/);
    }
  });

  it('refuses a frame from a call of the vendor kind and the constructors without the token', () => {
    expect(() => new (SendFrame as unknown as new (t: symbol, b: Uint8Array) => SendFrame)(Symbol('x'), new Uint8Array(1))).toThrow(TypeError);
    expect(() => new (VendorCall as unknown as new (t: symbol, r: object) => VendorCall)(Symbol('x'), {})).toThrow(TypeError);
  });
});

describe('what the package exports', () => {
  const sendLike = /^(send|write|transmit|sendBytes|writeBytes)/i;

  it('has no exported function that makes a frame, and exports the frame types only as types', () => {
    const names = Object.keys(pkg).sort();
    expect(names).not.toContain('SendFrame');
    expect(names).not.toContain('VendorCall');
    expect(names).not.toContain('issueFrame');
    expect(names).not.toContain('pump');
    // exactly one send/write/live/capture-like export: `write`, which takes an options object with an image
    expect(names.filter((n) => /^(write|send|transmit|live|capture)/i.test(n))).toEqual(['write']);
    expect(typeof pkg.write).toBe('function');
    expect(pkg.write.length).toBe(1);
  });

  it('has no send-like method with a byte parameter on any transport, except the nominal send', () => {
    const transports = [
      nodeSerial('placeholder-port'),
      webSerial({ readable: null, writable: null, open: () => Promise.resolve(), close: () => Promise.resolve() }),
      webUsb({} as never),
      webBluetooth({} as never),
    ];
    for (const t of transports) {
      const proto = Object.getPrototypeOf(t) as object;
      const methods = Object.getOwnPropertyNames(proto).filter((n) => n !== 'constructor');
      const sendish = methods.filter((n) => sendLike.test(n));
      // `send` takes one argument (the nominal frame) and no byte-array method exists beside it
      expect(sendish).toEqual(['send']);
      expect((proto as { send: (...a: unknown[]) => unknown }).send.length).toBe(1);
      expect(methods).not.toContain('write');
    }
  });
});
