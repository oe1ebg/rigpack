// The write function over a module double (SPEC R12, R16, G3; ADR 0028 step 3). Data-free. No rule is checked here: the
// double plays the core's ends, and the tests check what JavaScript passes on and how it turns an end into a result or an
// error. No path is a literal home or temp path.
import { describe, expect, it } from 'vitest';
import { RigpackError } from '../../src/errors.js';
import { radioApi } from '../../src/radio/api.js';
import type { RadioModule } from '../../src/radio/api.js';
import { pump } from '../../src/radio/pump.js';
import type { EndOut, StepOut } from '../../src/radio/pump.js';
import { MemoryTarget, RecordingTransport, ScriptedSession, errorEnd, okEnd, packetLink, streamLink, tempDir } from '../support/radio.js';

interface Asked {
  radio: string;
  image: Uint8Array;
  options: { live: boolean; backupDir?: string; allBlocks: boolean; confirmVariant?: boolean; allowUnverified?: boolean; allowSecretChange?: boolean; operatorValues?: Record<string, number | string>; expectedPlan?: string };
}

function module(asked: Asked[], script: (StepOut | EndOut)[] = [okEnd({ kind: 'dry-run' })]): RadioModule {
  return {
    radios: () => ({ product: 'unit', radios: [{ id: 'radio-a', link: streamLink }, { id: 'radio-b', link: packetLink }] }),
    identify: () => new ScriptedSession([okEnd({ kind: 'identify' })]),
    read: () => new ScriptedSession([okEnd({ kind: 'read' })]),
    write: (radio, image, options) => {
      asked.push({ radio, image, options });
      return new ScriptedSession(script);
    },
    defaultBackupDir: () => {
      throw new Error('unresolvable');
    },
  };
}

const image = new Uint8Array([1, 2, 3]);

describe('write passes the live flag only for the literal true', () => {
  const cases: [string, unknown, boolean][] = [
    ['true', true, true],
    ['undefined', undefined, false],
    ['false', false, false],
    ['1', 1, false],
    ["'true'", 'true', false],
    ['{}', {}, false],
    ['null', null, false],
  ];
  for (const [name, live, want] of cases) {
    it(`${name} gives live ${String(want)}`, async () => {
      const asked: Asked[] = [];
      const api = radioApi(module(asked));
      const result = await api.write({
        radio: 'radio-a',
        image,
        transport: new RecordingTransport('stream'),
        live: live as boolean,
        allBlocks: live as boolean,
        backup: { dir: tempDir() },
      });
      expect(result).toEqual({ kind: 'dry-run' });
      expect(asked).toHaveLength(1);
      expect(asked[0]?.options.live).toBe(want);
      expect(asked[0]?.options.allBlocks).toBe(want);
      expect(asked[0]?.image).toBe(image);
    });
  }

  it('passes confirmVariant only for the literal true and never keeps it for the next write', async () => {
    const cases: [unknown, boolean][] = [
      [true, true],
      [undefined, false],
      [false, false],
      ['true', false],
      [1, false],
      [{}, false],
    ];
    const asked: Asked[] = [];
    const api = radioApi(module(asked));
    for (const [value, want] of cases) {
      await api.write({
        radio: 'radio-a',
        image,
        transport: new RecordingTransport('stream'),
        confirmVariant: value as boolean,
        backup: { dir: tempDir() },
      });
      expect(asked.at(-1)?.options.confirmVariant).toBe(want);
    }
    // a write after a confirmed one is not confirmed
    await api.write({ radio: 'radio-a', image, transport: new RecordingTransport('stream'), confirmVariant: true, backup: { dir: tempDir() } });
    await api.write({ radio: 'radio-a', image, transport: new RecordingTransport('stream'), backup: { dir: tempDir() } });
    expect(asked.at(-1)?.options.confirmVariant).toBe(false);
  });

  it('passes allowUnverified only for the literal true and never keeps it for the next write', async () => {
    const cases: [unknown, boolean][] = [
      [true, true],
      [undefined, false],
      [false, false],
      ['true', false],
      [1, false],
      [{}, false],
    ];
    const asked: Asked[] = [];
    const api = radioApi(module(asked));
    for (const [value, want] of cases) {
      await api.write({
        radio: 'radio-a',
        image,
        transport: new RecordingTransport('stream'),
        allowUnverified: value as boolean,
        backup: { dir: tempDir() },
      });
      expect(asked.at(-1)?.options.allowUnverified).toBe(want);
    }
    await api.write({ radio: 'radio-a', image, transport: new RecordingTransport('stream'), allowUnverified: true, backup: { dir: tempDir() } });
    await api.write({ radio: 'radio-a', image, transport: new RecordingTransport('stream'), backup: { dir: tempDir() } });
    expect(asked.at(-1)?.options.allowUnverified).toBe(false);
  });

  it('passes allowSecretChange only for the literal true and never keeps it for the next write', async () => {
    const cases: [unknown, boolean][] = [
      [true, true],
      [undefined, false],
      [false, false],
      ['true', false],
      [1, false],
      [{}, false],
    ];
    const asked: Asked[] = [];
    const api = radioApi(module(asked));
    for (const [value, want] of cases) {
      await api.write({
        radio: 'radio-a',
        image,
        transport: new RecordingTransport('stream'),
        allowSecretChange: value as boolean,
        backup: { dir: tempDir() },
      });
      expect(asked.at(-1)?.options.allowSecretChange).toBe(want);
    }
    await api.write({ radio: 'radio-a', image, transport: new RecordingTransport('stream'), allowSecretChange: true, backup: { dir: tempDir() } });
    await api.write({ radio: 'radio-a', image, transport: new RecordingTransport('stream'), backup: { dir: tempDir() } });
    expect(asked.at(-1)?.options.allowSecretChange).toBe(false);
  });

  it('passes expectedPlan only as a string and never keeps it for the next write', async () => {
    const asked: Asked[] = [];
    const api = radioApi(module(asked));
    const digest = 'a'.repeat(64);
    await api.write({ radio: 'radio-a', image, transport: new RecordingTransport('stream'), expectedPlan: digest, backup: { dir: tempDir() } });
    expect(asked.at(-1)?.options.expectedPlan).toBe(digest);
    await api.write({ radio: 'radio-a', image, transport: new RecordingTransport('stream'), backup: { dir: tempDir() } });
    expect(Object.keys(asked.at(-1)?.options ?? {})).not.toContain('expectedPlan');
    for (const value of [1, true, {}, null]) {
      await expect(
        api.write({ radio: 'radio-a', image, transport: new RecordingTransport('stream'), expectedPlan: value as unknown as string, backup: { dir: tempDir() } }),
      ).rejects.toMatchObject({ kind: 'request' });
    }
    expect(asked).toHaveLength(2);
  });

  it('passes operatorValues as given for this write only and never keeps them for the next write', async () => {
    const asked: Asked[] = [];
    const api = radioApi(module(asked));
    await api.write({ radio: 'radio-a', image, transport: new RecordingTransport('stream'), operatorValues: { unit: 1234, other: '0042' }, backup: { dir: tempDir() } });
    expect(asked.at(-1)?.options.operatorValues).toEqual({ unit: 1234, other: '0042' });
    await api.write({ radio: 'radio-a', image, transport: new RecordingTransport('stream'), backup: { dir: tempDir() } });
    expect(asked.at(-1)?.options.operatorValues).toBeUndefined();
    expect(Object.keys(asked.at(-1)?.options ?? {})).not.toContain('operatorValues');
  });

  it('names no folder when none is usable, and the radio comes from the registered list', async () => {
    const asked: Asked[] = [];
    const api = radioApi(module(asked));
    await api.write({ radio: 'radio-b', image, transport: new RecordingTransport('packet'), backup: { indexedDb: {} } });
    expect(asked[0]).toEqual({ radio: 'radio-b', image, options: { live: false, allBlocks: false, confirmVariant: false, allowUnverified: false, clone: false, allowSecretChange: false } });
    await expect(api.write({ radio: 'nope', image, transport: new RecordingTransport('stream') })).rejects.toMatchObject({ kind: 'request' });
    await expect(api.write({ radio: 'radio-a', image, transport: new RecordingTransport('packet') })).rejects.toMatchObject({ kind: 'request' });
    expect(asked).toHaveLength(1);
  });
});

describe('write refuses an image that is not a Uint8Array before any session is made', () => {
  for (const bad of [[1, 2, 3], 'text', null, undefined, new ArrayBuffer(2), { length: 2 }]) {
    it(`${Object.prototype.toString.call(bad)}`, async () => {
      const asked: Asked[] = [];
      const t = new RecordingTransport('stream');
      const e = await radioApi(module(asked))
        .write({ radio: 'radio-a', image: bad as unknown as Uint8Array, transport: t })
        .catch((x: unknown) => x);
      expect(e).toBeInstanceOf(RigpackError);
      expect(e).toMatchObject({ kind: 'request' });
      expect(asked).toEqual([]);
      expect(t.calls).toEqual([]);
    });
  }
});

describe('a driver end of a write is a RigpackError with the core\'s code and exit code', () => {
  const table: [string, number][] = [
    ['readback-mismatch', 3],
    ['live-readback-mismatch', 3],
    ['gate-refused', 4],
    ['model-mismatch', 4],
    ['firmware-mismatch', 4],
    ['firmware-below-minimum', 4],
    ['size-mismatch', 4],
    ['policy-refused', 4],
    ['image-size-plan', 4],
    ['backup-dir-missing', 1],
  ];
  for (const [code, exit] of table) {
    it(`${code} is exit ${exit}`, async () => {
      const t = new RecordingTransport('stream');
      const api = radioApi(module([], [errorEnd(code, 'no', exit)]));
      const e = await api.write({ radio: 'radio-a', image, transport: t, live: true }).catch((x: unknown) => x);
      expect(e).toBeInstanceOf(RigpackError);
      expect(e).toMatchObject({ kind: 'driver', code, exitCode: exit });
      expect(t.calls).toEqual([]);
      expect(t.closed).toBe(1);
    });
  }

  it('has no exit code when the end carries none', async () => {
    const api = radioApi(module([], [errorEnd('io')]));
    const e = (await api.write({ radio: 'radio-a', image, transport: new RecordingTransport('stream') }).catch((x: unknown) => x)) as RigpackError;
    expect(e.exitCode).toBeUndefined();
  });
});

describe('a live write that has no usable folder', () => {
  it('ends with backup-dir-missing and the transport is never opened, in a browser and with an unusable target', async () => {
    const script = (): (StepOut | EndOut)[] => [{ kind: 'folder', path: 'x' }, errorEnd('backup-dir-missing', 'no folder', 1)];
    for (const backup of [undefined, { dir: tempDir() }, { download: true }, { cache: {} }]) {
      const t = new RecordingTransport('stream');
      const api = radioApi(module([], script()), { node: false });
      const e = await api
        .write({ radio: 'radio-a', image, transport: t, live: true, ...(backup === undefined ? {} : { backup }) })
        .catch((x: unknown) => x);
      expect(e).toMatchObject({ kind: 'driver', code: 'backup-dir-missing', exitCode: 1 });
      expect(t.calls).toEqual([]);
    }
  });

  it('passes the answer of the folder step on: an unusable target is answered usable false', async () => {
    const session = new ScriptedSession([{ kind: 'folder', path: 'x' }, errorEnd('backup-dir-missing')]);
    const api = radioApi({ ...module([]), write: () => session }, { node: false });
    await api.write({ radio: 'radio-a', image, transport: new RecordingTransport('stream'), live: true, backup: { download: true } }).catch(() => undefined);
    expect(session.events).toEqual([{ kind: 'folder', usable: false }]);
  });
});

describe('a failed store ends the write before any write-path send', () => {
  for (const [reason, code] of [
    ['different', 'backup-exists-different'],
    ['io', 'backup-io'],
    ['different', 'payload-exists-different'],
    ['io', 'payload-io'],
  ] as const) {
    it(`${reason} gives ${code}`, async () => {
      const target = new MemoryTarget();
      target.result = { kind: reason, message: 'm' } as never;
      const t = new RecordingTransport('stream');
      const session = new ScriptedSession([{ kind: 'store', path: 'b.bin', bytes: image }, errorEnd(code, 'store', 1)]);
      const e = await pump(session, t, { link: streamLink, backup: target }).catch((x: unknown) => x);
      expect(e).toMatchObject({ kind: 'driver', code, exitCode: 1 });
      expect(session.events).toEqual([{ kind: 'storeFailed', reason, message: 'm' }]);
      expect(t.sent).toEqual([]);
      expect(t.calls).not.toContain('send');
    });
  }
});

describe('the pump answers every step of a write session with exactly one event', () => {
  it('folder, open, sleep, clock, send (write path), receive, map, control, vendor, store, progress', async () => {
    const target = new MemoryTarget();
    const t = new RecordingTransport('stream');
    const steps: StepOut[] = [
      { kind: 'folder', path: 'f' },
      { kind: 'open', receive: null },
      { kind: 'sleep', ms: 0 },
      { kind: 'clock' },
      { kind: 'send', notBefore: 0, path: 'write', bytes: new Uint8Array([9]) },
      { kind: 'receive', deadline: 5 },
      { kind: 'map', control: { kind: 'reset' } },
      { kind: 'control', control: { kind: 'reset' } },
      { kind: 'vendor', direction: 'out', request: 1, value: 2, index: 3, path: 'write', bytes: new Uint8Array([7]) },
      { kind: 'store', path: 'b.bin', bytes: image },
      { kind: 'progress', session: 'write', step: 'block', done: 1, total: 2 },
    ];
    const session = new ScriptedSession([...steps, okEnd({ kind: 'written' })]);
    const seen: unknown[] = [];
    const done = await pump(session, t, { link: streamLink, backup: target, onProgress: (p) => seen.push(p) });
    expect(done.result).toEqual({ kind: 'written' });
    expect(session.events.map((e) => e['kind'])).toEqual([
      'folder',
      'opened',
      'slept',
      'tick',
      'sent',
      'received',
      'requests',
      'applied',
      'applied',
      'stored',
      'noted',
    ]);
    expect(t.sent).toEqual([new Uint8Array([9])]);
    expect(target.stored).toHaveLength(1);
    expect(seen).toHaveLength(1);
  });
});
