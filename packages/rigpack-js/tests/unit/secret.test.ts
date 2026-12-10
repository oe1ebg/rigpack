// The per-run secret of `read` and `write` (ADR 0040 WP-A4, capability row P63) over a module double: the option is a
// string handed to the module's glue for this run only; any other value is a request error before a session is created.
import { describe, expect, it } from 'vitest';
import '../support/init.js';
import { radioApi } from '../../src/radio/api.js';
import type { RadioModule } from '../../src/radio/api.js';
import { RecordingTransport, ScriptedSession, okEnd, streamLink, tempDir } from '../support/radio.js';

const SECRET = 'q7z9';

function module(asked: unknown[][]): RadioModule {
  return {
    radios: () => ({ product: 'unit', radios: [{ id: 'radio-a', link: streamLink }] }),
    identify: () => new ScriptedSession([okEnd({ kind: 'identify' })]),
    read: (...args) => {
      asked.push(['read', ...args]);
      return new ScriptedSession([okEnd({ kind: 'read' }, new Uint8Array([1]))]);
    },
    write: (...args) => {
      asked.push(['write', ...args]);
      return new ScriptedSession([okEnd({ kind: 'dry-run' })]);
    },
    defaultBackupDir: () => tempDir(),
  };
}

describe('the secret option of read and write', () => {
  it('hands a string secret to the module for a read, after the mode, and to nothing else', async () => {
    const asked: unknown[][] = [];
    const dir = tempDir();
    const t = new RecordingTransport('stream');
    await radioApi(module(asked)).read({ radio: 'radio-a', model: 'm', transport: t, backup: { dir }, secret: SECRET });
    expect(asked).toEqual([['read', 'radio-a', 'm', dir, undefined, SECRET]]);
    asked.length = 0;
    await radioApi(module(asked)).read({ radio: 'radio-a', model: 'm', transport: t, backup: { dir } });
    expect(asked).toEqual([['read', 'radio-a', 'm', dir]]);
  });

  it('hands a string secret to the module for a write, in the options object only', async () => {
    const asked: unknown[][] = [];
    const t = new RecordingTransport('stream');
    const api = radioApi(module(asked));
    const result = await api.write({ radio: 'radio-a', image: new Uint8Array([1]), transport: t, secret: SECRET });
    expect(result).toMatchObject({ kind: 'dry-run' });
    expect((asked[0]?.[3] as { secret?: string }).secret).toBe(SECRET);
    expect(JSON.stringify(result)).not.toContain(SECRET);
    asked.length = 0;
    await api.write({ radio: 'radio-a', image: new Uint8Array([1]), transport: t });
    expect(asked[0]?.[3]).not.toHaveProperty('secret');
  });

  it('refuses a secret that is not a string before any session is created, without naming it', async () => {
    const asked: unknown[][] = [];
    const t = new RecordingTransport('stream');
    const api = radioApi(module(asked));
    for (const bad of [42, true, null, new Uint8Array([1]), ['ab']]) {
      const read = api.read({ radio: 'radio-a', model: 'm', transport: t, backup: { dir: tempDir() }, secret: bad as never });
      await expect(read).rejects.toMatchObject({ kind: 'request' });
      const write = api.write({ radio: 'radio-a', image: new Uint8Array([1]), transport: t, secret: bad as never });
      await expect(write).rejects.toMatchObject({ kind: 'request' });
    }
    expect(asked).toEqual([]);
    expect(t.calls).toEqual([]);
  });

  it('keeps nothing: a later call without the option gives the module none', async () => {
    const asked: unknown[][] = [];
    const t = new RecordingTransport('stream');
    const api = radioApi(module(asked));
    await api.write({ radio: 'radio-a', image: new Uint8Array([1]), transport: t, secret: SECRET });
    await api.write({ radio: 'radio-a', image: new Uint8Array([1]), transport: t });
    expect(JSON.stringify(asked[1])).not.toContain(SECRET);
  });
});
