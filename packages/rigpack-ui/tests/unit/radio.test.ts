import type { Progress } from 'rigpack-js';
import { describe, expect, it } from 'vitest';
import { entriesOf, findRadio, imageName, linkSummary, modelsOf, plainWay, progressText, readOptions, runIdentify, runRead } from '../../src/logic/radio.js';
import { BLE_RADIOS, RADIOS, fakeApi, fakePlatform } from './support.js';

const [radioA, radioB] = RADIOS;
if (!radioA || !radioB) throw new Error('fakes');
const transport = { kind: 'stream' } as never;

describe('radio', () => {
  it('takes the radios and models from the descriptors only', () => {
    expect(modelsOf(radioA).map((m) => m.code)).toEqual(['ma1', 'ma2']);
    expect(modelsOf(undefined)).toEqual([]);
    expect(findRadio(RADIOS, 'made-b')).toBe(radioB);
    expect(findRadio(RADIOS, 'none')).toBeUndefined();
    expect(linkSummary(radioA)).toBe('serial, 1000 baud, 8 data bits, parity none, 1 stop bits');
    expect(linkSummary(radioB)).toBe('USB packets, interface 3');
    expect(imageName('r', 'm')).toBe('r-m.bin');
  });

  it('passes only the keys radio, model, transport, backup (when given) and onProgress to read', () => {
    const onProgress = () => undefined;
    expect(Object.keys(readOptions('r', 'm', transport, undefined, onProgress)).sort()).toEqual(['model', 'onProgress', 'radio', 'transport']);
    const backup = { dir: 'somewhere' };
    const withBackup = readOptions('r', 'm', transport, backup, onProgress);
    expect(Object.keys(withBackup).sort()).toEqual(['backup', 'model', 'onProgress', 'radio', 'transport']);
    expect(withBackup.backup).toBe(backup);
  });

  it('shows progress', () => {
    expect(progressText(null)).toBe('');
    expect(progressText({ session: 's', step: 'reading', done: 2, total: 8 } as Progress)).toBe('reading: 2 of 8');
    expect(progressText({ session: 's', step: 'opening', done: 0, total: 0 } as Progress)).toBe('opening');
  });

  it('reads through the Platform transport and gives the backup unchanged', async () => {
    const api = fakeApi();
    const backup = { dir: 'somewhere' };
    const platform = fakePlatform({ transport, backup });
    const out = await runRead(api, platform, radioA, 'ma2', () => undefined);
    expect(out.status).toBe('done');
    expect(api.calls['read']).toHaveLength(1);
    const opts = api.calls['read']?.[0]?.[0] as Record<string, unknown>;
    expect(opts).toMatchObject({ radio: 'made-a', model: 'ma2', transport });
    expect(opts['backup']).toBe(backup);
    expect(platform.requested).toEqual([radioA]);
  });

  it('does not call read after a cancelled transport request, and shows a failure', async () => {
    const api = fakeApi();
    const cancelled = fakePlatform({ transport: null });
    expect(await runRead(api, cancelled, radioA, 'ma1', () => undefined)).toEqual({ status: 'cancelled' });
    expect(api.calls['read']).toBeUndefined();
    const failing = fakeApi({
      read: async () => {
        throw Object.assign(new Error('read failed: timeout'), { name: 'RigpackError', kind: 'driver' });
      },
    });
    expect(await runRead(failing, fakePlatform(), radioA, 'ma1', () => undefined)).toEqual({ status: 'failed', error: 'read failed: timeout' });
  });

  it('identifies, cancels and fails as data', async () => {
    const api = fakeApi();
    expect((await runIdentify(api, fakePlatform(), radioB)).status).toBe('done');
    expect(api.calls['identify']?.[0]?.[0]).toMatchObject({ radio: 'made-b' });
    expect(await runIdentify(api, fakePlatform({ transport: null }), radioB)).toEqual({ status: 'cancelled' });
    const failing = fakeApi({
      identify: async () => {
        throw new Error('no answer');
      },
    });
    expect(await runIdentify(failing, fakePlatform(), radioB)).toEqual({ status: 'failed', error: 'no answer' });
  });
});

describe('the Bluetooth entry', () => {
  const [stream, packet] = BLE_RADIOS as [(typeof BLE_RADIOS)[number], (typeof BLE_RADIOS)[number]];

  it('is a second entry of a radio with a ble link only', () => {
    expect(entriesOf(BLE_RADIOS).map((e) => [e.label, e.way])).toEqual([
      ['Made Up A', 'serial'],
      ['Made Up B', 'usb'],
      ['Made Up B (Bluetooth)', 'bluetooth'],
    ]);
    expect(entriesOf(RADIOS)).toHaveLength(2);
    expect(new Set(entriesOf(BLE_RADIOS).map((e) => e.key)).size).toBe(3);
  });

  it('is the only entry of a radio without a usb link, reached the Bluetooth way', () => {
    if (packet.link.kind !== 'packet') throw new Error('not a packet radio');
    const only = { ...packet, id: 'made-c', name: 'Made Up C', link: { kind: 'packet' as const, ble: packet.link.ble! } };
    expect(entriesOf([only]).map((e) => [e.label, e.way])).toEqual([['Made Up C (Bluetooth)', 'bluetooth']]);
    expect(plainWay(only)).toBe('bluetooth');
    expect(linkSummary(only)).toBe('Bluetooth LE, service made-up-service');
  });

  it('has its own link line', () => {
    expect(linkSummary(packet, 'bluetooth')).toBe('Bluetooth LE, service made-up-service');
    expect(linkSummary(packet, 'usb')).toBe('USB packets, interface 3');
    expect(linkSummary(packet)).toBe('USB packets, interface 3');
  });

  it('hands the way to the Platform, by default the one of the link', async () => {
    const platform = fakePlatform({ transport: null });
    await runIdentify(fakeApi(), platform, stream);
    await runIdentify(fakeApi(), platform, packet, 'bluetooth');
    await runRead(fakeApi(), platform, packet, 'mb1', () => undefined);
    await runRead(fakeApi(), platform, packet, 'mb1', () => undefined, 'bluetooth');
    expect(platform.ways).toEqual(['serial', 'bluetooth', 'usb', 'bluetooth']);
  });
});
