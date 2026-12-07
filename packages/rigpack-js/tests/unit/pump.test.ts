import { describe, expect, it } from 'vitest';
import { RigpackError } from '../../src/errors.js';
import { takeFrame, takeVendor } from '../../src/radio/frame.js';
import type { SendFrame, VendorCall } from '../../src/radio/frame.js';
import { pump } from '../../src/radio/pump.js';
import type { StepOut } from '../../src/radio/pump.js';
import { TransportFailure } from '../../src/radio/transport.js';
import { MemoryTarget, RecordingTransport, ScriptedSession, errorEnd, okEnd, streamLink, timeout } from '../support/radio.js';

const every: StepOut[] = [
  { kind: 'folder', path: 'rel-folder' },
  { kind: 'open', receive: 64 },
  { kind: 'sleep', ms: 5 },
  { kind: 'clock' },
  { kind: 'send', notBefore: 100, path: 'read', bytes: new Uint8Array([9, 8]) },
  { kind: 'receive', deadline: 50 },
  { kind: 'map', control: { kind: 'reset' } },
  { kind: 'control', control: { kind: 'modem', dtr: true, rts: false } },
  { kind: 'vendor', direction: 'out', request: 49, value: 96, index: 0, path: 'read', bytes: new Uint8Array(0) },
  { kind: 'store', path: 'rel-folder/f', bytes: new Uint8Array([7]) },
  { kind: 'progress', session: 'read', step: 'blocks', done: 1, total: 2 },
];

function setup(script: ConstructorParameters<typeof ScriptedSession>[0]) {
  const session = new ScriptedSession(script);
  const transport = new RecordingTransport();
  const target = new MemoryTarget();
  const slept: number[] = [];
  const progress: unknown[] = [];
  const run = () =>
    pump(session, transport, {
      link: streamLink,
      backup: target,
      sleep: (ms) => {
        slept.push(ms);
        return Promise.resolve();
      },
      onProgress: (p) => progress.push(p),
    });
  return { session, transport, target, slept, progress, run };
}

describe('the pump answers each step with exactly one event of the matching kind, in order', () => {
  it('covers every step kind', async () => {
    const t = setup([...every, okEnd({ kind: 'identify' }, new Uint8Array([5]))]);
    const end = await t.run();
    expect(end.result).toEqual({ kind: 'identify' });
    expect(end.image).toEqual(new Uint8Array([5]));
    expect(t.session.events.map((e) => e['kind'])).toEqual([
      'folder', 'opened', 'slept', 'tick', 'sent', 'received', 'requests', 'applied', 'applied', 'stored', 'noted',
    ]);
    expect(t.session.events).toHaveLength(every.length);
    expect(t.session.events[0]).toEqual({ kind: 'folder', usable: true });
    expect(t.session.events[5]?.['bytes']).toEqual(new Uint8Array([1, 2, 3]));
    expect(t.target.folders).toEqual(['rel-folder']);
    expect(t.target.stored[0]?.[0]).toBe('rel-folder/f');
    expect(t.transport.sent).toEqual([new Uint8Array([9, 8])]);
    expect(t.transport.vendored[0]).toMatchObject({ direction: 'out', request: 49 });
    expect(t.transport.controls).toEqual([{ kind: 'modem', dtr: true, rts: false }]);
    expect(t.transport.calls[0]).toBe('open:stream:64');
    // the send waits until the link's clock reads notBefore, on the pump's clock
    expect(t.slept).toContain(5);
    expect(t.slept.some((ms) => ms > 5)).toBe(true);
    expect(t.progress).toEqual([{ session: 'read', step: 'blocks', done: 1, total: 2 }]);
    expect(t.transport.closed).toBe(1);
    expect(t.session.freed).toBe(1);
  });

  it('passes an IN vendor request with its length and no bytes, and a store failure with its reason', async () => {
    const t = setup([
      { kind: 'vendor', direction: 'in', request: 1, value: 2, index: 3, path: 'read', length: 4 },
      { kind: 'store', path: 'p', bytes: new Uint8Array(0) },
      okEnd(),
    ]);
    t.target.result = { kind: 'different', message: 'm' };
    await t.run();
    expect(t.transport.vendored[0]).toEqual({ direction: 'in', request: 1, value: 2, index: 3, length: 4 });
    expect(t.session.events[1]).toEqual({ kind: 'storeFailed', reason: 'different', message: 'm' });
  });

  it('answers an unusable folder and does not throw a progress callback past the core', async () => {
    const t = setup([{ kind: 'folder', path: 'p' }, { kind: 'progress', session: 's', step: 'x', done: 0, total: 1 }, okEnd()]);
    t.target.usable = false;
    const session = t.session;
    await pump(session, t.transport, {
      link: streamLink,
      backup: t.target,
      onProgress: () => {
        throw new Error('callback');
      },
    });
    expect(session.events).toEqual([{ kind: 'folder', usable: false }, { kind: 'noted' }]);
  });

  it('waits on a real timer when no sleep is injected', async () => {
    const session = new ScriptedSession([{ kind: 'sleep', ms: 1 }, okEnd()]);
    await pump(session, new RecordingTransport(), { link: streamLink, backup: new MemoryTarget() });
    expect(session.events).toEqual([{ kind: 'slept' }]);
  });
});

describe('the pump issues a new frame and a new vendor call for every step', () => {
  const send: StepOut = { kind: 'send', notBefore: 0, path: 'read', bytes: new Uint8Array([9]) };
  const vendor: StepOut = { kind: 'vendor', direction: 'out', request: 1, value: 1, index: 1, path: 'read', bytes: new Uint8Array(0) };

  it('hands the transport a different object for each step, also for equal bytes and fields', async () => {
    const t = setup([send, send, vendor, vendor, okEnd()]);
    const seen: object[] = [];
    t.transport.send = (frame: SendFrame) => {
      seen.push(frame);
      takeFrame(frame);
      return Promise.resolve();
    };
    t.transport.vendor = (call: VendorCall) => {
      seen.push(call);
      takeVendor(call);
      return Promise.resolve(new Uint8Array(0));
    };
    await t.run();
    expect(new Set(seen).size).toBe(4);
    expect(t.session.events.map((e) => e['kind'])).toEqual(['sent', 'sent', 'applied', 'applied']);
  });

  it('reports a failed write to the core and does not send that frame again', async () => {
    const t = setup([send, errorEnd('io')]);
    const seen: SendFrame[] = [];
    t.transport.send = (frame: SendFrame) => {
      seen.push(frame);
      takeFrame(frame);
      return Promise.reject(new Error('boom'));
    };
    await expect(t.run()).rejects.toMatchObject({ kind: 'driver', code: 'io' });
    expect(seen).toHaveLength(1);
    expect(t.session.events).toEqual([expect.objectContaining({ kind: 'failed', reason: 'io', message: 'boom' })]);
  });
});

describe('a transport exception becomes an event for the core', () => {
  const cases: [string, keyof RecordingTransport['fail'], StepOut, Record<string, unknown>][] = [
    ['open', 'open', { kind: 'open', receive: null }, { kind: 'failed', reason: 'io', operation: 'open' }],
    ['send', 'send', { kind: 'send', notBefore: 0, path: 'read', bytes: new Uint8Array(1) }, { kind: 'failed', reason: 'io' }],
    ['receive', 'receive', { kind: 'receive', deadline: 1 }, { kind: 'failed', reason: 'io' }],
    ['apply', 'apply', { kind: 'control', control: { kind: 'reset' } }, { kind: 'failed', reason: 'io' }],
    ['vendor', 'vendor', { kind: 'vendor', direction: 'out', request: 1, value: 1, index: 1, path: 'read', bytes: new Uint8Array(0) }, { kind: 'failed' }],
    ['map', 'map', { kind: 'map', control: { kind: 'reset' } }, { kind: 'failed' }],
  ];
  for (const [name, key, step, want] of cases) {
    it(`on ${name}: failed event, error from the core's end, transport closed`, async () => {
      const t = setup([step, errorEnd('io', 'the core says')]);
      t.transport.fail[key] = new Error('boom');
      await expect(t.run()).rejects.toMatchObject({ kind: 'driver', code: 'io', message: 'the core says' });
      expect(t.session.events[0]).toMatchObject(want);
      expect(t.session.events[0]?.['message']).toBe('boom');
      expect(t.transport.closed).toBe(1);
    });
  }

  it('keeps the reason of a TransportFailure and maps a disconnect to a disconnected event', async () => {
    const t = setup([{ kind: 'receive', deadline: 1 }, { kind: 'receive', deadline: 2 }, errorEnd('io')]);
    t.transport.fail.receive = timeout();
    await expect(t.run()).rejects.toBeInstanceOf(RigpackError);
    const u = setup([{ kind: 'receive', deadline: 1 }, errorEnd('io')]);
    u.transport.fail.receive = new TransportFailure('disconnected', 'gone');
    await expect(u.run()).rejects.toBeDefined();
    expect(t.session.events[0]).toMatchObject({ kind: 'failed', reason: 'timeout' });
    expect(u.session.events[0]).toEqual({ kind: 'disconnected' });
  });
});

describe('the end', () => {
  it('throws a driver error as RigpackError of kind driver with the code and the message', async () => {
    const t = setup([errorEnd('backup-dir-missing', 'no folder')]);
    const e = await t.run().catch((x: unknown) => x);
    expect(e).toBeInstanceOf(RigpackError);
    expect(e).toMatchObject({ kind: 'driver', code: 'backup-dir-missing', message: 'no folder' });
    expect(t.transport.closed).toBe(1);
    expect(t.transport.calls).toEqual([]);
  });

  it('closes the transport after a success, a driver error and a thrown exception', async () => {
    const ok = setup([okEnd()]);
    await ok.run();
    const bad = setup([errorEnd('io')]);
    await bad.run().catch(() => undefined);
    const broken = setup([]); // the session throws: a script that ran out
    const e = await broken.run().catch((x: unknown) => x);
    expect(e).toMatchObject({ kind: 'internal' });
    for (const t of [ok, bad, broken]) expect(t.transport.closed).toBe(1);
  });

  it('does not fail when the transport cannot close', async () => {
    const t = setup([okEnd()]);
    t.transport.fail.close = new Error('stuck');
    await expect(t.run()).resolves.toBeDefined();
  });
});

describe('the signal option turns a progress answer into interrupted and nothing else', () => {
  const progress: StepOut = { kind: 'progress', session: 'read', step: 'blocks', done: 1, total: 2 };
  const run = (script: ConstructorParameters<typeof ScriptedSession>[0], signal?: AbortSignal) => {
    const session = new ScriptedSession(script);
    const transport = new RecordingTransport();
    const result = pump(session, transport, {
      link: streamLink,
      backup: new MemoryTarget(),
      ...(signal === undefined ? {} : { signal }),
    });
    return { session, transport, result };
  };

  it('answers noted before the abort and when no signal is given', async () => {
    const controller = new AbortController();
    const a = run([progress, progress, okEnd()], controller.signal);
    await a.result;
    expect(a.session.events).toEqual([{ kind: 'noted' }, { kind: 'noted' }]);
    const b = run([progress, okEnd()]);
    await b.result;
    expect(b.session.events).toEqual([{ kind: 'noted' }]);
  });

  it('answers interrupted at each progress step after the abort, and only there', async () => {
    const controller = new AbortController();
    const session = new ScriptedSession([{ kind: 'clock' }, progress, progress, errorEnd('interrupted', 'interrupted', 1)]);
    const transport = new RecordingTransport();
    controller.abort();
    await expect(pump(session, transport, { link: streamLink, backup: new MemoryTarget(), signal: controller.signal })).rejects.toMatchObject({
      kind: 'driver',
      code: 'interrupted',
      exitCode: 1,
    });
    expect(session.events.map((e) => e['kind'])).toEqual(['tick', 'interrupted', 'interrupted']);
    // the pump sent nothing of its own and closed the transport once
    expect(transport.sent).toEqual([]);
    expect(transport.closed).toBe(1);
    expect(session.freed).toBe(1);
  });

  it('takes an abort that happens in the middle of the run at the next progress step', async () => {
    const controller = new AbortController();
    const session = new ScriptedSession([progress, { kind: 'clock' }, progress, errorEnd('interrupted', 'interrupted', 1)]);
    const transport = new RecordingTransport();
    const tick = transport.now.bind(transport);
    transport.now = () => {
      controller.abort();
      return tick();
    };
    await expect(pump(session, transport, { link: streamLink, backup: new MemoryTarget(), signal: controller.signal })).rejects.toBeInstanceOf(
      RigpackError,
    );
    expect(session.events.map((e) => e['kind'])).toEqual(['noted', 'tick', 'interrupted']);
  });
});
