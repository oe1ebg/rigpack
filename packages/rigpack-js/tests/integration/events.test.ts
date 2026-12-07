// The `events` of the end objects of identify, read and write (ADR 0037): the made-up event transcripts of
// `conformance/toypacket/ble/` through the real session core, and the same runs with the event frames taken out.
import { readFileSync } from 'node:fs';
import path from 'node:path';
import { describe, expect, it } from 'vitest';
import { radioApi } from '../../src/radio/api.js';
import type { RadioModule } from '../../src/radio/api.js';
import type { SessionLike } from '../../src/radio/pump.js';
import init, * as testModule from '../../wasm-pkg-test/rigpack_wasm.js';
import { conformanceDir } from '../support/conformance.js';
import { GattPeer, bleScenario } from '../support/gatt.js';
import { tempDir } from '../support/radio.js';
import { validateResult } from '../support/schema.js';

await init({ module_or_path: readFileSync(new URL('../../wasm-pkg-test/rigpack_wasm_bg.wasm', import.meta.url)) });
const module = testModule as unknown as RadioModule;
const api = radioApi(module);
const radio = api.radios().find((r) => r.link.kind === 'packet')?.id ?? '';

/** The module with every output of its read sessions recorded. */
function recording(outputs: unknown[]): RadioModule {
  const watch = (s: SessionLike): SessionLike => {
    const note = <T>(out: T): T => {
      outputs.push(out);
      return out;
    };
    return { start: () => note(s.start()), step: (e) => note(s.step(e)), free: () => s.free?.() };
  };
  return {
    radios: () => module.radios(),
    identify: (r) => module.identify(r),
    read: (r, model, dir) => watch(module.read(r, model, dir)),
    write: (r, image, options) => module.write(r, image, options),
    defaultBackupDir: (...a) => module.defaultBackupDir(...a),
  };
}

describe.each([false, true])('events over the fake GATT peer (without event frames: %s)', (quiet) => {
  it('identify, read and write end with the recorded events in order', async () => {
    const i = bleScenario('identify_events', quiet);
    const identified = await api.identify({ radio, transport: new GattPeer(i.scripts) });
    expect(validateResult('identify', identified)).toEqual([]);
    expect(identified.events).toEqual(i.events);

    const r = bleScenario('read_events', quiet);
    const read = await api.read({ radio, model: 'TP1A', transport: new GattPeer(r.scripts), backup: { dir: path.join(tempDir(), 'b') } });
    expect(read.events).toEqual(r.events);

    const w = bleScenario('write_events', quiet);
    const image = new Uint8Array(readFileSync(path.join(conformanceDir, 'toypacket/proto/radio_edit.tpimg')));
    const written = await api.write({ radio, image, live: true, transport: new GattPeer(w.scripts), backup: { dir: path.join(tempDir(), 'b') } });
    expect(written.kind).toBe('written');
    expect(written.events).toEqual(w.events);
    expect(w.events.length > 0).toBe(!quiet);
  });

  it('a failed read ends with an error that carries the events', async () => {
    const f = bleScenario('read_events_failed', quiet);
    const outputs: unknown[] = [];
    const read = radioApi(recording(outputs)).read({ radio, model: 'TP1A', transport: new GattPeer(f.scripts), backup: { dir: path.join(tempDir(), 'b') } });
    await expect(read).rejects.toMatchObject({ code: 'machine-failed' });
    expect(outputs.at(-1)).toMatchObject({ kind: 'end', ok: false, error: { code: 'machine-failed', events: f.events } });
  });
});
