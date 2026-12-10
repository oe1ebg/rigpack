// The per-run secret of write and read over the test package's session core (ADR 0040 WP-A4, capability row P63): the
// dry run of the locked toy image of `conformance/toypacket/unlock/` ends with the core's own codes, and the secret is
// in no end value, error or thrown message.
import { readFileSync } from 'node:fs';
import { describe, expect, it } from 'vitest';
import { radioApi } from '../../src/radio/api.js';
import type { RadioModule } from '../../src/radio/api.js';
import init, * as testModule from '../../wasm-pkg-test/rigpack_wasm.js';
import { conformanceDir } from '../support/conformance.js';
import { RecordingTransport } from '../support/radio.js';
import path from 'node:path';

await init({ module_or_path: readFileSync(new URL('../../wasm-pkg-test/rigpack_wasm_bg.wasm', import.meta.url)) });
const api = radioApi(testModule as unknown as RadioModule);

const SECRET = 'q7z9';
const HEX = Buffer.from(SECRET).toString('hex');
const locked = new Uint8Array(readFileSync(path.join(conformanceDir, 'toypacket', 'unlock', 'radio_locked.tpimg')));

const dry = (secret?: unknown) =>
  api.write({ radio: 'toypacket', image: locked, transport: new RecordingTransport('packet'), ...(secret === undefined ? {} : { secret: secret as string }) });

describe('the dry run of the locked toy image', () => {
  it('ends with secret-missing without a secret and sends nothing', async () => {
    const t = new RecordingTransport('packet');
    const e = await api.write({ radio: 'toypacket', image: locked, transport: t }).catch((x: unknown) => x);
    expect(e).toMatchObject({ kind: 'driver', code: 'secret-missing' });
    expect(t.calls).toEqual([]);
  });

  it('ends with a plan when given the valid made-up secret, and the plan does not show it', async () => {
    const result = await dry(SECRET);
    expect(result).toMatchObject({ kind: 'dry-run' });
    const text = JSON.stringify(result).toLowerCase();
    expect(text).not.toContain(SECRET);
    expect(text).not.toContain(HEX);
  });

  it('ends with secret-invalid for a wrong length, and the error does not show it', async () => {
    for (const wrong of ['q', `${SECRET}x`]) {
      const e = await dry(wrong).catch((x: unknown) => x);
      expect(e).toMatchObject({ kind: 'driver', code: 'secret-invalid' });
      expect(JSON.stringify(e)).not.toContain(wrong);
      expect((e as Error).message).not.toContain(wrong);
    }
  });

  it('refuses a secret that is not a string with a request error', async () => {
    await expect(dry(42)).rejects.toMatchObject({ kind: 'request' });
  });

  it('has no secret in a later run that gives none', async () => {
    await dry(SECRET);
    await expect(dry()).rejects.toMatchObject({ kind: 'driver', code: 'secret-missing' });
  });
});

describe('read with a secret', () => {
  it('takes a string secret and refuses any other value before a session starts', async () => {
    const t = new RecordingTransport('packet');
    const bad = api.read({ radio: 'toypacket', model: 'TP1A', transport: t, secret: 42 as never });
    await expect(bad).rejects.toMatchObject({ kind: 'request' });
    expect(t.calls).toEqual([]);
  });
});
