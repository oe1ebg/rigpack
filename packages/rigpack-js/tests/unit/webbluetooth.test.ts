// The Web Bluetooth transport over a data-free fake device (ADR 0037, ADR 0038).
import { afterEach, describe, expect, it, vi } from 'vitest';
import { issueFrame, issueVendor } from '../../src/radio/frame.js';
import type { SendFrame } from '../../src/radio/frame.js';
import { radioApi } from '../../src/radio/api.js';
import type { RadioModule } from '../../src/radio/api.js';
import { pump } from '../../src/radio/pump.js';
import type { BleLink, Control, RadioLink } from '../../src/radio/transport.js';
import { bluetoothFilters, requestBluetoothDeviceFor, webBluetooth } from '../../src/radio/webbluetooth.js';
import type { WebBluetoothOptions } from '../../src/radio/webbluetooth.js';
import { FakeBluetoothDevice, fakeBluetooth } from '../support/bluetooth.js';
import { MemoryTarget, ScriptedSession, okEnd, packetLink, streamLink } from '../support/radio.js';

const ble: BleLink = {
  service: '0000AAAA-0000-1000-8000-00805F9B34FB',
  writeCharacteristic: '0000aaab-0000-1000-8000-00805f9b34fb',
  replyCharacteristic: '0000aaac-0000-1000-8000-00805f9b34fb',
  writeKind: 'withoutResponse',
  replyKind: 'notify',
  minMtu: 23,
};
const service = ble.service.toLowerCase();
const link: RadioLink = { ...packetLink, ble };

async function opened(options?: WebBluetoothOptions, declared: BleLink = ble) {
  const device = new FakeBluetoothDevice(declared);
  const t = webBluetooth(device, options);
  await t.open({ ...packetLink, ble: declared }, null);
  return { device, t };
}

const bytes = (n: number): Uint8Array => Uint8Array.from({ length: n }, (_, i) => i % 251);

afterEach(() => {
  vi.unstubAllGlobals();
});

describe('open', () => {
  it('connects, finds the declared layout and starts notifications', async () => {
    const { device, t } = await opened();
    expect(t.kind).toBe('packet');
    expect(device.calls).toEqual(['connect']);
    expect(device.reply.started).toBe(1);
    expect(t.now()).toBeGreaterThanOrEqual(0);
  });

  it('names what is missing and writes nothing', async () => {
    const cases: [(d: FakeBluetoothDevice) => void, string][] = [
      [(d) => d.services.clear(), service],
      [(d) => d.services.get(service)?.delete(ble.writeCharacteristic), ble.writeCharacteristic],
      [(d) => d.services.get(service)?.delete(ble.replyCharacteristic), ble.replyCharacteristic],
      [(d) => (d.write.properties = { write: true }), 'writeWithoutResponse'],
      [(d) => (d.reply.properties = { indicate: true }), 'notify'],
    ];
    for (const [change, named] of cases) {
      const device = new FakeBluetoothDevice(ble);
      change(device);
      await expect(webBluetooth(device).open(link, null)).rejects.toMatchObject({
        name: 'TransportFailure',
        reason: 'unsupported',
        message: expect.stringContaining(named) as string,
      });
      expect(device.write.writes).toEqual([]);
      expect(device.calls).toEqual(['connect', 'disconnect']);
    }
  });

  it('refuses an MTU outside the declared minimum and 517, with both numbers', async () => {
    for (const [mtu, other] of [[22, 23], [518, 517]] as const) {
      const device = new FakeBluetoothDevice(ble);
      const e = await webBluetooth(device, { mtu }).open(link, null).catch((x: unknown) => x);
      expect(e).toMatchObject({ reason: 'unsupported' });
      expect(String((e as Error).message)).toContain(String(mtu));
      expect(String((e as Error).message)).toContain(String(other));
      expect(device.calls).toEqual([]);
    }
    await expect(opened({ mtu: 517 })).resolves.toBeDefined();
  });

  it('refuses a stream link, a link without ble and a device without GATT', async () => {
    const t = webBluetooth(new FakeBluetoothDevice(ble));
    await expect(t.open(streamLink, null)).rejects.toMatchObject({ reason: 'unsupported' });
    await expect(t.open(packetLink, null)).rejects.toMatchObject({ reason: 'unsupported' });
    const none = { addEventListener: () => {}, removeEventListener: () => {} };
    await expect(webBluetooth(none).open(link, null)).rejects.toMatchObject({ reason: 'unsupported' });
  });

  it('reports a device that is gone and a connect that fails', async () => {
    const device = new FakeBluetoothDevice(ble);
    device.failConnect = Object.assign(new Error('out of range'), { name: 'NetworkError' });
    await expect(webBluetooth(device).open(link, null)).rejects.toMatchObject({ reason: 'disconnected' });
    device.failConnect = new Error('odd');
    await expect(webBluetooth(device).open(link, null)).rejects.toMatchObject({ reason: 'io', operation: 'open' });
  });

  it('disconnects once and connects again when opened again', async () => {
    const { device, t } = await opened();
    await t.open(link, null);
    expect(device.calls).toEqual(['connect', 'disconnect', 'connect']);
    expect(device.reply.listeners.size).toBe(1);
    expect(device.listeners.size).toBe(1);
  });
});

describe('send', () => {
  it('writes slices of the MTU minus 3 that join to the frame', async () => {
    const { device, t } = await opened();
    await t.send(issueFrame(bytes(50)));
    expect(device.write.writes.map((w) => w.data.length)).toEqual([20, 20, 10]);
    expect(device.write.writes.flatMap((w) => [...w.data])).toEqual([...bytes(50)]);
    expect(device.write.writes.every((w) => w.method === 'withoutResponse')).toBe(true);
    expect(device.reply.writes).toEqual([]);
  });

  it('writes one value of up to 514 bytes with an MTU of 517, with response when declared', async () => {
    const { device, t } = await opened({ mtu: 517 }, { ...ble, writeKind: 'withResponse', replyKind: 'indicate' });
    await t.send(issueFrame(bytes(514)));
    expect(device.write.writes.map((w) => [w.method, w.data.length])).toEqual([['withResponse', 514]]);
  });

  it('refuses everything but a fresh frame of the pump', async () => {
    const { device, t } = await opened();
    await expect(t.send(new Uint8Array(1) as unknown as SendFrame)).rejects.toThrow(/not a frame of the pump/);
    await expect(t.send({ bytes: new Uint8Array(1) } as unknown as SendFrame)).rejects.toThrow(/not a frame of the pump/);
    expect(device.write.writes).toEqual([]);
    const frame = issueFrame(bytes(1));
    await t.send(frame);
    await expect(t.send(frame)).rejects.toThrow(TypeError);
    await expect(t.send(frame)).rejects.toThrow(/already taken/);
    expect(device.write.writes).toHaveLength(1);
  });

  it('writes the slices of one frame only when it is sent twice', async () => {
    const { device, t } = await opened();
    const frame = issueFrame(bytes(50));
    await t.send(frame);
    await expect(t.send(frame)).rejects.toThrow(/already taken/);
    expect(device.write.writes.map((w) => w.data.length)).toEqual([20, 20, 10]);
  });

  it('maps a failed write', async () => {
    const { device, t } = await opened();
    device.write.failWrite = new Error('odd');
    await expect(t.send(issueFrame(bytes(1)))).rejects.toMatchObject({ reason: 'io', operation: 'write' });
    device.write.failWrite = new Error('GATT Server is disconnected');
    await expect(t.send(issueFrame(bytes(1)))).rejects.toMatchObject({ reason: 'disconnected' });
  });
});

describe('receive', () => {
  it('returns one value per call in order, as copies', async () => {
    const { device, t } = await opened();
    device.reply.notify([1]);
    device.reply.notify([2, 2]);
    expect([...(await t.receive(t.now() + 1000))]).toEqual([1]);
    expect([...(await t.receive(t.now() + 1000))]).toEqual([2, 2]);
    const waiting = t.receive(t.now() + 1000);
    device.reply.notify([3]);
    expect([...(await waiting)]).toEqual([3]);
  });

  it('times out and keeps the next value', async () => {
    const { device, t } = await opened();
    await expect(t.receive(t.now() + 5)).rejects.toMatchObject({ reason: 'timeout' });
    device.reply.notify([4]);
    expect([...(await t.receive(t.now() + 5))]).toEqual([4]);
  });

  it('fails as disconnected after the device is lost, also while waiting', async () => {
    const { device, t } = await opened();
    const waiting = t.receive(t.now() + 1000);
    device.drop();
    await expect(waiting).rejects.toMatchObject({ reason: 'disconnected' });
    await expect(t.receive(t.now())).rejects.toMatchObject({ reason: 'disconnected' });
    await expect(t.send(issueFrame(bytes(1)))).rejects.toMatchObject({ reason: 'disconnected' });
    expect(device.write.writes).toEqual([]);
  });

  it('turns a lost device into a disconnected event of the pump', async () => {
    const device = new FakeBluetoothDevice(ble);
    device.write.onWrite = () => device.drop();
    const session = new ScriptedSession([
      { kind: 'open', receive: 64 },
      { kind: 'send', bytes: bytes(1), notBefore: 0 },
      { kind: 'receive', deadline: 1000 },
      okEnd(),
    ] as never);
    await pump(session, webBluetooth(device), { link, backup: new MemoryTarget() });
    expect(session.events.at(-1)).toEqual({ kind: 'disconnected' });
  });
});

describe('controls and close', () => {
  it('keeps a timeout, purges the queue and refuses the rest by name', async () => {
    const { device, t } = await opened();
    await t.apply({ kind: 'timeout', ms: 1 });
    device.reply.notify([1]);
    await t.apply({ kind: 'purge' });
    await expect(t.receive(t.now())).rejects.toMatchObject({ reason: 'timeout' });
    const refused: Control[] = [
      { kind: 'line', rate: 1, dataBits: 8, parity: 'none', stopBits: 1 },
      { kind: 'modem', dtr: true, rts: true },
      { kind: 'reset' },
    ];
    for (const control of refused) {
      await expect(t.apply(control)).rejects.toMatchObject({
        reason: 'unsupported',
        message: expect.stringContaining(control.kind) as string,
      });
    }
    expect(t.vendorRequests({ kind: 'reset' })).toEqual([]);
    const call = issueVendor({ direction: 'in', request: 1, value: 0, index: 0 });
    await expect(t.vendor(call)).rejects.toMatchObject({ reason: 'unsupported' });
  });

  it('stops notifications and disconnects once', async () => {
    const { device, t } = await opened();
    await t.close();
    await t.close();
    expect(device.reply.stopped).toBe(1);
    expect(device.calls).toEqual(['connect', 'disconnect']);
    expect(device.listeners.size + device.reply.listeners.size).toBe(0);
    await expect(t.send(issueFrame(bytes(1)))).rejects.toMatchObject({ reason: 'disconnected' });
  });

  it('never throws on close, also when the device is gone', async () => {
    const lost = await opened();
    lost.device.drop();
    await expect(lost.t.close()).resolves.toBeUndefined();
    const { device, t } = await opened();
    device.reply.stopNotifications = () => Promise.reject(new Error('gone'));
    device.gatt.disconnect = () => {
      throw new Error('gone');
    };
    await expect(t.close()).resolves.toBeUndefined();
  });
});

describe('the device request', () => {
  const module = (radioLink: RadioLink): RadioModule =>
    ({ radios: () => ({ radios: [{ id: 'radio-a', name: 'a', models: [], link: radioLink }] }) }) as unknown as RadioModule;

  it('asks for the declared service and nothing else', async () => {
    const device = new FakeBluetoothDevice(ble);
    const bluetooth = fakeBluetooth(device);
    vi.stubGlobal('navigator', { bluetooth });
    expect(await radioApi(module(link)).requestBluetoothDevice('radio-a')).toBe(device);
    expect(bluetooth.requests).toEqual([{ filters: [{ services: [service] }] }]);
    expect(bluetoothFilters(link)).toEqual([{ services: [service] }]);
    await expect(radioApi(module(link)).requestBluetoothDevice('nope')).rejects.toMatchObject({ kind: 'request' });
  });

  it('refuses without navigator.bluetooth or a Bluetooth link, before any browser call', async () => {
    vi.stubGlobal('navigator', {});
    await expect(requestBluetoothDeviceFor(link)).rejects.toMatchObject({
      reason: 'unsupported',
      message: expect.stringContaining('navigator.bluetooth') as string,
    });
    const bluetooth = fakeBluetooth(new FakeBluetoothDevice(ble));
    vi.stubGlobal('navigator', { bluetooth });
    for (const without of [streamLink, packetLink]) {
      await expect(requestBluetoothDeviceFor(without)).rejects.toMatchObject({
        reason: 'unsupported',
        message: expect.stringContaining('no Bluetooth link') as string,
      });
    }
    expect(bluetooth.requests).toEqual([]);
  });
});

describe('a link without usb', () => {
  it('opens on the declared layout, with the receive size the pump hands over from the open step', async () => {
    const device = new FakeBluetoothDevice(ble);
    const t = webBluetooth(device);
    const open = vi.spyOn(t, 'open');
    const only: RadioLink = { kind: 'packet', ble };
    const session = new ScriptedSession([{ kind: 'open', receive: 514 }, okEnd()] as never);
    await pump(session, t, { link: only, backup: new MemoryTarget() });
    expect(open).toHaveBeenCalledWith(only, 514);
    expect(device.calls[0]).toBe('connect');
    expect(device.reply.started).toBe(1);
  });
});
