import { afterEach, describe, expect, it, vi } from 'vitest';
import { issueFrame, issueVendor } from '../../src/radio/frame.js';
import { requestUsbDeviceFor, usbFilters, webUsb } from '../../src/radio/webusb.js';
import { packetLink, streamLink } from '../support/radio.js';
import { FakeUsbDevice, view } from '../support/ports.js';

afterEach(() => {
  vi.unstubAllGlobals();
});

const opened = async (d = new FakeUsbDevice()) => {
  const t = webUsb(d);
  await t.open(packetLink, 32);
  return { d, t };
};

describe('the WebUSB transport', () => {
  it('selects the configuration and claims the interface of the settings', async () => {
    const { d, t } = await opened();
    expect(d.calls).toEqual(['open', 'configuration:1', 'claim:1']);
    expect(t.kind).toBe('packet');
    expect(t.vendorRequests({ kind: 'reset' })).toEqual([]);
    expect(Number.isInteger(t.now())).toBe(true);
    // a device that has a configuration keeps it
    const configured = new FakeUsbDevice();
    configured.configuration = { configurationValue: 2 };
    await webUsb(configured).open(packetLink, null);
    expect(configured.calls).toEqual(['open', 'claim:1']);
  });

  it('does an out transfer on the out endpoint and an in transfer with the receive size', async () => {
    const { d, t } = await opened();
    await t.send(issueFrame(new Uint8Array([1, 2, 3])));
    expect(d.out).toEqual([{ endpoint: 2, data: new Uint8Array([1, 2, 3]) }]);
    d.inQueue.push({ status: 'ok', data: view([9, 9]) });
    expect(await t.receive(t.now() + 1000)).toEqual(new Uint8Array([9, 9]));
    expect(d.inRequests).toEqual([{ endpoint: 3, length: 32 }]);
    // without a receive size from the open step the buffer of the settings is used
    const e = new FakeUsbDevice();
    const u = webUsb(e);
    await u.open(packetLink, null);
    e.inQueue.push({ status: 'ok' });
    expect(await u.receive(u.now() + 1000)).toEqual(new Uint8Array(0));
    expect(e.inRequests[0]?.length).toBe(64);
  });

  it('sends a frame once and does a vendor call once', async () => {
    const { d, t } = await opened();
    const frame = issueFrame(new Uint8Array([1, 2, 3]));
    await t.send(frame);
    await expect(t.send(frame)).rejects.toThrow(TypeError);
    await expect(t.send(frame)).rejects.toThrow(/already taken/);
    expect(d.out).toEqual([{ endpoint: 2, data: new Uint8Array([1, 2, 3]) }]);
    const call = issueVendor({ direction: 'out', request: 49, value: 96, index: 1, data: new Uint8Array([1]) });
    await t.vendor(call);
    await expect(t.vendor(call)).rejects.toThrow(TypeError);
    await expect(t.vendor(call)).rejects.toThrow(/already taken/);
    expect(d.controls).toHaveLength(1);
  });

  it('keeps a frame used up when the link is closed', async () => {
    const { d, t } = await opened();
    await t.close();
    const frame = issueFrame(new Uint8Array([1]));
    await expect(t.send(frame)).rejects.toMatchObject({ reason: 'disconnected' });
    await expect(t.send(frame)).rejects.toThrow(/already taken/);
    expect(d.out).toEqual([]);
  });

  it('sends a zero-length packet when the settings ask for it', async () => {
    const d = new FakeUsbDevice();
    const t = webUsb(d);
    if (packetLink.kind !== 'packet') throw new Error('unreachable');
    await t.open({ kind: 'packet', usb: { ...packetLink.usb!, zeroLengthPackets: true, resetOnStart: true } }, null);
    await t.send(issueFrame(new Uint8Array([1])));
    expect(d.out.map((o) => o.data.length)).toEqual([1, 0]);
    expect(d.calls).toContain('reset');
  });

  it('keeps the transfer pending across a timeout', async () => {
    const { d, t } = await opened();
    await expect(t.receive(t.now() + 5)).rejects.toMatchObject({ reason: 'timeout' });
    d.arrive([4, 5]);
    expect(await t.receive(t.now() + 1000)).toEqual(new Uint8Array([4, 5]));
    expect(d.inRequests).toHaveLength(1);
  });

  it('maps a stall and a disconnect to failures', async () => {
    const { d, t } = await opened();
    d.inQueue.push({ status: 'stall' });
    await expect(t.receive(t.now() + 1000)).rejects.toMatchObject({ reason: 'io', message: expect.stringContaining('stall') as string });
    d.outStatus = 'stall';
    await expect(t.send(issueFrame(new Uint8Array(1)))).rejects.toMatchObject({ reason: 'io' });
    d.outStatus = 'ok';
    const gone = Object.assign(new Error('the device was disconnected'), { name: 'NotFoundError' });
    d.failOut = gone;
    await expect(t.send(issueFrame(new Uint8Array(1)))).rejects.toMatchObject({ reason: 'disconnected' });
    d.inQueue.push(gone);
    await expect(t.receive(t.now() + 1000)).rejects.toMatchObject({ reason: 'disconnected' });
    d.failOut = new Error('bus error');
    await expect(t.send(issueFrame(new Uint8Array(1)))).rejects.toMatchObject({ reason: 'io' });
  });

  it('does a control transfer only for a vendor call, and applies reset', async () => {
    const { d, t } = await opened();
    await t.vendor(issueVendor({ direction: 'out', request: 49, value: 96, index: 1, data: new Uint8Array([1]) }));
    expect(await t.vendor(issueVendor({ direction: 'in', request: 50, value: 0, index: 0, length: 2 }))).toEqual(new Uint8Array([7, 7]));
    await t.vendor(issueVendor({ direction: 'out', request: 51, value: 0, index: 0 }));
    expect(d.controls).toEqual([
      { request: 49, value: 96, index: 1, data: new Uint8Array([1]) },
      { request: 50, value: 0, index: 0, length: 2 },
      { request: 51, value: 0, index: 0, data: new Uint8Array(0) },
    ]);
    d.controlStatus = 'stall';
    await expect(t.vendor(issueVendor({ direction: 'out', request: 1, value: 0, index: 0 }))).rejects.toMatchObject({ reason: 'io' });
    await expect(t.vendor(issueVendor({ direction: 'in', request: 1, value: 0, index: 0, length: 1 }))).rejects.toMatchObject({ reason: 'io' });
    await t.apply({ kind: 'reset' });
    await t.apply({ kind: 'timeout', ms: 1 });
    expect(d.calls).toContain('reset');
    await expect(t.apply({ kind: 'modem', dtr: true, rts: true })).rejects.toMatchObject({ reason: 'unsupported' });
    d.failReset = new Error('reset failed');
    await expect(t.apply({ kind: 'reset' })).rejects.toMatchObject({ reason: 'io' });
  });

  it('opens the same device again on a reopen step, and closes', async () => {
    const { d, t } = await opened();
    await t.open(packetLink, 16);
    expect(d.calls.filter((c) => c === 'claim:1')).toHaveLength(2);
    expect(d.calls).toContain('release:1');
    await t.close();
    expect(d.calls.at(-1)).toBe('close');
    await expect(t.send(issueFrame(new Uint8Array(1)))).rejects.toMatchObject({ reason: 'disconnected' });
    await t.close();
  });

  it('turns a failed open into a failure and refuses a stream link', async () => {
    const d = new FakeUsbDevice();
    d.failOpen = new Error('access denied');
    await expect(webUsb(d).open(packetLink, null)).rejects.toMatchObject({ reason: 'io', operation: 'open' });
    await expect(webUsb(new FakeUsbDevice()).open(streamLink, null)).rejects.toMatchObject({ reason: 'unsupported' });
  });

  const named = (name: string): Error => Object.assign(new Error(`rejected: ${name}`), { name });

  /** No frame, control transfer, IN transfer or reset reached the device. */
  const untouched = (d: FakeUsbDevice): void => {
    expect(d.out).toEqual([]);
    expect(d.controls).toEqual([]);
    expect(d.inRequests).toEqual([]);
    expect(d.calls).not.toContain('reset');
  };

  const refusedClaim = (name: string): FakeUsbDevice => {
    const d = new FakeUsbDevice();
    d.claimInterface = (n) => {
      d.calls.push(`claim:${String(n)}`);
      return Promise.reject(named(name));
    };
    return d;
  };

  /** A link that asks for a reset, so that a reset after a refusal would show. */
  const resetting = (): typeof packetLink => {
    if (packetLink.kind !== 'packet') throw new Error('unreachable');
    return { kind: 'packet', usb: { ...packetLink.usb!, resetOnStart: true } };
  };

  const startsWith = (prefix: string): string => expect.stringMatching(new RegExp(`^${prefix}: .*`)) as string;

  it('names a claim that the browser blocks for its interface class usb-interface-blocked', async () => {
    const d = refusedClaim('SecurityError');
    const e = await webUsb(d).open(resetting(), null).catch((x: unknown) => x);
    expect(e).toMatchObject({ reason: 'unsupported', operation: 'open', message: startsWith('usb-interface-blocked') });
    expect((e as Error).message).toContain('interface 1');
    expect((e as Error).message).toContain('native shell');
    untouched(d);
  });

  it('names a denied device open usb-permission-denied and claims nothing', async () => {
    const d = new FakeUsbDevice();
    d.failOpen = named('SecurityError');
    const e = await webUsb(d).open(resetting(), null).catch((x: unknown) => x);
    expect(e).toMatchObject({ reason: 'io', operation: 'open', message: startsWith('usb-permission-denied') });
    expect(d.calls).toEqual(['open']);
    untouched(d);
  });

  it('names a claim the operating system refuses usb-claim-refused, not disconnected', async () => {
    const d = refusedClaim('NetworkError');
    const e = await webUsb(d).open(resetting(), null).catch((x: unknown) => x);
    expect(e).toMatchObject({ reason: 'io', operation: 'open', message: startsWith('usb-claim-refused') });
    expect((e as Error).message).toContain('interface 1');
    untouched(d);
  });

  it('keeps a claim that finds no device as disconnected', async () => {
    const d = refusedClaim('NotFoundError');
    await expect(webUsb(d).open(resetting(), null)).rejects.toMatchObject({ reason: 'disconnected', operation: 'open' });
    untouched(d);
  });

  it('names a reopen of a device that is gone usb-device-replaced, and a first open disconnected', async () => {
    const { d, t } = await opened();
    await t.close();
    d.failOpen = named('NotFoundError');
    await expect(t.open(packetLink, null)).rejects.toMatchObject({ reason: 'io', operation: 'open', message: startsWith('usb-device-replaced') });
    // and again on the next attempt of a bounded reconnect
    await expect(t.open(packetLink, null)).rejects.toMatchObject({ message: startsWith('usb-device-replaced') });
    const first = new FakeUsbDevice();
    first.failOpen = named('NotFoundError');
    await expect(webUsb(first).open(packetLink, null)).rejects.toMatchObject({ reason: 'disconnected', operation: 'open' });
  });

  it('keeps the failures of the configuration and the reset of an open', async () => {
    const d = new FakeUsbDevice();
    d.selectConfiguration = () => Promise.reject(new Error('no configuration'));
    await expect(webUsb(d).open(packetLink, null)).rejects.toMatchObject({ reason: 'io', operation: 'open' });
    const r = new FakeUsbDevice();
    r.failReset = new Error('reset failed');
    await expect(webUsb(r).open(resetting(), null)).rejects.toMatchObject({ reason: 'io', operation: 'open' });
  });

  it('builds the request filters from the USB match, and a missing navigator.usb is a transport error', async () => {
    expect(usbFilters(packetLink)).toEqual([{ vendorId: 4660, productId: 22136 }]);
    expect(() => usbFilters(streamLink)).toThrow(/no USB link/);
    vi.stubGlobal('navigator', {});
    await expect(requestUsbDeviceFor(packetLink)).rejects.toMatchObject({ name: 'TransportFailure', message: expect.stringContaining('navigator.usb') as string });
    const asked: unknown[] = [];
    const device = new FakeUsbDevice();
    vi.stubGlobal('navigator', {
      usb: {
        requestDevice: (o: unknown) => {
          asked.push(o);
          return Promise.resolve(device);
        },
      },
    });
    expect(await requestUsbDeviceFor(packetLink)).toBe(device);
    expect(asked).toEqual([{ filters: [{ vendorId: 4660, productId: 22136 }] }]);
  });
});

describe('a packet link without usb', () => {
  it('is refused as unsupported before any device call, and gives no filter', async () => {
    const d = new FakeUsbDevice();
    await expect(webUsb(d).open({ kind: 'packet' }, 514)).rejects.toMatchObject({ reason: 'unsupported', operation: 'open' });
    expect(d.calls).toEqual([]);
    expect(() => usbFilters({ kind: 'packet' })).toThrow(/no USB link/);
  });
});
