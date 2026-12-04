// The AbortSignal option of read and write over the test module's fake radios, on the recorded leave scenarios of
// `conformance/toypacket/leave/` (ADR 0033 WP14; SPEC R12, G3). An abort takes effect at the next progress step of the one
// session core: the core ends the run with `interrupted`, sends the declared leave frame once and runs no later session.
import { readFileSync, readdirSync } from 'node:fs';
import path from 'node:path';
import { describe, expect, it } from 'vitest';
import { RigpackError } from '../../src/errors.js';
import { radioApi } from '../../src/radio/api.js';
import type { RadioModule } from '../../src/radio/api.js';
import { takeFrame } from '../../src/radio/frame.js';
import type { SendFrame } from '../../src/radio/frame.js';
import { TransportFailure } from '../../src/radio/transport.js';
import type { Control, FailureReason, MappedRequest, RadioLink, Transport } from '../../src/radio/transport.js';
import init, * as testModule from '../../wasm-pkg-test/rigpack_wasm.js';
import { conformanceDir, readJson } from '../support/conformance.js';
import { tempDir } from '../support/radio.js';

await init({ module_or_path: readFileSync(new URL('../../wasm-pkg-test/rigpack_wasm_bg.wasm', import.meta.url)) });
const api = radioApi(testModule as unknown as RadioModule);

type Reply = { ok: boolean; reason?: FailureReason; message?: string; bytes?: Uint8Array };
type Doc = { driver: { image: string; interrupt_ask: number; run: string; identity?: { model: string } }; events: { send?: string }[] };

function check(r: Reply, operation: string): Reply {
  if (!r.ok) throw new TransportFailure(r.reason ?? 'io', r.message ?? 'failed', operation);
  return r;
}

/** A transport over a fake radio of the test module. It sends only what the module's gated frame is. */
class FakeTransport implements Transport {
  readonly kind = 'packet' as const;
  closed = 0;
  #receive = 64;
  constructor(readonly fake: testModule.FakeRadio) {}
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
    return Promise.resolve(check(this.fake.recv(deadline, this.#receive) as Reply, 'read').bytes ?? new Uint8Array(0));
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
    this.closed += 1;
    return Promise.resolve();
  }
}

/** The recorded sessions of a leave scenario, in file order. */
function scenario(name: string): Doc[] {
  const dir = path.join(conformanceDir, 'toypacket', 'leave', name);
  return readdirSync(dir)
    .filter((n) => n.endsWith('.json'))
    .sort()
    .map((n) => readJson<Doc>('toypacket', 'leave', name, n));
}

const radio = (): string => {
  const found = api.radios().find((r) => r.link.kind === 'packet');
  if (found === undefined) throw new Error('no packet radio');
  return found.id;
};

/** Every frame the transcripts of `docs` have the host send, in order, as hex. */
const recorded = (docs: Doc[]): string[] => docs.flatMap((d) => d.events.flatMap((e) => (e.send === undefined ? [] : [e.send])));
const sentHex = (t: FakeTransport): string[] => (t.fake.sent() as { path: string; hex: string }[]).map((s) => s.hex);

/** A signal that aborts when the `ask`-th progress step of the run is reached (the core asks at that same step). */
function abortAt(ask: number) {
  const controller = new AbortController();
  let seen = 0;
  return {
    signal: controller.signal,
    onProgress: () => {
      seen += 1;
      if (seen >= ask) controller.abort();
    },
  };
}

async function run(name: string, kind: 'read' | 'write', options: { signal?: AbortSignal; onProgress?: () => void }) {
  const docs = scenario(name);
  const first = docs[0]!.driver;
  const t = new FakeTransport(testModule.FakeRadio.packet(docs));
  const backup = { dir: path.join(tempDir(), 'backups') };
  const image = new Uint8Array(readFileSync(path.join(conformanceDir, first.image)));
  const call =
    kind === 'read'
      ? api.read({ radio: radio(), model: first.identity?.model ?? '', transport: t, backup, ...options })
      : api.write({ radio: radio(), image, transport: t, live: true, backup, ...options });
  return { docs, t, outcome: await call.then(() => undefined, (e: unknown) => e) };
}

describe('an aborted signal ends a read or a write through the core with interrupted', () => {
  for (const [name, kind] of [
    ['read_interrupt', 'read'],
    ['write_interrupt', 'write'],
  ] as const) {
    it(`${name}: code interrupted, the frames of the transcripts, the leave frame once, the transport closed`, async () => {
      const ask = scenario(name)[0]!.driver.interrupt_ask;
      const { docs, t, outcome } = await run(name, kind, abortAt(ask));
      expect(outcome).toBeInstanceOf(RigpackError);
      const err = outcome as RigpackError;
      expect(err.kind).toBe('driver');
      expect(err.code).toBe('interrupted');
      expect(err.exitCode).toBe(1);
      // exactly the recorded frames, the leave frame last and once, nothing unconsumed, one open per recorded session
      const want = recorded(docs);
      expect(sentHex(t)).toEqual(want);
      const leave = want.at(-1)!;
      expect(sentHex(t).at(-1)).toBe(leave);
      // a read is one session: its leave frame is sent once
      if (kind === 'read') expect(sentHex(t).filter((h) => h === leave)).toHaveLength(1);
      expect(t.fake.unconsumed()).toBe(0);
      expect(t.fake.opens()).toBe(docs.length);
      expect(t.closed).toBeGreaterThanOrEqual(1);
    });
  }

  it('a write aborted at its ask runs no read-back session', async () => {
    const { docs, t } = await run('write_interrupt', 'write', abortAt(scenario('write_interrupt')[0]!.driver.interrupt_ask));
    expect(docs.map((d) => (d.driver as { session?: string }).session)).toEqual(['backup', 'write']);
    expect(t.fake.opens()).toBe(2);
  });

  it('a signal that is already aborted is handed to the core and takes effect at the first progress step', async () => {
    const controller = new AbortController();
    controller.abort();
    const { docs, t, outcome } = await run('read_interrupt', 'read', { signal: controller.signal });
    expect((outcome as RigpackError).code).toBe('interrupted');
    expect(sentHex(t)).toEqual(recorded(docs));
  });
});

describe('identify takes the signal, and a write that was sent still runs its read-back', () => {
  const identifyDocs = (): Doc[] => {
    const dir = path.join(conformanceDir, 'toypacket', 'driver', 'identify');
    return readdirSync(dir)
      .filter((n) => n.endsWith('.json'))
      .sort()
      .map((n) => readJson<Doc>('toypacket', 'driver', 'identify', n));
  };

  it('an identify with an aborted signal ends with interrupted and sends only frames of the transcript', async () => {
    const docs = identifyDocs();
    const t = new FakeTransport(testModule.FakeRadio.packet(docs));
    const controller = new AbortController();
    controller.abort();
    const outcome = await api.identify({ radio: radio(), transport: t, signal: controller.signal }).then(
      () => undefined,
      (e: unknown) => e,
    );
    expect(outcome).toBeInstanceOf(RigpackError);
    expect((outcome as RigpackError).code).toBe('interrupted');
    const want = recorded(docs);
    for (const h of sentHex(t)) expect(want).toContain(h);
    expect(t.closed).toBeGreaterThanOrEqual(1);
  });

  it('an identify without a signal gives the identity as before', async () => {
    const t = new FakeTransport(testModule.FakeRadio.packet(identifyDocs()));
    const result = await api.identify({ radio: radio(), transport: t });
    expect(result.kind).toBe('identify');
  });

  it('a write aborted after its last write frame completes the read-back before it ends with interrupted', async () => {
    const ask = scenario('verify_interrupt')[0]!.driver.interrupt_ask;
    const { docs, t, outcome } = await run('verify_interrupt', 'write', abortAt(ask));
    expect((outcome as RigpackError).code).toBe('interrupted');
    expect(sentHex(t)).toEqual(recorded(docs));
    expect(t.fake.opens()).toBe(docs.length);
    expect(t.fake.unconsumed()).toBe(0);
  });
});
