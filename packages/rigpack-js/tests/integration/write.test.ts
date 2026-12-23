// The JS write function and the pump over the test module's fake radios and the driver conformance scenarios (SPEC R16,
// R10, G3; ADR 0028 step 3). The scenarios come from the conformance helpers; every path is built from a directory the tests
// create under the platform's temp folder.
import { createHash } from 'node:crypto';
import { chmodSync, existsSync, mkdirSync, readFileSync, readdirSync, writeFileSync } from 'node:fs';
import path from 'node:path';
import { describe, expect, it } from 'vitest';
import { RigpackError, toRigpackError } from '../../src/errors.js';
import { radioApi } from '../../src/radio/api.js';
import type { BackupOption, RadioModule } from '../../src/radio/api.js';
import { takeFrame } from '../../src/radio/frame.js';
import type { SendFrame } from '../../src/radio/frame.js';
import { TransportFailure } from '../../src/radio/transport.js';
import { webUsb } from '../../src/radio/webusb.js';
import type { WebUsbDeviceLike } from '../../src/radio/webusb.js';
import type { Control, FailureReason, MappedRequest, RadioLink, Transport } from '../../src/radio/transport.js';
import init, * as testModule from '../../wasm-pkg-test/rigpack_wasm.js';
import { PACKS, conformanceDir, driverScenarios, firstSession, sessions } from '../support/conformance.js';
import { validateResult } from '../support/schema.js';
import { tempDir } from '../support/radio.js';

await init({ module_or_path: readFileSync(new URL('../../wasm-pkg-test/rigpack_wasm_bg.wasm', import.meta.url)) });
const module = testModule as unknown as RadioModule;
const api = radioApi(module);

type Reply = { ok: boolean; reason?: FailureReason; message?: string; bytes?: Uint8Array };
type Sent = { path: string; hex: string };

function check(r: Reply, operation: string): Reply {
  if (!r.ok) throw new TransportFailure(r.reason ?? 'io', r.message ?? 'failed', operation);
  return r;
}

/** A transport over a fake radio of the test module. It sends only what the module's gated frame is. */
class FakeTransport implements Transport {
  #receive = 64;
  /** The files in the backup folder when the first write-path frame was sent (undefined: none was sent). */
  filesAtFirstWrite: string[] | undefined;
  constructor(
    readonly kind: 'stream' | 'packet',
    readonly fake: testModule.FakeRadio,
    readonly watch?: string,
    readonly forge = false,
  ) {}
  open(_link: RadioLink, receive: number | null): Promise<void> {
    if (receive !== null) this.#receive = receive;
    check(this.fake.open() as Reply, 'open');
    return Promise.resolve();
  }
  send(frame: SendFrame): Promise<void> {
    const bytes = takeFrame(frame);
    const bad = this.forge ? Uint8Array.from(bytes, (b) => b ^ 0xff) : bytes;
    check(this.fake.send(bad) as Reply, 'write');
    const list = this.fake.sent() as Sent[];
    if (this.filesAtFirstWrite === undefined && list.at(-1)?.path === 'write' && this.watch !== undefined) {
      this.filesAtFirstWrite = existsSync(this.watch) ? readdirSync(this.watch) : [];
    }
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

const kindOf = (pack: string): 'stream' | 'packet' => (pack === 'toyclone' ? 'stream' : 'packet');

function fakeFor(pack: string, scenario: string, watch?: string, forge = false): FakeTransport {
  const list = sessions(pack, scenario);
  return new FakeTransport(
    kindOf(pack),
    pack === 'toyclone' ? testModule.FakeRadio.stream(list) : testModule.FakeRadio.packet(list),
    watch,
    forge,
  );
}

const radioOf = (pack: string): string => {
  const found = api.radios().find((r) => r.link.kind === kindOf(pack));
  if (found === undefined) throw new Error(`no ${kindOf(pack)} radio`);
  return found.id;
};

const imageOf = (pack: string, scenario: string): Uint8Array =>
  new Uint8Array(readFileSync(path.join(conformanceDir, firstSession(pack, scenario).image ?? (firstSession(pack, scenario) as { write_image?: string }).write_image ?? '')));

// the JS API has no rate change and no rate search (as in radio.test.ts), so those scenarios do not apply
const NO_API = new Set(['rate_change', 'rate_search_found', 'rate_search_none']);
// the grown reads are read scenarios of the grown mode: a write never runs them
const GROWN = new Set(['grown_read', 'grown_read_over_max']);
const WRITES = driverScenarios().filter((c) => c.name !== 'identify' && !NO_API.has(c.name) && !GROWN.has(c.name));
const READBACK = new Set(['readback-mismatch', 'live-readback-mismatch']);
const REFUSED = new Set(['gate-refused', 'model-mismatch', 'variant-confirmation-required', 'model-unverified', 'model-unknown', 'model-write-not-allowed', 'model-read-not-allowed', 'firmware-mismatch', 'size-mismatch', 'policy-refused', 'image-size-plan', 'drift-detected', 'model-string-mismatch', 'model-conversion-failed', 'secret-differs']);
// the operator value refusals (P52) are a missing or wrong value the caller supplies: exit code 2, before anything opens
const OPERATOR = new Set(['operator-value-missing', 'operator-value-invalid', 'operator-value-unknown']);
const exitOf = (code: string): number => (OPERATOR.has(code) ? 2 : READBACK.has(code) ? 3 : REFUSED.has(code) ? 4 : 1);
const pathsOf = (t: FakeTransport): string[] => (t.fake.sent() as Sent[]).map((s) => s.path);

describe('the collected write scenarios', () => {
  it('cover the named scenarios of both packs', () => {
    const names = new Set(WRITES.map((c) => c.name));
    for (const n of ['success', 'unchanged', 'all_blocks', 'reconnect_then_read_back', 'read_back_mismatch', 'partial_read_back_mismatch', 'model_mismatch', 'size_mismatch', 'firmware_mismatch', 'disconnect_during_write', 'volatile_difference','maintenance_identity', 'variant_unconfirmed', 'variant_confirmed', 'readback_tolerated', 'readback_outside_mask', 'readback_outside_range', 'drift_refused', 'generated_write', 'generated_readback_wrong', 'generated_readback_before_overlay', 'generated_readback_outside', 'unverified_refused', 'unverified_allowed', 'compat_refused', 'compat_as_is', 'compat_convert', 'preserve_merge', 'preserve_clone', 'preserve_readback_mismatch', 'secret_refused', 'secret_allowed', 'payload_stored', 'payload_second']) {
      expect(names.has(n), n).toBe(true);
    }
    expect(new Set(WRITES.map((c) => c.pack))).toEqual(new Set(Object.keys(PACKS)));
  });
});

describe('a live write over the fake radios, scenario by scenario', () => {
  for (const c of WRITES) {
    it(`${c.pack}/${c.name}: the recorded outcome`, async () => {
      const meta = firstSession(c.pack, c.name);
      const dir = path.join(tempDir(), 'backups');
      const t = fakeFor(c.pack, c.name, dir);
      const want = meta.expect ?? '';
      let result;
      try {
        result = await api.write({
          radio: radioOf(c.pack),
          image: imageOf(c.pack, c.name),
          transport: t,
          live: true,
          allBlocks: (meta as { all_blocks?: boolean }).all_blocks === true,
          confirmVariant: (meta as { confirm_variant?: boolean }).confirm_variant === true,
          allowUnverified: (meta as { allow_unverified?: boolean }).allow_unverified === true,
          clone: (meta as { clone?: boolean }).clone === true,
          allowSecretChange: (meta as { allow_secret_change?: boolean }).allow_secret_change === true,
          // the operator values of this scenario's write only (P52)
          ...((meta as { operator_values?: Record<string, string> }).operator_values === undefined ? {} : { operatorValues: (meta as { operator_values: Record<string, string> }).operator_values }),
          // the caller's host values: the fixed sources' (the transcripts were recorded with them)
          ...((meta as { generated?: unknown }).generated === undefined ? {} : { hostName: 'fixed-host', adapterAddress: '02005e000001' }),
          backup: { dir },
        });
      } catch (e) {
        expect(e).toBeInstanceOf(RigpackError);
        const err = e as RigpackError;
        expect(err.kind).toBe('driver');
        expect(err.code).toBe(want);
        expect(err.exitCode).toBe(exitOf(want));
        if (exitOf(want) === 4) expect(pathsOf(t)).not.toContain('write');
        if (exitOf(want) === 3) expect(pathsOf(t)).toContain('write');
        if (want === 'drift-detected') {
          // P32: the check refuses before the write session, and names the first differing offset
          expect(err.message).toContain(`offset ${(meta as { drift_at?: number }).drift_at}`);
          expect(err.exitCode).toBe(4);
        }
        if (want === 'secret-differs') {
          // P48: refused after the privileged backup read, before the backup is saved and before any write frame
          const view = (meta as { secret?: { view: string; offset: number; size: number; region: string } }).secret!;
          expect(err.message).toContain(`secret view ${view.view}`);
          expect(err.message).toContain(view.region);
          expect(existsSync(dir) ? readdirSync(dir) : []).toEqual([]);
        }
        // an operator value refusal comes before any line opens
        expect(t.fake.opens()).toBe(OPERATOR.has(want) ? 0 : sessions(c.pack, c.name).length);
        if (OPERATOR.has(want)) expect(existsSync(dir) ? readdirSync(dir) : []).toEqual([]);
        return;
      }
      expect(want === 'ok' || want === 'unchanged', `${c.pack}/${c.name} succeeded but expects ${want}`).toBe(true);
      expect(result.kind).toBe(want === 'ok' ? 'written' : 'unchanged');
      expect(validateResult(result.kind, result)).toEqual([]);
      expect(t.fake.unconsumed()).toBe(0);
      expect(t.fake.opens()).toBe(sessions(c.pack, c.name).length);
      // P33: one entry per declaration with the recorded counts, and never a host value
      const generated = (meta as { generated?: unknown }).generated;
      if (want === 'ok') {
        expect((result as unknown as { generated?: unknown }).generated).toEqual(generated ?? []);
        expect(JSON.stringify(result)).not.toContain('fixed-host');
      }
      // P48: the secret guard checked a model with a secret view; the scenario records the view that differed
      if (want === 'ok') {
        const secret = (meta as { secret?: { view: string; offset: number; size: number; region: string } }).secret;
        const guard = (result as unknown as { secret_guard: { checked: boolean; allow_secret_change: boolean; differing: unknown[] } }).secret_guard;
        if (secret !== undefined) expect(guard.checked).toBe(true);
        expect(guard.allow_secret_change).toBe((meta as { allow_secret_change?: boolean }).allow_secret_change === true);
        expect(guard.differing).toEqual(secret === undefined ? [] : [{ key: secret.view, offset: secret.offset, size: secret.size, region: secret.region }]);
      }
      // P52: the written report lists each slot with the value used; nothing for a scenario without values
      if (want === 'ok') {
        const given = (meta as { operator_values?: Record<string, string> }).operator_values ?? {};
        expect((result as unknown as { operator_values: unknown }).operator_values).toEqual(
          Object.entries(given).map(([key, value]) => ({ key, value: Number(value) })),
        );
      }
      // P45: how the model difference was settled; the scenario records the pairs it runs
      const compatibility = (meta as { compatibility?: unknown }).compatibility;
      const settled = (result as unknown as { compatibility?: { outcome?: string } }).compatibility;
      if (want === 'ok' && compatibility !== undefined) expect(settled).toEqual(compatibility);
      else if (want === 'ok') expect(settled?.outcome).toBe('same-model');
      // P44: the chosen set, the write kind and each applied part; empty when no set was chosen
      const preserve = (meta as { preserve?: unknown }).preserve;
      if (want === 'ok') {
        expect((result as unknown as { preserve?: unknown }).preserve).toEqual(preserve ?? { set: null, kind: null, parts: [] });
      }
      const tolerance = (meta as { tolerance?: unknown }).tolerance;
      if (tolerance !== undefined) {
        // P32: the written report lists every declared entry with the recorded count
        expect((result as unknown as { readback_tolerance?: unknown }).readback_tolerance).toEqual(tolerance);
      }
      if (want === 'ok') {
        // the backup and its sidecar, the payload and the plan (P49) were stored before the first write-path frame
        expect(t.filesAtFirstWrite).toHaveLength(4);
        const stored = (result as unknown as { stored_payload: { payload: string; sha256: string; size: number; plan: string; plan_sha256: string } }).stored_payload;
        const payload = readFileSync(stored.payload);
        expect(createHash('sha256').update(payload).digest('hex')).toBe(stored.sha256);
        expect(payload.length).toBe(stored.size);
        expect(createHash('sha256').update(readFileSync(stored.plan)).digest('hex')).toBe(stored.plan_sha256);
        const expected = (meta as { payload_sha256?: string }).payload_sha256;
        if (expected !== undefined) expect(stored.sha256).toBe(expected);
        expect(pathsOf(t)).toContain('write');
      } else {
        expect(pathsOf(t)).not.toContain('write');
      }
    });
  }
});

describe('a variant difference of the model (P34)', () => {
  const live = async (confirmVariant: unknown, scenario = 'variant_unconfirmed') => {
    const dir = path.join(tempDir(), 'backups');
    const t = fakeFor('toyclone', scenario, dir);
    const e = await api
      .write({
        radio: radioOf('toyclone'),
        image: imageOf('toyclone', scenario),
        transport: t,
        live: true,
        ...(confirmVariant === undefined ? {} : { confirmVariant: confirmVariant as boolean }),
        backup: { dir },
      })
      .catch((x: unknown) => x);
    return { e, t };
  };

  it('is refused without confirmVariant, and a non-boolean value does not confirm', async () => {
    for (const value of [undefined, false, 'true', 1, {}]) {
      const { e, t } = await live(value);
      expect(e, String(value)).toBeInstanceOf(RigpackError);
      expect(e).toMatchObject({ kind: 'driver', code: 'variant-confirmation-required', exitCode: 4 });
      expect((e as RigpackError).message).toContain('TC1D');
      expect(pathsOf(t)).not.toContain('write');
    }
  });

  it('passes step 5 with confirmVariant true: the backup is saved and the image policy refuses', async () => {
    const { e, t } = await live(true);
    expect(e).toMatchObject({ kind: 'driver', code: 'policy-refused', exitCode: 4 });
    expect(pathsOf(t)).not.toContain('write');
    expect(t.fake.opens()).toBe(1);
  });

  it('the dry run lists the variants of the image model and whether the write is confirmed', async () => {
    for (const confirmVariant of [false, true]) {
      const t = fakeFor('toyclone', 'success');
      const result = (await api.write({
        radio: radioOf('toyclone'),
        image: imageOf('toyclone', 'success'),
        transport: t,
        confirmVariant,
        backup: { dir: path.join(tempDir(), 'never-made') },
      })) as unknown as { variants: { model: string; fields: string[] }[]; variant_confirmed: boolean };
      expect(validateResult('dry_run', result)).toEqual([]);
      expect(result.variants).toEqual([{ model: 'TC1D', fields: ['output_stage', 'front_panel'] }]);
      expect(result.variant_confirmed).toBe(confirmVariant);
      expect(t.fake.opens()).toBe(0);
    }
  });
});

describe('an unverified model (P43)', () => {
  const live = async (allowUnverified: unknown, scenario: string) => {
    const dir = path.join(tempDir(), 'backups');
    const t = fakeFor('toyclone', scenario, dir);
    const r = await api
      .write({
        radio: radioOf('toyclone'),
        image: imageOf('toyclone', scenario),
        transport: t,
        live: true,
        ...(allowUnverified === undefined ? {} : { allowUnverified: allowUnverified as boolean }),
        backup: { dir },
      })
      .catch((x: unknown) => x);
    return { r, t };
  };

  it('is refused without allowUnverified, and a non-boolean value does not allow', async () => {
    for (const value of [undefined, false, 'true', 1, {}]) {
      const { r, t } = await live(value, 'unverified_refused');
      expect(r, String(value)).toBeInstanceOf(RigpackError);
      expect(r).toMatchObject({ kind: 'driver', code: 'model-unverified', exitCode: 4 });
      expect((r as RigpackError).message).toContain('TC1F');
      expect(pathsOf(t)).not.toContain('write');
    }
  });

  it('is written and read back with allowUnverified true', async () => {
    const { r, t } = await live(true, 'unverified_allowed');
    expect(r).toMatchObject({ kind: 'written' });
    expect(pathsOf(t)).toContain('write');
  });
});

describe('a model compatibility pair (P45)', () => {
  const live = async (scenario: string, allowUnverified: boolean) => {
    const dir = path.join(tempDir(), 'backups');
    const t = fakeFor('toyclone', scenario, dir);
    const r = await api
      .write({
        radio: radioOf('toyclone'),
        image: imageOf('toyclone', scenario),
        transport: t,
        live: true,
        allowUnverified,
        backup: { dir },
      })
      .catch((x: unknown) => x);
    return { r, t };
  };

  it('an undeclared pair is refused with model-mismatch naming both models, and no write frame goes out', async () => {
    const { r, t } = await live('compat_refused', false);
    expect(r).toBeInstanceOf(RigpackError);
    expect(r).toMatchObject({ kind: 'driver', code: 'model-mismatch', exitCode: 4 });
    expect((r as RigpackError).message).toContain('TC1F');
    expect((r as RigpackError).message).toContain('TC1A');
    expect(pathsOf(t)).not.toContain('write');
  });

  it('a convert pair is written and the result names the rule', async () => {
    const { r, t } = await live('compat_convert', true);
    expect(r).toMatchObject({ kind: 'written', compatibility: { outcome: 'convert', conversion: 'image_scaled' } });
    expect(pathsOf(t)).toContain('write');
  });

  it('a write-as-is pair is written and the result says so', async () => {
    const { r } = await live('compat_as_is', false);
    expect(r).toMatchObject({ kind: 'written', compatibility: { outcome: 'write-as-is', conversion: null } });
  });
});

describe('the radio-owned parts (P44)', () => {
  const run = async (scenario: string, clone: boolean | undefined, live: boolean) => {
    const dir = path.join(tempDir(), 'backups');
    const t = fakeFor('toyclone', scenario, dir);
    const r = await api.write({
      radio: radioOf('toyclone'),
      image: imageOf('toyclone', scenario),
      transport: t,
      live,
      ...(clone === undefined ? {} : { clone }),
      backup: { dir },
    });
    return { r, t };
  };

  it('a plain write names the chosen set and a clone write names the kind and the clone parts', async () => {
    const plain = await run('preserve_merge', undefined, true);
    expect(plain.r).toMatchObject({ kind: 'written', preserve: { set: 'marked', kind: null } });
    const clone = await run('preserve_clone', true, true);
    expect(clone.r).toMatchObject({ kind: 'written', preserve: { set: 'marked', kind: 'clone' } });
    const ids = (clone.r as unknown as { preserve: { parts: { id: string }[] } }).preserve.parts.map((p) => p.id);
    expect(ids).toEqual(['marked_reserved', 'marked_first_channel', 'clone_spare', 'clone_second_channel']);
  });

  it('an unmerged radio fails the read-back', async () => {
    const e = await run('preserve_readback_mismatch', undefined, true).catch((x: unknown) => x);
    expect(e).toMatchObject({ kind: 'driver', code: 'readback-mismatch', exitCode: 3 });
  });

  it('a dry run lists the declared sets and the clone parts only with the exact option true', async () => {
    for (const clone of [undefined, false, 'true' as unknown as boolean, true]) {
      const { r, t } = await run('preserve_merge', clone, false);
      const plan = r as unknown as { kind: string; preserve: { kind: string | null; sets: { id: string }[]; kind_parts: unknown } };
      expect(plan.kind).toBe('dry-run');
      expect(plan.preserve.sets[0]?.id).toBe('marked');
      expect(plan.preserve.kind).toBe(clone === true ? 'clone' : null);
      expect(plan.preserve.kind_parts !== null).toBe(clone === true);
      expect(t.fake.opens()).toBe(0);
    }
  });
});

describe('a dry run', () => {
  for (const pack of Object.keys(PACKS)) {
    it(`${pack}: reports a plan, asks for no folder and opens nothing`, async () => {
      const t = fakeFor(pack, 'success');
      const dir = path.join(tempDir(), 'never-made');
      for (const live of [undefined, false, 1 as unknown as boolean, 'true' as unknown as boolean]) {
        const result = await api.write({
          radio: radioOf(pack),
          image: imageOf(pack, 'success'),
          transport: t,
          ...(live === undefined ? {} : { live }),
          backup: { dir },
        });
        expect(result.kind).toBe('dry-run');
        expect(validateResult('dry_run', result)).toEqual([]);
      }
      expect(t.fake.opens()).toBe(0);
      expect(t.fake.sent()).toEqual([]);
      expect(existsSync(dir)).toBe(false);
    });
  }
});

describe('every refusal of a live write', () => {
  const handle = (name: string) => ({
    kind: 'directory' as const,
    name,
    queryPermission: () => Promise.resolve('prompt' as const),
    getFileHandle: () => Promise.reject(new Error('no')),
    removeEntry: () => Promise.resolve(),
  });
  const refusals: [string, RadioModule, { node?: boolean }, BackupOption | undefined][] = [
    ['no folder in a browser', module, { node: false }, undefined],
    ['a Node folder in a browser', module, { node: false }, { dir: path.join(tempDir(), 'x') }],
    ['an OPFS handle', module, { node: false }, { handle: handle('opfs') }],
    ['an IndexedDB target', module, {}, { indexedDb: {} }],
    ['a cache target', module, {}, { cache: {} }],
    ['a download target', module, {}, { download: true }],
    ['an unresolvable default folder', module, {}, { platform: 'linux', env: {} }],
    ['an empty folder name', module, {}, { dir: '' }],
  ];
  for (const pack of Object.keys(PACKS)) {
    for (const [name, mod, env, backup] of refusals) {
      it(`${pack}: ${name} ends with backup-dir-missing and the transport is never opened`, async () => {
        const t = fakeFor(pack, 'success');
        const e = await radioApi(mod, env)
          .write({ radio: radioOf(pack), image: imageOf(pack, 'success'), transport: t, live: true, ...(backup === undefined ? {} : { backup }) })
          .catch((x: unknown) => x);
        expect(e).toBeInstanceOf(RigpackError);
        expect(e).toMatchObject({ kind: 'driver', code: 'backup-dir-missing', exitCode: 1 });
        expect(t.fake.opens()).toBe(0);
        expect(t.fake.sent()).toEqual([]);
      });
    }
  }

  it('a folder that is a file is not usable: backup-dir-missing before anything is opened', async () => {
    const base = tempDir();
    const file = path.join(base, 'a-file');
    writeFileSync(file, 'x');
    const t = fakeFor('toyclone', 'success');
    const e = await api
      .write({ radio: radioOf('toyclone'), image: imageOf('toyclone', 'success'), transport: t, live: true, backup: { dir: path.join(file, 'sub') } })
      .catch((x: unknown) => x);
    expect(e).toMatchObject({ kind: 'driver', code: 'backup-dir-missing' });
    expect(t.fake.opens()).toBe(0);
  });

  // SPEC R10.11: the probe file of the Node target cannot be written, so the core ends the run at the folder step
  it.skipIf(process.platform === 'win32' || process.getuid?.() === 0)(
    'a folder that exists and accepts no file refuses the probe: backup-dir-missing, zero opens and zero frames',
    async () => {
      const dir = path.join(tempDir(), 'locked');
      mkdirSync(dir);
      chmodSync(dir, 0o500);
      try {
        for (const pack of Object.keys(PACKS)) {
          const t = fakeFor(pack, 'success', dir);
          const e = await api
            .write({ radio: radioOf(pack), image: imageOf(pack, 'success'), transport: t, live: true, backup: { dir } })
            .catch((x: unknown) => x);
          expect(e).toMatchObject({ kind: 'driver', code: 'backup-dir-missing', exitCode: 1 });
          expect(t.fake.opens()).toBe(0);
          expect(t.fake.sent()).toEqual([]);
          expect(readdirSync(dir)).toEqual([]);
        }
      } finally {
        chmodSync(dir, 0o700);
      }
    },
  );

  it('a model, size or firmware mismatch is exit 4 and no write-path frame is sent', async () => {
    for (const [pack, name, code] of [
      ['toyclone', 'model_mismatch', 'model-mismatch'],
      ['toyclone', 'size_mismatch', 'size-mismatch'],
      ['toyclone', 'firmware_mismatch', 'firmware-mismatch'],
      ['toypacket', 'firmware_mismatch', 'firmware-mismatch'],
    ] as const) {
      const t = fakeFor(pack, name);
      const e = await api
        .write({ radio: radioOf(pack), image: imageOf(pack, name), transport: t, live: true, backup: { dir: path.join(tempDir(), 'b') } })
        .catch((x: unknown) => x);
      expect(e).toMatchObject({ kind: 'driver', code, exitCode: 4 });
      expect(pathsOf(t)).not.toContain('write');
    }
  });

  it('a frame the core did not make never reaches the fake, and the write ends with a RigpackError', async () => {
    for (const pack of Object.keys(PACKS)) {
      const t = fakeFor(pack, 'success', undefined, true);
      const e = await api
        .write({ radio: radioOf(pack), image: imageOf(pack, 'success'), transport: t, live: true, backup: { dir: path.join(tempDir(), 'b') } })
        .catch((x: unknown) => x);
      expect(e).toBeInstanceOf(RigpackError);
      expect(t.fake.sent()).toEqual([]);
      expect(pathsOf(t)).not.toContain('write');
    }
  });

  it('a session that is answered with a forged event ends with an error and sends no write frame', () => {
    const session = module.write(radioOf('toyclone'), imageOf('toyclone', 'success'), { live: true, allBlocks: false, backupDir: path.join(tempDir(), 'b') });
    const first = session.start();
    expect(first.kind).toBe('folder');
    // a send of the write path cannot be answered before the backup was stored: a wrong event ends the session
    const end = session.step({ kind: 'sent', now: 0 });
    expect(end).toMatchObject({ kind: 'end', ok: false });
    expect(session.step({ kind: 'sent', now: 0 })).toMatchObject({ kind: 'end', ok: false });
  });
});

describe('the host values of a live write (P33)', () => {
  const refused = async (extra: { hostName?: string; adapterAddress?: string }) => {
    const dir = path.join(tempDir(), 'backups');
    const t = fakeFor('toypacket', 'generated_write', dir);
    const e = await api
      .write({ radio: radioOf('toypacket'), image: imageOf('toypacket', 'generated_write'), transport: t, live: true, backup: { dir }, ...extra })
      .catch((x: unknown) => x);
    return { e, t };
  };

  it('are refused before any line opens when missing or unfit, and a value is never truncated', async () => {
    for (const extra of [
      { adapterAddress: '02005e000001' },
      { hostName: 'fixed-host' },
      { hostName: 'a-host-name-that-is-too-long', adapterAddress: '02005e000001' },
      { hostName: 'fixed-host', adapterAddress: '02005e0000' },
      { hostName: 'bad\x7fhost', adapterAddress: '02005e000001' },
    ]) {
      const { e, t } = await refused(extra);
      expect(e, JSON.stringify(extra)).toBeInstanceOf(RigpackError);
      expect(e).toMatchObject({ kind: 'driver', code: 'generated-source-missing', exitCode: 2 });
      expect(t.fake.opens()).toBe(0);
      expect((e as RigpackError).message).not.toContain('fixed-host');
    }
  });
});

/**
 * A WebUSB device over a fake packet radio that re-enumerates after the write: from then on the old device object is
 * gone, and opening it rejects as a browser does.
 */
function replacedAfterWrite(fake: testModule.FakeRadio): WebUsbDeviceLike {
  const wrote = (): boolean => (fake.sent() as Sent[]).some((s) => s.path === 'write');
  const ok = (r: Reply): Promise<{ status: 'ok' }> => (r.ok ? Promise.resolve({ status: 'ok' }) : Promise.reject(new Error(r.message)));
  return {
    configuration: { configurationValue: 1 },
    open: () =>
      wrote()
        ? Promise.reject(Object.assign(new Error('the device was not found'), { name: 'NotFoundError' }))
        : ok(fake.open() as Reply).then(() => undefined),
    close: () => Promise.resolve(),
    reset: () => Promise.resolve(),
    selectConfiguration: () => Promise.resolve(),
    claimInterface: () => Promise.resolve(),
    releaseInterface: () => Promise.resolve(),
    transferOut: (_endpoint, data) => ok(fake.send(data) as Reply),
    transferIn: (_endpoint, length) => {
      const r = fake.recv(60_000, length) as Reply;
      // a silent radio leaves the transfer pending, so the transport's own timeout ends the receive
      if (!r.ok || !r.bytes) return new Promise(() => undefined);
      return Promise.resolve({ status: 'ok', data: { buffer: r.bytes.slice().buffer, byteOffset: 0, byteLength: r.bytes.length } });
    },
    controlTransferOut: () => Promise.resolve({ status: 'ok' }),
    controlTransferIn: () => Promise.resolve({ status: 'ok' }),
  };
}

describe('a USB device that re-enumerates after the write', () => {
  it('ends with reconnect-exhausted, and the message names usb-device-replaced', async () => {
    const fake = testModule.FakeRadio.packet(sessions('toypacket', 'success'));
    const e = await api
      .write({
        radio: radioOf('toypacket'),
        image: imageOf('toypacket', 'success'),
        transport: webUsb(replacedAfterWrite(fake)),
        live: true,
        backup: { dir: path.join(tempDir(), 'backups') },
      })
      .catch((x: unknown) => x);
    expect(e).toBeInstanceOf(RigpackError);
    expect(e).toMatchObject({ kind: 'driver', code: 'reconnect-exhausted' });
    expect((e as RigpackError).message).toContain('usb-device-replaced');
  });
});

describe('the expected plan of a write (ADR 0044 S2)', () => {
  for (const pack of Object.keys(PACKS)) {
    it(`${pack}: the dry run's digest writes, another one ends with plan-differs and sends nothing`, async () => {
      const meta = firstSession(pack, 'success');
      const allBlocks = (meta as { all_blocks?: boolean }).all_blocks === true;
      const dir = path.join(tempDir(), 'backups');
      const options = { radio: radioOf(pack), image: imageOf(pack, 'success'), allBlocks, backup: { dir } };
      const plan = await api.write({ ...options, transport: fakeFor(pack, 'success') });
      expect(validateResult('dry_run', plan)).toEqual([]);
      const digest = (plan as unknown as { plan_digest: string }).plan_digest;
      expect(digest).toMatch(/^[0-9a-f]{64}$/);

      const refused = fakeFor(pack, 'success');
      await expect(api.write({ ...options, transport: refused, live: true, expectedPlan: '0'.repeat(64) })).rejects.toMatchObject({ kind: 'driver', code: 'plan-differs' });
      expect(refused.fake.opens()).toBe(0);
      expect(pathsOf(refused)).toEqual([]);
      expect(existsSync(dir) ? readdirSync(dir) : []).toEqual([]);

      const written = await api.write({ ...options, transport: fakeFor(pack, 'success'), live: true, expectedPlan: digest });
      expect(written.kind).toBe('written');
    });
  }
});

// The module's own write export, called without the rigpack-js wrapper: the option parser of the module decides here.
describe('the expectedPlan option of the module write export (ADR 0044 S2)', () => {
  const pack = 'toyclone';
  const call = (extra: Record<string, unknown>, live: boolean): unknown =>
    testModule.write(radioOf(pack), imageOf(pack, 'success'), { live, allBlocks: false, backupDir: path.join(tempDir(), 'backups'), ...extra });
  const kindOfThrown = (f: () => unknown): string => {
    try {
      f();
    } catch (e) {
      return toRigpackError(e).kind;
    }
    return 'returned';
  };

  for (const live of [false, true]) {
    it(`refuses null, a number, a boolean and an object with a request error (live: ${live})`, () => {
      for (const value of [null, 1, true, {}]) {
        expect(kindOfThrown(() => call({ expectedPlan: value }, live))).toBe('request');
      }
    });
    it(`returns a session without the option and with undefined (live: ${live})`, () => {
      expect(kindOfThrown(() => call({}, live))).toBe('returned');
      expect(kindOfThrown(() => call({ expectedPlan: undefined }, live))).toBe('returned');
    });
    it(`accepts a string that is not a digest at the call (live: ${live})`, () => {
      expect(kindOfThrown(() => call({ expectedPlan: 'not a digest' }, live))).toBe('returned');
    });
  }

  it('a string that is not a digest ends a live write with plan-differs and a dry run ignores it', async () => {
    const options = { radio: radioOf(pack), image: imageOf(pack, 'success'), backup: { dir: path.join(tempDir(), 'backups') } };
    const refused = fakeFor(pack, 'success');
    await expect(api.write({ ...options, transport: refused, live: true, expectedPlan: 'not a digest' })).rejects.toMatchObject({ kind: 'driver', code: 'plan-differs' });
    expect(refused.fake.opens()).toBe(0);
    expect(pathsOf(refused)).toEqual([]);
    const plan = await api.write({ ...options, transport: fakeFor(pack, 'success'), expectedPlan: 'not a digest' });
    expect((plan as unknown as { plan_digest: string }).plan_digest).toMatch(/^[0-9a-f]{64}$/);
  });
});
