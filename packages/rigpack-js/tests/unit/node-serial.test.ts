import { describe, expect, it } from 'vitest';
import { issueFrame } from '../../src/radio/frame.js';
import { nodeSerial } from '../../src/radio/node-serial.js';
import { packetLink, streamLink } from '../support/radio.js';
import { FakeSerialPort } from '../support/ports.js';

const open = async (port: FakeSerialPort) => {
  const t = nodeSerial('placeholder-port', { SerialPort: port.constructorFor() });
  await t.open(streamLink, null);
  return t;
};

describe('the Node serial transport', () => {
  it('opens with the settings of the link and reports its clock in milliseconds', async () => {
    const port = new FakeSerialPort();
    const t = await open(port);
    expect(port.options).toMatchObject({
      path: 'placeholder-port', baudRate: 9600, dataBits: 8, stopBits: 2, parity: 'even', rtscts: false, xon: false, xoff: false, autoOpen: false,
    });
    expect(t.kind).toBe('stream');
    expect(Number.isInteger(t.now())).toBe(true);
    expect(t.vendorRequests({ kind: 'reset' })).toEqual([]);
    await expect(t.vendor(undefined as never)).rejects.toMatchObject({ reason: 'unsupported' });
  });

  it('sends a frame and drains', async () => {
    const port = new FakeSerialPort();
    const t = await open(port);
    await t.send(issueFrame(new Uint8Array([4, 5])));
    expect(port.written).toEqual([new Uint8Array([4, 5])]);
    port.failWrite = new Error('write failed');
    await expect(t.send(issueFrame(new Uint8Array([1])))).rejects.toMatchObject({ reason: 'io' });
  });

  it('sends a frame once: a second send writes nothing, also after a failed write', async () => {
    const port = new FakeSerialPort();
    const t = await open(port);
    const frame = issueFrame(new Uint8Array([4, 5]));
    await t.send(frame);
    await expect(t.send(frame)).rejects.toThrow(TypeError);
    await expect(t.send(frame)).rejects.toThrow(/already taken/);
    expect(port.written).toEqual([new Uint8Array([4, 5])]);
    port.failWrite = new Error('write failed');
    const failing = issueFrame(new Uint8Array([6]));
    await expect(t.send(failing)).rejects.toMatchObject({ reason: 'io' });
    await expect(t.send(failing)).rejects.toThrow(/already taken/);
  });

  it('applies a purge as an input flush and writes nothing', async () => {
    const port = new FakeSerialPort();
    const t = await open(port);
    port.emit([1, 2, 3]);
    await t.apply({ kind: 'purge' });
    expect(port.flushes).toBe(1);
    expect(port.written).toEqual([]);
    // what was buffered before the purge is gone: nothing arrives by the deadline
    await expect(t.receive(t.now() + 1)).rejects.toMatchObject({ reason: 'timeout' });
  });

  it('applies a rate change and the modem lines, and refuses what a port cannot do', async () => {
    const port = new FakeSerialPort();
    const t = await open(port);
    await t.apply({ kind: 'line', rate: 19200, dataBits: 8, parity: 'even', stopBits: 2 });
    await t.apply({ kind: 'modem', dtr: true, rts: false });
    await t.apply({ kind: 'timeout', ms: 5 });
    expect(port.updates).toEqual([19200]);
    expect(port.signals).toEqual([{ dtr: true, rts: false }]);
    await expect(t.apply({ kind: 'line', rate: 9600, dataBits: 7, parity: 'even', stopBits: 2 })).rejects.toMatchObject({ reason: 'unsupported' });
    await expect(t.apply({ kind: 'reset' })).rejects.toMatchObject({ reason: 'unsupported' });
    port.failUpdate = new Error('no');
    await expect(t.apply({ kind: 'line', rate: 4800, dataBits: 8, parity: 'even', stopBits: 2 })).rejects.toMatchObject({ reason: 'io' });
  });

  it('receives data, a split chunk together, and times out', async () => {
    const port = new FakeSerialPort();
    const t = await open(port);
    const first = t.receive(t.now() + 1000);
    port.emit([1, 2]);
    expect(await first).toEqual(new Uint8Array([1, 2]));
    port.emit([3]);
    port.emit([4, 5]);
    expect(await t.receive(t.now() + 1000)).toEqual(new Uint8Array([3, 4, 5]));
    await expect(t.receive(t.now() + 5)).rejects.toMatchObject({ reason: 'timeout' });
  });

  it('maps an error and a close to failures, after the bytes that came first', async () => {
    const port = new FakeSerialPort();
    const t = await open(port);
    port.emit([9]);
    port.listeners.error?.(new Error('line noise'));
    expect(await t.receive(t.now() + 5)).toEqual(new Uint8Array([9]));
    await expect(t.receive(t.now() + 5)).rejects.toMatchObject({ reason: 'io', message: expect.stringContaining('line noise') as string });
    const port2 = new FakeSerialPort();
    const t2 = await open(port2);
    port2.listeners.close?.();
    await expect(t2.receive(t2.now() + 5)).rejects.toMatchObject({ reason: 'disconnected' });
  });

  it('reopens (the old port is closed first) and closes', async () => {
    const port = new FakeSerialPort();
    const t = await open(port);
    await t.open(streamLink, null);
    expect(port.opened).toBe(2);
    expect(port.closed).toBe(1);
    await t.close();
    expect(port.closed).toBe(2);
    await expect(t.send(issueFrame(new Uint8Array(1)))).rejects.toMatchObject({ reason: 'disconnected' });
    await t.close();
  });

  it('turns a failed open into a transport failure and refuses a packet link', async () => {
    const port = new FakeSerialPort();
    port.failOpen = new Error('busy');
    const t = nodeSerial('placeholder-port', { SerialPort: port.constructorFor() });
    await expect(t.open(streamLink, null)).rejects.toMatchObject({ reason: 'io', operation: 'open' });
    await expect(t.open(packetLink, null)).rejects.toMatchObject({ reason: 'unsupported' });
  });

  it('names the optional peer serialport when the package is missing', async () => {
    const t = nodeSerial('placeholder-port');
    const e = await t.open(streamLink, null).catch((x: unknown) => x);
    expect(e).toMatchObject({ name: 'TransportFailure', reason: 'unsupported' });
    expect((e as Error).message).toContain('serialport');
    expect((e as Error).message).toContain('optional peer');
  });

  it('asks for hardware or software flow control from the link', async () => {
    const port = new FakeSerialPort();
    const t = nodeSerial('placeholder-port', { SerialPort: port.constructorFor() });
    await t.open({ kind: 'stream', serial: { ...streamLink.serial, flowControl: 'hardware' } }, null);
    expect(port.options).toMatchObject({ rtscts: true, xon: false });
    await t.open({ kind: 'stream', serial: { ...streamLink.serial, flowControl: 'software' } }, null);
    expect(port.options).toMatchObject({ rtscts: false, xon: true, xoff: true });
  });
});
