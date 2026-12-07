import { afterEach, describe, expect, it, vi } from 'vitest';
import { issueFrame } from '../../src/radio/frame.js';
import { requestPort, webSerial } from '../../src/radio/webserial.js';
import { packetLink, streamLink } from '../support/radio.js';
import { webUsb } from '../../src/radio/webusb.js';
import { FakeUsbDevice, FakeWebSerialPort } from '../support/ports.js';

afterEach(() => {
  vi.unstubAllGlobals();
});

describe('the purge control', () => {
  it('is accepted by a WebSerial port without a write, and refused as unsupported by a WebUSB device', async () => {
    const port = new FakeWebSerialPort();
    const t = webSerial(port);
    await t.open(streamLink, null);
    await t.apply({ kind: 'purge' });
    expect(port.written).toEqual([]);
    await t.close();
    const device = new FakeUsbDevice();
    const usb = webUsb(device);
    await usb.open(packetLink, 32);
    await expect(usb.apply({ kind: 'purge' })).rejects.toMatchObject({ reason: 'unsupported' });
    expect(device.out).toEqual([]);
  });
});

describe('the WebSerial transport', () => {
  it('opens with the settings of the link and sends a frame', async () => {
    const port = new FakeWebSerialPort();
    const t = webSerial(port);
    await t.open(streamLink, null);
    expect(port.opens[0]).toMatchObject({ baudRate: 9600, dataBits: 8, stopBits: 2, parity: 'even', flowControl: 'none' });
    await t.send(issueFrame(new Uint8Array([1, 2])));
    expect(port.written).toEqual([new Uint8Array([1, 2])]);
    expect(t.kind).toBe('stream');
    expect(t.vendorRequests({ kind: 'reset' })).toEqual([]);
    await expect(t.vendor(undefined as never)).rejects.toMatchObject({ reason: 'unsupported' });
    await t.apply({ kind: 'timeout', ms: 1 });
    await t.close();
  });

  it('sends a frame once: a second send writes nothing', async () => {
    const port = new FakeWebSerialPort();
    const t = webSerial(port);
    await t.open(streamLink, null);
    const frame = issueFrame(new Uint8Array([1, 2]));
    await t.send(frame);
    await expect(t.send(frame)).rejects.toThrow(TypeError);
    await expect(t.send(frame)).rejects.toThrow(/already taken/);
    expect(port.written).toEqual([new Uint8Array([1, 2])]);
    await t.close();
  });

  it('refuses software flow control as a transport failure at open, and a packet link', async () => {
    const t = webSerial(new FakeWebSerialPort());
    const soft = { kind: 'stream', serial: { ...streamLink.serial, flowControl: 'software' } } as const;
    await expect(t.open(soft, null)).rejects.toMatchObject({ reason: 'unsupported', message: expect.stringContaining('software flow control') as string });
    await expect(t.open(packetLink, null)).rejects.toMatchObject({ reason: 'unsupported' });
    const hard = { kind: 'stream', serial: { ...streamLink.serial, flowControl: 'hardware' } } as const;
    const port = new FakeWebSerialPort();
    await webSerial(port).open(hard, null);
    expect(port.opens[0]).toMatchObject({ flowControl: 'hardware' });
  });

  it('changes the rate by closing and reopening the port', async () => {
    const port = new FakeWebSerialPort();
    const t = webSerial(port);
    await t.open(streamLink, null);
    await t.apply({ kind: 'line', rate: 19200, dataBits: 8, parity: 'even', stopBits: 2 });
    expect(port.closes).toBe(1);
    expect(port.opens.map((o) => o.baudRate)).toEqual([9600, 19200]);
    await t.send(issueFrame(new Uint8Array([3])));
    expect(port.written).toEqual([new Uint8Array([3])]);
  });

  it('keeps one read pending across a timeout so no bytes are lost', async () => {
    const port = new FakeWebSerialPort();
    const t = webSerial(port);
    await t.open(streamLink, null);
    await expect(t.receive(t.now() + 5)).rejects.toMatchObject({ reason: 'timeout' });
    port.emit([7, 8]);
    expect(await t.receive(t.now() + 1000)).toEqual(new Uint8Array([7, 8]));
  });

  it('maps a gone port and a failed open to failures', async () => {
    const port = new FakeWebSerialPort();
    const t = webSerial(port);
    await t.open(streamLink, null);
    port.end();
    await expect(t.receive(t.now() + 1000)).rejects.toMatchObject({ reason: 'disconnected' });
    await t.close();
    await expect(t.receive(1)).rejects.toMatchObject({ reason: 'disconnected' });
    await expect(t.send(issueFrame(new Uint8Array(1)))).rejects.toMatchObject({ reason: 'disconnected' });
    const bad = new FakeWebSerialPort();
    bad.failOpen = new Error('denied');
    await expect(webSerial(bad).open(streamLink, null)).rejects.toMatchObject({ reason: 'io', operation: 'open' });
    const none = new FakeWebSerialPort();
    none.noStreams = true;
    await expect(webSerial(none).open(streamLink, null)).rejects.toMatchObject({ reason: 'io' });
  });

  it('sets the modem lines and refuses what it cannot do', async () => {
    const port = new FakeWebSerialPort();
    port.setSignals = (s) => {
      port.signals.push(s);
      return Promise.resolve();
    };
    const t = webSerial(port);
    await t.open(streamLink, null);
    await t.apply({ kind: 'modem', dtr: true, rts: true });
    expect(port.signals).toEqual([{ dataTerminalReady: true, requestToSend: true }]);
    await expect(t.apply({ kind: 'reset' })).rejects.toMatchObject({ reason: 'unsupported' });
    const plain = new FakeWebSerialPort();
    delete plain.setSignals;
    const p = webSerial(plain);
    await p.open(streamLink, null);
    await expect(p.apply({ kind: 'modem', dtr: true, rts: true })).rejects.toMatchObject({ reason: 'unsupported' });
    port.setSignals = () => Promise.reject(new Error('lines'));
    await expect(t.apply({ kind: 'modem', dtr: false, rts: false })).rejects.toMatchObject({ reason: 'io' });
    const never = webSerial(new FakeWebSerialPort());
    await expect(never.apply({ kind: 'line', rate: 1, dataBits: 8, parity: 'none', stopBits: 1 })).rejects.toMatchObject({ reason: 'disconnected' });
  });

  it('gives a transport error when the browser has no navigator.serial, and asks for a port otherwise', async () => {
    vi.stubGlobal('navigator', {});
    await expect(requestPort()).rejects.toMatchObject({ name: 'TransportFailure', message: expect.stringContaining('navigator.serial') as string });
    const asked: unknown[] = [];
    const port = new FakeWebSerialPort();
    vi.stubGlobal('navigator', {
      serial: {
        requestPort: (o: unknown) => {
          asked.push(o);
          return Promise.resolve(port);
        },
      },
    });
    expect(await requestPort([{ usbVendorId: 1 }])).toBe(port);
    expect(asked).toEqual([{ filters: [{ usbVendorId: 1 }] }]);
  });
});
