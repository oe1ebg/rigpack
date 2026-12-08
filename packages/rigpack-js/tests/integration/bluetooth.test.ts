// Identify and read of the packet radio of the test product over its Bluetooth link (SPEC R16; ADR 0037, ADR 0038): the
// package's Web Bluetooth transport over a fake GATT device on the test module's packet fake radio, which replays the corpus.
import { readFileSync, readdirSync } from 'node:fs';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { radioApi } from '../../src/radio/api.js';
import type { RadioModule } from '../../src/radio/api.js';
import type { Transport } from '../../src/radio/transport.js';
import { webBluetooth } from '../../src/radio/webbluetooth.js';
import init, * as testModule from '../../wasm-pkg-test/rigpack_wasm.js';
import { bluetoothPeer, fakeBluetooth } from '../support/bluetooth.js';
import { driverScenarios, firstSession, sessions } from '../support/conformance.js';
import { tempDir } from '../support/radio.js';

await init({ module_or_path: readFileSync(new URL('../../wasm-pkg-test/rigpack_wasm_bg.wasm', import.meta.url)) });
const api = radioApi(testModule as unknown as RadioModule);

afterEach(() => {
  vi.unstubAllGlobals();
});

/** The receive size of a GATT run, which a link without `usb` gets in its open step. */
const GATT_RECEIVE = 514;

async function overBluetooth(scenario: string, id = 'toypacket') {
  const radio = api.radios().find((r) => r.id === id);
  if (radio?.link.kind !== 'packet' || !radio.link.ble) throw new Error('no packet radio with ble');
  const fake = testModule.FakeRadio.packet(sessions('toypacket', scenario));
  const bluetooth = fakeBluetooth(bluetoothPeer(radio.link.ble, fake, radio.link.usb?.inBufferSize ?? GATT_RECEIVE));
  vi.stubGlobal('navigator', { bluetooth });
  // the packet fake takes one frame per packet: an MTU of 517 keeps each frame in one write
  const inner = webBluetooth(await api.requestBluetoothDevice(radio.id), { mtu: 517 });
  const closed = vi.spyOn(inner, 'close');
  expect(bluetooth.requests).toEqual([{ filters: [{ services: [radio.link.ble.service.toLowerCase()] }] }]);
  return { radio, fake, transport: inner as Transport, closed };
}

describe('the packet radio over its Bluetooth link', () => {
  it('identifies, with every frame on the read path', async () => {
    const { radio, fake, transport, closed } = await overBluetooth('identify');
    const result = await api.identify({ radio: radio.id, transport });
    expect(result).toMatchObject({ kind: 'identify' });
    const sent = fake.sent() as { path: string }[];
    expect(sent.length).toBeGreaterThan(0);
    expect(sent.every((f) => f.path === 'read')).toBe(true);
    expect(closed).toHaveBeenCalled();
  });

  it('reads an image', async () => {
    const reads = driverScenarios().filter(
      (c) => c.pack === 'toypacket' && c.name !== 'identify' && Boolean(firstSession(c.pack, c.name).image),
    );
    const outcomes: string[] = [];
    for (const { name } of reads) {
      const { radio, transport, closed } = await overBluetooth(name);
      const model = radio.models[0]?.code ?? '';
      const r = await api.read({ radio: radio.id, model, transport, backup: { dir: tempDir() } }).catch((e: unknown) => e);
      expect(closed).toHaveBeenCalled();
      if ((r as { kind?: unknown }).kind === 'read') {
        const result = r as { image: Uint8Array; bytes: number };
        expect(result.image).toHaveLength(result.bytes);
        return;
      }
      outcomes.push(`${name}: ${String((r as Error).message)}`);
    }
    expect.fail(['no scenario ended in a read', ...outcomes].join('\n'));
  });
});

type Session = { driver: { image: string | null }; events: { send?: string }[] } & Record<string, unknown>;

/**
 * The GATT transcripts of `conformance/toypacket/ble_driver/`, which the Bluetooth-only radio plays as its own. They record
 * one written value per event; the packet fake takes one frame per packet, so the values of one frame are joined here.
 */
function bleSessions(scenario: string, files: string[]): Session[] {
  return files.map((file) => {
    const url = new URL(`../../../../conformance/toypacket/ble_driver/${scenario}/${file}.json`, import.meta.url);
    const doc = JSON.parse(readFileSync(url, 'utf8')) as Session;
    const events: Session['events'] = [];
    for (const event of doc.events) {
      const last = events.at(-1);
      if (event.send !== undefined && last?.send !== undefined) last.send += event.send;
      else events.push({ ...event });
    }
    return { ...doc, events };
  });
}

const WRITE = ['01-backup', '02-write', '03-read-back'];

function writeImage(): Uint8Array {
  const [first] = bleSessions('success', ['01-backup']);
  return new Uint8Array(readFileSync(new URL(`../../../../conformance/${first?.driver.image ?? ''}`, import.meta.url)));
}

async function bleOnly(scenario: string, files: string[]) {
  const radio = api.radios().find((r) => r.id === 'toypacketble');
  if (radio?.link.kind !== 'packet' || !radio.link.ble) throw new Error('no Bluetooth-only radio');
  expect(radio.link.usb).toBeUndefined();
  const fake = testModule.FakeRadio.packet(bleSessions(scenario, files));
  const bluetooth = fakeBluetooth(bluetoothPeer(radio.link.ble, fake, GATT_RECEIVE));
  vi.stubGlobal('navigator', { bluetooth });
  const inner = webBluetooth(await api.requestBluetoothDevice(radio.id), { mtu: 517 });
  const opened = vi.spyOn(inner, 'open');
  const closed = vi.spyOn(inner, 'close');
  expect(bluetooth.requests).toEqual([{ filters: [{ services: [radio.link.ble.service.toLowerCase()] }] }]);
  return { radio, fake, bluetooth, transport: inner as Transport, opened, closed };
}

describe('the Bluetooth-only radio', () => {
  it('identifies over the GATT transcripts, with the GATT receive size and every frame on the read path', async () => {
    const { radio, fake, transport, opened, closed } = await bleOnly('identify', ['01-identify']);
    expect(await api.identify({ radio: radio.id, transport })).toMatchObject({ kind: 'identify' });
    const sent = fake.sent() as { path: string }[];
    expect(sent.length).toBeGreaterThan(0);
    expect(sent.every((f) => f.path === 'read')).toBe(true);
    expect(opened.mock.calls.map((c) => c[1])).toEqual([GATT_RECEIVE]);
    expect(closed).toHaveBeenCalled();
  });

  it('reads an image and stores the backup', async () => {
    const { radio, transport, opened, closed } = await bleOnly('read', ['01-read']);
    const dir = tempDir();
    const result = await api.read({ radio: radio.id, model: radio.models[0]?.code ?? '', transport, backup: { dir } });
    expect(result.image).toHaveLength(result.bytes);
    expect(readdirSync(dir).length).toBeGreaterThan(0);
    expect(opened.mock.calls[0]?.[1]).toBe(GATT_RECEIVE);
    expect(closed).toHaveBeenCalled();
  });

  it('writes nothing and opens nothing without the live flag', async () => {
    const { radio, fake, transport, opened } = await bleOnly('success', WRITE);
    const image = writeImage();
    expect(await api.write({ radio: radio.id, image, transport })).toMatchObject({ kind: 'dry-run' });
    expect(opened).not.toHaveBeenCalled();
    expect(fake.sent()).toEqual([]);
  });

  it('backs up before the first write frame, writes and compares the read-back', async () => {
    const { radio, fake, transport, closed } = await bleOnly('success', WRITE);
    const dir = tempDir();
    const image = writeImage();
    let storedAtFirstWrite: number | null = null;
    const send = transport.send.bind(transport);
    vi.spyOn(transport, 'send').mockImplementation(async (frame) => {
      await send(frame);
      const last = (fake.sent() as { path: string }[]).at(-1);
      if (storedAtFirstWrite === null && last?.path === 'write') storedAtFirstWrite = readdirSync(dir).length;
    });
    const report = await api.write({ radio: radio.id, image, transport, live: true, backup: { dir } });
    expect(report).toMatchObject({ kind: 'written' });
    expect(storedAtFirstWrite).toBeGreaterThan(0);
    expect(closed).toHaveBeenCalled();
  });
});
