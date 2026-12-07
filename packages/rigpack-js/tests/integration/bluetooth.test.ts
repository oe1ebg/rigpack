// Identify and read of the packet radio of the test product over its Bluetooth link (SPEC R16; ADR 0037, ADR 0038): the
// package's Web Bluetooth transport over a fake GATT device on the test module's packet fake radio, which replays the corpus.
import { readFileSync } from 'node:fs';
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

async function overBluetooth(scenario: string) {
  const radio = api.radios().find((r) => r.link.kind === 'packet');
  if (radio?.link.kind !== 'packet' || !radio.link.ble) throw new Error('no packet radio with ble');
  const fake = testModule.FakeRadio.packet(sessions('toypacket', scenario));
  const bluetooth = fakeBluetooth(bluetoothPeer(radio.link.ble, fake, radio.link.usb.inBufferSize));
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
