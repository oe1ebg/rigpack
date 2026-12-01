// The JS pump over the test module's fake radios and the conformance corpus (SPEC R16, R10, G3; ADR 0028). The Rust fakes of
// rigpack-io come to JavaScript only through the test module (wasm-pkg-test/, a separate build, never in the package).
import { createHash } from 'node:crypto';
import { existsSync, readFileSync, readdirSync } from 'node:fs';
import path from 'node:path';
import { describe, expect, it } from 'vitest';
import { detect } from '../../src/index.js';
import { RigpackError } from '../../src/errors.js';
import { radioApi } from '../../src/radio/api.js';
import type { RadioModule } from '../../src/radio/api.js';
import { takeFrame } from '../../src/radio/frame.js';
import type { SendFrame } from '../../src/radio/frame.js';
import { TransportFailure } from '../../src/radio/transport.js';
import type { Control, FailureReason, MappedRequest, RadioLink, Transport } from '../../src/radio/transport.js';
import init, * as testModule from '../../wasm-pkg-test/rigpack_wasm.js';
import { PACKS, conformanceDir, driverScenarios, driverScenariosInManifest, firstSession, readJson, sessions } from '../support/conformance.js';
import { validateResult } from '../support/schema.js';
import { tempDir } from '../support/radio.js';

await init({ module_or_path: readFileSync(new URL('../../wasm-pkg-test/rigpack_wasm_bg.wasm', import.meta.url)) });
const api = radioApi(testModule as unknown as RadioModule);

type Reply = { ok: boolean; reason?: FailureReason; message?: string; bytes?: Uint8Array };

function check(r: Reply, operation: string): Reply {
  if (!r.ok) throw new TransportFailure(r.reason ?? 'io', r.message ?? 'failed', operation);
  return r;
}

/** A transport over a fake radio of the test module. It sends only what the module's gated frame is. */
class FakeTransport implements Transport {
  #receive = 64;
  constructor(
    readonly kind: 'stream' | 'packet',
    readonly fake: testModule.FakeRadio,
  ) {}
  open(_link: RadioLink, receive: number | null): Promise<void> {
    if (receive !== null) this.#receive = receive;
    check(this.fake.open() as Reply, 'open');
    return Promise.resolve();
  }
  send(frame: SendFrame): Promise<void> {
    check(this.fake.send(takeFrame(frame)) as Reply, 'write');
    return Promise.resolve();
  }
  receive(deadline: number): Promise<Uint8Array> {
    const r = check(this.fake.recv(deadline, this.kind === 'packet' ? this.#receive : undefined) as Reply, 'read');
    return Promise.resolve(r.bytes ?? new Uint8Array(0));
  }
  now(): number {
    return this.fake.now();
  }
  apply(control: Control): Promise<void> {
    check((control.kind === 'reset' ? this.fake.reset() : this.fake.apply(control)) as Reply, 'control');
    return Promise.resolve();
  }
  vendorRequests(): MappedRequest[] {
    return [];
  }
  vendor(): Promise<Uint8Array> {
    return Promise.reject(new TransportFailure('unsupported', 'no vendor requests on a fake', 'vendor'));
  }
  close(): Promise<void> {
    return Promise.resolve();
  }
}

function fakeFor(pack: string, scenario: string): FakeTransport {
  const list = sessions(pack, scenario);
  return pack === 'toyclone'
    ? new FakeTransport('stream', testModule.FakeRadio.stream(list))
    : new FakeTransport('packet', testModule.FakeRadio.packet(list));
}

const radioOf = (pack: string): string => {
  const kind = pack === 'toyclone' ? 'stream' : 'packet';
  const found = api.radios().find((r) => r.link.kind === kind);
  if (found === undefined) throw new Error(`no ${kind} radio`);
  return found.id;
};

const NO_API = new Set(['rate_change', 'rate_search_found', 'rate_search_none']);
const all = driverScenarios();
const IDENTIFY = all.filter((c) => c.name === 'identify');
// the unverified-model scenarios are of generation 2: a read knows the model, not the firmware, so it would send the
// generation 1 ident request; the write tests run them
const GEN2_WRITES = new Set(['unverified_refused', 'unverified_allowed', 'compat_convert']);
const READS = all.filter(
  (c) => !NO_API.has(c.name) && !GEN2_WRITES.has(c.name) && c.name !== 'identify' && Boolean(firstSession(c.pack, c.name).image),
);
const READ_REFUSALS = new Set(['model-mismatch', 'size-mismatch', 'firmware-mismatch', 'machine-failed']);

describe('the collected scenarios', () => {
  it('are the ones the manifest lists, minus the rate-only ones, and cover both packs', () => {
    expect(all).toEqual(driverScenariosInManifest());
    expect(all.length).toBeGreaterThan(0);
    expect(new Set(all.map((c) => c.pack))).toEqual(new Set(Object.keys(PACKS)));
    expect(new Set(IDENTIFY.map((c) => c.pack))).toEqual(new Set(Object.keys(PACKS)));
    expect(new Set(READS.map((c) => c.pack))).toEqual(new Set(Object.keys(PACKS)));
    expect([...IDENTIFY, ...READS].every((c) => !NO_API.has(c.name))).toBe(true);
    const listed = new Set(all.map((c) => `${c.pack}/${c.name}`));
    const others = all.filter((c) => !IDENTIFY.includes(c) && !READS.includes(c));
    // what neither list takes is a rate scenario or has no image to read
    for (const c of others) expect(NO_API.has(c.name) || GEN2_WRITES.has(c.name) || !firstSession(c.pack, c.name).image, `${c.pack}/${c.name}`).toBe(true);
    expect(listed.size).toBe(all.length);
  });
});

describe('identify over the fake radios', () => {
  for (const c of IDENTIFY) {
    it(`${c.pack}: returns the recorded identity, opens once and sends read-path frames only`, async () => {
      const t = fakeFor(c.pack, c.name);
      const result = await api.identify({ radio: radioOf(c.pack), transport: t });
      expect(validateResult('identify', result)).toEqual([]);
      expect(result.identity).toEqual(firstSession(c.pack, c.name).identity);
      expect(t.fake.opens()).toBe(1);
      const sent = t.fake.sent() as { path: string; hex: string }[];
      expect(sent.length).toBeGreaterThan(0);
      expect(new Set(sent.map((s) => s.path))).toEqual(new Set(['read']));
    });
  }
});

describe('read over the fake radios', () => {
  for (const c of READS) {
    it(`${c.pack}/${c.name}: a valid result with its backup, or the scenario's driver error`, async () => {
      const meta = firstSession(c.pack, c.name);
      const image = new Uint8Array(readFileSync(path.join(conformanceDir, meta.image ?? '')));
      const model = detect(image).model as string;
      const dir = path.join(tempDir(), 'backups');
      const t = fakeFor(c.pack, c.name);
      let result;
      try {
        // a scenario that names a read mode (the grown reads) runs in it; the others are plan reads
        const mode = meta.mode === 'grown' ? ({ mode: 'grown' } as const) : {};
        result = await api.read({ radio: radioOf(c.pack), model, transport: t, backup: { dir }, ...mode });
      } catch (e) {
        expect(e).toBeInstanceOf(RigpackError);
        expect(READ_REFUSALS.has((e as RigpackError).code ?? '')).toBe(true);
        for (const s of t.fake.sent() as { path: string }[]) expect(s.path).toBe('read');
        return;
      }
      const plainResult: Record<string, unknown> = { ...result };
      delete plainResult['image']; // the image bytes are not in the JSON form of the schema
      expect(validateResult('read', plainResult)).toEqual([]);
      expect(result.kind).toBe('read');
      expect(result.image).toHaveLength(result.bytes);
      expect(createHash('sha256').update(result.image).digest('hex')).toBe(result.sha256);
      const files = readdirSync(dir);
      expect(files).toHaveLength(2);
      expect(existsSync(result.backup) && existsSync(result.sidecar)).toBe(true);
      expect(new Uint8Array(readFileSync(result.backup))).toEqual(result.image);
      expect(new Set((t.fake.sent() as { path: string }[]).map((s) => s.path))).toEqual(new Set(['read']));
    });
  }
});

describe('the fake confirms every frame against the core', () => {
  it('refuses bytes that differ from the pending send step, records nothing, and the core ends with io', async () => {
    const c = { pack: 'toyclone', name: 'identify' };
    const session = testModule.identify(radioOf(c.pack));
    const fake = testModule.FakeRadio.stream(sessions(c.pack, c.name));
    let step = session.start() as { kind: string; bytes?: Uint8Array };
    // answer until the first send step
    for (let i = 0; step.kind !== 'send' && i < 20; i += 1) {
      if (step.kind === 'open') fake.open();
      const answers: Record<string, object> = {
        open: { kind: 'opened' },
        clock: { kind: 'tick', now: 0 },
        sleep: { kind: 'slept' },
        map: { kind: 'requests', requests: [] },
        control: { kind: 'applied' },
        progress: { kind: 'noted' },
      };
      step = session.step(answers[step.kind] ?? { kind: 'slept' }) as typeof step;
    }
    expect(step.kind).toBe('send');
    const forged = Uint8Array.from(step.bytes ?? [], (b) => b ^ 0xff);
    const refused = fake.send(forged) as Reply;
    expect(refused.ok).toBe(false);
    expect(fake.sent()).toEqual([]);
    // the genuine bytes are still accepted afterwards
    expect((fake.send(step.bytes ?? new Uint8Array(0)) as Reply).ok).toBe(true);
    expect(fake.sent()).toHaveLength(1);
    // an event that does not answer the pending step ends with io, and a further step is an end with an error
    const end = session.step({ kind: 'stored' }) as { kind: string; ok: boolean; error?: { code: string } };
    expect(end).toMatchObject({ kind: 'end', ok: false, error: { code: 'io' } });
    expect(session.step({ kind: 'noted' })).toMatchObject({ kind: 'end', ok: false });
  });

  it('answers a malformed event object with a request error', () => {
    const session = testModule.identify(radioOf('toyclone'));
    session.start();
    expect(() => session.step({ kind: 'bogus' })).toThrow();
    try {
      session.step(5 as never);
    } catch (e) {
      expect(e).toMatchObject({ kind: 'request' });
    }
  });
});

describe('the radio-started read and the grown read over the fake radios', () => {
  const started = (name: string): Record<string, unknown> => readJson<Record<string, unknown>>('toyclone', 'radio_started', name);
  const transportOf = (doc: Record<string, unknown>): FakeTransport => new FakeTransport('stream', testModule.FakeRadio.stream([doc]));

  it('toyclone: a radio-started read notes the wait before the first receive, acknowledges, and ends with the image', async () => {
    const doc = started('radio_started.json');
    const image = new Uint8Array(readFileSync(path.join(conformanceDir, (doc['radio_started'] as { image: string }).image)));
    const t = transportOf(doc);
    const dir = path.join(tempDir(), 'backups');
    const seen: { step: string }[] = [];
    const result = await api.read({
      radio: radioOf('toyclone'),
      model: detect(image).model as string,
      mode: 'radio-started',
      transport: t,
      backup: { dir },
      onProgress: (p) => seen.push(p),
    });
    expect(result.kind).toBe('read');
    expect(result.image).toEqual(image);
    expect(seen.length).toBeGreaterThan(0);
    expect(readdirSync(dir)).toHaveLength(2);
    const sent = t.fake.sent() as { path: string }[];
    expect(sent.length).toBeGreaterThan(0);
    expect(new Set(sent.map((s) => s.path))).toEqual(new Set(['read']));
  });

  it('toyclone: a radio that never starts ends with a timeout and nothing is saved', async () => {
    const doc = started('never_starts.json');
    const t = transportOf(doc);
    const dir = path.join(tempDir(), 'backups');
    const e = await api.read({ radio: radioOf('toyclone'), model: 'TC1A', mode: 'radio-started', transport: t, backup: { dir } }).catch((x: unknown) => x);
    expect(e).toBeInstanceOf(RigpackError);
    expect(t.fake.sent()).toEqual([]);
    expect(existsSync(dir) ? readdirSync(dir) : []).toEqual([]);
  });

  it('toypacket: a grown read inside the limits ends with an image of the grown size', async () => {
    const meta = firstSession('toypacket', 'grown_read') as { image?: string; total?: number };
    const driver = (sessions('toypacket', 'grown_read')[0]?.['driver'] ?? {}) as { total: number };
    const image = new Uint8Array(readFileSync(path.join(conformanceDir, meta.image ?? '')));
    const result = await api.read({
      radio: radioOf('toypacket'),
      model: detect(image).model as string,
      mode: 'grown',
      transport: fakeFor('toypacket', 'grown_read'),
      backup: { dir: path.join(tempDir(), 'backups') },
    });
    expect(result.image).toHaveLength(driver.total);
    expect(result.bytes).toBe(driver.total);
  });

  it('an unknown mode is a request error', async () => {
    const t = fakeFor('toypacket', 'grown_read');
    await expect(
      api.read({ radio: radioOf('toypacket'), model: 'x', mode: 'bogus' as 'plan', transport: t, backup: { dir: path.join(tempDir(), 'b') } }),
    ).rejects.toMatchObject({ kind: 'request' });
  });
});
