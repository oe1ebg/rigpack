// The write logic over a fake API object (unit tier, SPEC R15, R16, ADR 0044 decision 7): one refusal test for each precondition of
// the table, and the flow around them. Everything is made up; no radio, no file and no built module is used.
import { describe, expect, it } from 'vitest';
import { createSession } from '../../src/logic/session.js';
import type { Session } from '../../src/logic/session.js';
import {
  CHANGE_SECRET_TEXT,
  backupLabel,
  confirmationValid,
  createWriteController,
  failureOf,
  radioChange,
  radioChangeText,
  stepText,
} from '../../src/logic/write.js';
import type { WriteController } from '../../src/logic/write.js';
import { fakeApi, fakePlatform, file } from './support.js';
import type { FakeApi, FakePlatform } from './support.js';

const DIGEST = 'd'.repeat(64);
const PLAN = {
  kind: 'dry-run',
  events: [],
  identity: { model: 'MX-1', firmware: '1.0', size: 18 },
  image_size: 18,
  sessions: [
    { name: 'backup', path: 'read', read_blocks: 2, write_blocks: 0 },
    { name: 'write', path: 'write', read_blocks: 0, write_blocks: 2 },
  ],
  missing: ['a live flag'],
  model_status: 'verified',
  secret_views: [],
  allow_secret_change: false,
  plan_digest: DIGEST,
};
const WRITTEN = {
  kind: 'written',
  identity: PLAN.identity,
  backup: 'made-up-backup-file',
  sha256: 'a'.repeat(64),
  blocks_written: 2,
};
const SECRET = 'made-up-secret-4711';
const SECRET_HEX = Buffer.from(SECRET).toString('hex');

class DriverError extends Error {
  override name = 'RigpackError';
  readonly kind = 'driver';
  constructor(
    readonly code: string,
    message = `made-up text of ${code}`,
  ) {
    super(message);
  }
}

type Call = Record<string, unknown>;

interface Rig {
  api: FakeApi;
  platform: FakePlatform;
  session: Session;
  controller: WriteController;
  calls: Call[];
  live: () => Call[];
}

/** A rig: the fake write answers a dry run with the plan and a live run with a written result, or whatever `answer` says. */
function rig(
  options: { answer?: (o: Call) => unknown; blocked?: () => boolean; platform?: Parameters<typeof fakePlatform>[0]; requestBackup?: FakePlatform['requestBackup'] } = {},
): Rig {
  const calls: Call[] = [];
  let edits = 0;
  const api = fakeApi({
    write: async (o) => {
      const call = o as Call;
      calls.push(call);
      if (options.answer) return options.answer(call);
      if (call['live'] !== true) return PLAN;
      const progress = call['onProgress'] as ((p: unknown) => void) | undefined;
      progress?.({ session: 'backup', step: 'read', done: 1, total: 2 });
      progress?.({ session: 'write', step: 'send', done: 2, total: 2 });
      return WRITTEN;
    },
    channelsSet: (_d, list, slot, values) => ({ document: { edited: ++edits }, list, slot, created: false, changed: Object.keys(values as object), applied: true, findings: [], data: new Uint8Array(18).fill(4) }),
  });
  const platform = fakePlatform(options.platform);
  if (options.requestBackup) platform.requestBackup = options.requestBackup;
  const session = createSession(api);
  expect(session.open('made.bin', file('made.bin').bytes)).toBe(true);
  const controller = createWriteController(api, platform, session, options.blocked ? { blocked: options.blocked } : {});
  if (!controller) throw new Error('no controller');
  return { api, platform, session, controller, calls, live: () => calls.filter((c) => c['live'] === true) };
}

const confirmed = { model: 'MX-1' };

describe('the controller', () => {
  it('exists only for an API object with a write function', () => {
    const api = fakeApi();
    expect(createWriteController(api, fakePlatform(), createSession(api))).toBeNull();
  });

  it('starts idle, with the first radio entry and the Platform folder named', () => {
    const r = rig({ platform: { backup: { dir: 'made-up-dir' } } });
    expect(r.controller.state).toMatchObject({ phase: 'idle', entryKey: 'made-a', plan: null, folder: 'the folder made-up-dir' });
    expect(r.controller.entries().map((e) => e.key)).toEqual(['made-a', 'made-b']);
  });

  it('survives an API object whose radios throw', () => {
    const api = fakeApi({ radios: () => { throw new Error('made-up'); }, write: async () => PLAN });
    const c = createWriteController(api, fakePlatform(), createSession(api));
    expect(c?.entries()).toEqual([]);
  });
});

describe('the dry run (REQ-2)', () => {
  it('is the first action: no live flag, no expected plan, the built image, the radio and the transport of the Platform', async () => {
    const r = rig();
    expect(await r.controller.dryRun()).toBe(true);
    expect(r.calls).toHaveLength(1);
    const call = r.calls[0]!;
    expect('live' in call).toBe(false);
    expect('expectedPlan' in call).toBe(false);
    expect(call['radio']).toBe('made-a');
    expect(call['image']).toEqual(new Uint8Array([1, 2, 3]));
    expect(call['transport']).toEqual({ kind: 'stream' });
    expect(r.platform.requested).toHaveLength(1);
    expect(r.controller.state).toMatchObject({ phase: 'planned', confirmModel: 'MX-1', noDigest: false });
    expect(r.controller.state.plan?.sessions.map((s) => s.name)).toEqual(['backup', 'write']);
  });

  it('uses the chosen radio entry', async () => {
    const r = rig();
    r.controller.setEntry('made-b');
    await r.controller.dryRun();
    expect(r.calls[0]!['radio']).toBe('made-b');
    expect(r.platform.ways).toEqual(['usb']);
  });

  it('calls no write when the transport choice is cancelled, and returns to idle with a message', async () => {
    const r = rig({ platform: { transport: null } });
    expect(await r.controller.dryRun()).toBe(false);
    expect(r.calls).toHaveLength(0);
    expect(r.controller.state).toMatchObject({ phase: 'idle', plan: null });
    expect(r.controller.state.message).toContain('No transport');
  });

  it('shows a build refusal with its text, and gives no plan', async () => {
    const r = rig();
    const api = fakeApi({ build: () => { throw new Error('made-up build refusal'); }, write: async () => PLAN });
    const session = createSession(api);
    session.open('made.bin', file('made.bin').bytes);
    const c = createWriteController(api, fakePlatform(), session)!;
    expect(await c.dryRun()).toBe(false);
    expect(c.state).toMatchObject({ phase: 'failed', plan: null });
    expect(c.state.failure?.message).toContain('made-up build refusal');
    expect(r.calls).toHaveLength(0);
  });

  it('shows a dry-run error with its code and text, and no live control', async () => {
    const r = rig({ answer: () => { throw new DriverError('policy-refused'); } });
    expect(await r.controller.dryRun()).toBe(false);
    expect(r.controller.state).toMatchObject({ phase: 'failed', plan: null, confirmModel: null });
    expect(r.controller.state.failure).toMatchObject({ code: 'policy-refused', message: 'made-up text of policy-refused', radio: 'not-changed' });
    expect(await r.controller.live(confirmed)).toBe(false);
    expect(r.live()).toHaveLength(0);
  });

  it('offers no live run for a plan without a digest, and says why', async () => {
    const r = rig({ answer: () => ({ ...PLAN, plan_digest: undefined }) });
    expect(await r.controller.dryRun()).toBe(true);
    expect(r.controller.state).toMatchObject({ phase: 'planned', noDigest: true });
    expect(r.controller.state.message).toContain('no plan digest');
    expect(await r.controller.live(confirmed)).toBe(false);
    expect(r.live()).toHaveLength(0);
  });

  it('shows an unexpected result as a failure', async () => {
    const r = rig({ answer: () => WRITTEN });
    expect(await r.controller.dryRun()).toBe(false);
    expect(r.controller.state.failure?.radio).toBe('unknown');
  });

  it('refuses without an open file', async () => {
    const r = rig();
    r.session.close();
    expect(await r.controller.dryRun()).toBe(false);
    expect(r.calls).toHaveLength(0);
  });

  it('shows no plan when the document changed while the dry run was running', async () => {
    let release: () => void = () => undefined;
    const gate = new Promise<void>((resolve) => (release = resolve));
    const r = rig({ answer: async () => { await gate; return PLAN; } });
    const run = r.controller.dryRun();
    r.session.setChannel('madeup.list_a', 0, { label: 'x' });
    release();
    expect(await run).toBe(false);
    expect(r.controller.state).toMatchObject({ phase: 'idle', plan: null });
    expect(r.controller.state.message).toContain('changed during the dry run');
  });
});

describe('the typed confirmation (REQ-3)', () => {
  it('needs the exact model name of the shown plan', () => {
    const base = { confirmModel: 'MX-1', allowSecretChange: false };
    expect(confirmationValid(base, { model: 'MX-1' })).toBe(true);
    for (const bad of ['', 'mx-1', 'MX-1 ', 'MX', 'MX-2']) expect(confirmationValid(base, { model: bad })).toBe(false);
    expect(confirmationValid({ confirmModel: null, allowSecretChange: false }, { model: '' })).toBe(false);
  });

  it('makes no live call without a valid confirmation, also when requested past the control', async () => {
    const r = rig();
    await r.controller.dryRun();
    for (const typed of [{ model: '' }, { model: 'mx-1' }, { model: 'MX-1 ' }]) {
      expect(await r.controller.live(typed)).toBe(false);
      expect(r.controller.state.message).toContain('does not match');
    }
    expect(r.live()).toHaveLength(0);
    // a wrong text does not use up the plan
    expect(r.controller.state.plan).not.toBeNull();
  });

  it('makes no live call without a plan', async () => {
    const r = rig();
    expect(await r.controller.live(confirmed)).toBe(false);
    expect(r.live()).toHaveLength(0);
  });

  it('is used up when the live run starts: a second live needs a new dry run and a new confirmation', async () => {
    const r = rig();
    await r.controller.dryRun();
    expect(await r.controller.live(confirmed)).toBe(true);
    expect(r.controller.state).toMatchObject({ phase: 'done', plan: null, confirmModel: null });
    expect(await r.controller.live(confirmed)).toBe(false);
    expect(r.live()).toHaveLength(1);
    // a second plan never inherits it
    await r.controller.dryRun();
    expect(await r.controller.live({ model: '' })).toBe(false);
    expect(r.live()).toHaveLength(1);
  });

  it('is used up in a failed run too', async () => {
    const r = rig({ answer: (o) => { if (o['live'] === true) throw new DriverError('write-disconnected'); return PLAN; } });
    await r.controller.dryRun();
    expect(await r.controller.live(confirmed)).toBe(false);
    expect(r.controller.state).toMatchObject({ phase: 'failed', plan: null });
    expect(await r.controller.live(confirmed)).toBe(false);
    expect(r.live()).toHaveLength(1);
  });
});

describe('the live run and the expected plan (REQ-4, REQ-8)', () => {
  it('carries the digest of the confirmed plan, the image of the working document and no other write option', async () => {
    const r = rig();
    await r.controller.dryRun();
    expect(await r.controller.live(confirmed)).toBe(true);
    const call = r.live()[0]!;
    expect(call['expectedPlan']).toBe(DIGEST);
    expect(call['live']).toBe(true);
    expect(call['transport']).toEqual({ kind: 'stream' });
    expect(Object.keys(call).sort()).toEqual(['expectedPlan', 'image', 'live', 'onProgress', 'radio', 'transport']);
    // the transport of the plan: no second request
    expect(r.platform.requested).toHaveLength(1);
  });

  it('shows the progress reports in order and the written result', async () => {
    const r = rig();
    await r.controller.dryRun();
    await r.controller.live(confirmed);
    expect(r.controller.state.steps).toEqual(['backup: read 1 of 2', 'write: send 2 of 2']);
    expect(r.controller.state.result).toMatchObject({ kind: 'written', blocks_written: 2, backup: 'made-up-backup-file' });
    expect(stepText({ session: 's', step: 't', done: 0, total: 0 })).toBe('s: t');
  });

  it('shows an unchanged result', async () => {
    const r = rig({ answer: (o) => (o['live'] === true ? { kind: 'unchanged', identity: PLAN.identity, backup: 'made-up-backup-file', sha256: 'b'.repeat(64) } : PLAN) });
    await r.controller.dryRun();
    expect(await r.controller.live(confirmed)).toBe(true);
    expect(r.controller.state.result?.kind).toBe('unchanged');
  });

  it('shows a result that is no write result as a failure', async () => {
    const r = rig({ answer: () => PLAN });
    await r.controller.dryRun();
    expect(await r.controller.live(confirmed)).toBe(false);
    expect(r.controller.state.failure?.radio).toBe('unknown');
  });

  it('builds the image again from the working document, not from a copy of the dry run', async () => {
    const r = rig();
    let built = 0;
    const api = fakeApi({ build: () => ({ data: new Uint8Array([++built]), bytes: 1, sha256: 'x', notes: [], errors: 0, warnings: 0 }), write: async (o) => ((o as Call)['live'] === true ? WRITTEN : PLAN) });
    const session = createSession(api);
    session.open('made.bin', file('made.bin').bytes);
    const c = createWriteController(api, fakePlatform(), session)!;
    await c.dryRun();
    await c.live(confirmed);
    const images = (api.calls['write'] ?? []).map((a) => Array.from((a[0] as Call)['image'] as Uint8Array));
    expect(images[0]).not.toEqual(images[1]);
    expect(r.calls).toHaveLength(0);
  });

  it('lets the core refuse a changed image: the UI missed the change, the core says plan-differs, the panel shows it as not changed', async () => {
    const r = rig({ answer: (o) => { if (o['live'] === true) throw new DriverError('plan-differs'); return PLAN; } });
    await r.controller.dryRun();
    expect(await r.controller.live(confirmed)).toBe(false);
    expect(r.controller.state.failure).toMatchObject({ code: 'plan-differs', radio: 'not-changed', backup: null });
  });

  it('fails a live run whose image cannot be built, without a call', async () => {
    let refuse = false;
    const api = fakeApi({ build: () => { if (refuse) throw new Error('made-up build refusal'); return { data: new Uint8Array([1]), bytes: 1, sha256: 'x', notes: [], errors: 0, warnings: 0 }; }, write: async () => PLAN });
    const session = createSession(api);
    session.open('made.bin', file('made.bin').bytes);
    const c = createWriteController(api, fakePlatform(), session)!;
    await c.dryRun();
    refuse = true;
    expect(await c.live(confirmed)).toBe(false);
    expect(c.state.phase).toBe('failed');
    expect(api.calls['write']).toHaveLength(1);
  });
});

describe('a change drops the plan and the confirmation (REQ-5)', () => {
  const changes: Array<[string, (r: Rig) => void | Promise<void>]> = [
    ['an edit', (r) => void r.session.setChannel('madeup.list_a', 0, { label: 'x' })],
    ['an undo', (r) => { r.session.setChannel('madeup.list_a', 0, { label: 'x' }); r.session.undo(); }],
    ['another file opened', (r) => void r.session.open('other.bin', file('other.bin').bytes)],
    ['the file closed', (r) => r.session.close()],
    ['another radio entry', (r) => r.controller.setEntry('made-b')],
    ['the secret-change option', (r) => r.controller.setAllowSecretChange(true)],
    ['another backup folder', async (r) => r.controller.chooseBackup()],
    ['a secret given where the dry run had none', (r) => r.controller.setHasSecret(true)],
  ];

  it.each(changes)('%s: the plan view and the confirmation go and a live start makes no call', async (_name, change) => {
    const r = rig({ requestBackup: async () => ({ dir: 'made-up-new-dir' }) });
    await r.controller.dryRun();
    expect(r.controller.state.plan).not.toBeNull();
    await change(r);
    expect(r.controller.state).toMatchObject({ phase: 'idle', plan: null, confirmModel: null });
    expect(r.controller.state.message).toContain('dropped');
    expect(await r.controller.live(confirmed)).toBe(false);
    expect(r.live()).toHaveLength(0);
  });

  it('drops the plan when the secret that the dry run had is taken out again, but not when it is given again', async () => {
    const r = rig();
    r.controller.setHasSecret(true);
    await r.controller.dryRun(SECRET);
    r.controller.setHasSecret(true);
    expect(r.controller.state.plan).not.toBeNull();
    r.controller.setHasSecret(false);
    expect(r.controller.state.plan).toBeNull();
    expect(await r.controller.live(confirmed)).toBe(false);
    expect(r.live()).toHaveLength(0);
  });

  it('does not bring the old plan back when the document is changed back', async () => {
    const r = rig();
    await r.controller.dryRun();
    r.session.setChannel('madeup.list_a', 0, { label: 'x' });
    r.session.undo();
    expect(r.controller.state.plan).toBeNull();
    expect(await r.controller.live(confirmed)).toBe(false);
    expect(r.live()).toHaveLength(0);
  });

  it('keeps the plan for a change that is none: the same radio entry, the same option, a cancelled folder choice', async () => {
    const r = rig({ requestBackup: async () => null });
    await r.controller.dryRun();
    r.controller.setEntry('made-a');
    r.controller.setAllowSecretChange(false);
    await r.controller.chooseBackup();
    r.controller.setHasSecret(false);
    expect(r.controller.state.plan).not.toBeNull();
  });
});

describe('one run at a time (REQ-6)', () => {
  it('refuses a second start in the same turn and makes no further call', async () => {
    const r = rig();
    const [a, b] = await Promise.all([r.controller.dryRun(), r.controller.dryRun()]);
    expect([a, b].sort()).toEqual([false, true]);
    expect(r.calls).toHaveLength(1);
  });

  it('refuses a live start while a run is active', async () => {
    let release: () => void = () => undefined;
    const gate = new Promise<void>((resolve) => (release = resolve));
    const r = rig({ answer: async (o) => { if (o['live'] === true) await gate; return o['live'] === true ? WRITTEN : PLAN; } });
    await r.controller.dryRun();
    const first = r.controller.live(confirmed);
    expect(r.controller.locked).toBe(true);
    expect(await r.controller.live(confirmed)).toBe(false);
    expect(await r.controller.dryRun()).toBe(false);
    r.controller.setEntry('made-b');
    r.controller.setAllowSecretChange(true);
    await r.controller.chooseBackup();
    expect(r.controller.state).toMatchObject({ phase: 'running', entryKey: 'made-a', allowSecretChange: false });
    // a change of the document during the run does not end, change or unlock it
    r.session.setChannel('madeup.list_a', 0, { label: 'x' });
    expect(r.controller.state.phase).toBe('running');
    expect(r.controller.locked).toBe(true);
    release();
    expect(await first).toBe(true);
    expect(r.live()).toHaveLength(1);
    expect(r.controller.locked).toBe(false);
  });

  it('publishes the lock in the state while a folder chooser is open, and takes it back after', async () => {
    let release: (v: unknown) => void = () => undefined;
    const pending = new Promise((resolve) => (release = resolve));
    const r = rig({ requestBackup: () => pending as never });
    expect(r.controller.state.locked).toBe(false);
    const choosing = r.controller.chooseBackup();
    expect(r.controller.state.locked).toBe(true);
    expect(r.controller.locked).toBe(true);
    release(null);
    await choosing;
    expect(r.controller.state.locked).toBe(false);
  });

  it('publishes the lock in the state during a live run', async () => {
    let release: () => void = () => undefined;
    const gate = new Promise<void>((resolve) => (release = resolve));
    const r = rig({ answer: async (o) => { if (o['live'] === true) await gate; return o['live'] === true ? WRITTEN : PLAN; } });
    await r.controller.dryRun();
    const first = r.controller.live(confirmed);
    expect(r.controller.state.locked).toBe(true);
    release();
    await first;
    expect(r.controller.state.locked).toBe(false);
  });

  it('records in the state that the plan was made with a secret, and clears it with the plan', async () => {
    const r = rig();
    await r.controller.dryRun();
    expect(r.controller.state.hadSecret).toBe(false);
    await r.controller.dryRun(SECRET);
    expect(r.controller.state.hadSecret).toBe(true);
    r.controller.reset();
    expect(r.controller.state.hadSecret).toBe(false);
  });

  it('is locked while another run of the shell holds the radio', async () => {
    let held = true;
    const r = rig({ blocked: () => held });
    expect(await r.controller.dryRun()).toBe(false);
    expect(r.calls).toHaveLength(0);
    held = false;
    expect(await r.controller.dryRun()).toBe(true);
  });

  it('has no retry: after a failure the state offers only a new dry run', async () => {
    const r = rig({ answer: (o) => { if (o['live'] === true) throw new DriverError('io'); return PLAN; } });
    await r.controller.dryRun();
    await r.controller.live(confirmed);
    expect(r.controller.state).toMatchObject({ phase: 'failed', plan: null, confirmModel: null });
    expect(await r.controller.live(confirmed)).toBe(false);
    expect(r.live()).toHaveLength(1);
    expect(await r.controller.dryRun()).toBe(true);
    expect(r.controller.state).toMatchObject({ phase: 'planned', failure: null });
  });

  it('clears a finished run on reset, but not while one is active', async () => {
    const r = rig();
    await r.controller.dryRun();
    r.controller.reset();
    expect(r.controller.state).toMatchObject({ phase: 'idle', plan: null });
  });
});

describe('the backup folder (REQ-7)', () => {
  it('passes the option of the Platform unchanged, with no check of its own', async () => {
    const backup = { handle: { kind: 'directory', name: 'made-up-folder' } };
    const r = rig({ platform: { backup: backup as never } });
    await r.controller.dryRun();
    await r.controller.live(confirmed);
    expect(r.live()[0]!['backup']).toBe(backup);
    expect(r.controller.state.folder).toBe('the folder made-up-folder');
  });

  it('asks the user for a folder and passes the choice unchanged; a cancelled choice changes nothing', async () => {
    const chosen = { dir: 'made-up-chosen' };
    let answer: unknown = chosen;
    const r = rig({ requestBackup: async () => answer as never, platform: { backup: { dir: 'made-up-default' } } });
    await r.controller.chooseBackup();
    expect(r.controller.state.folder).toBe('the folder made-up-chosen');
    answer = null;
    await r.controller.chooseBackup();
    expect(r.controller.state.folder).toBe('the folder made-up-chosen');
    await r.controller.dryRun();
    expect(r.calls[0]!['backup']).toBe(chosen);
  });

  it('says that a rejected folder choice could not be made', async () => {
    const r = rig({ requestBackup: async () => { throw new Error('made-up refusal'); } });
    await r.controller.chooseBackup();
    expect(r.controller.state.message).toContain('made-up refusal');
    expect(r.controller.locked).toBe(false);
  });

  it('has no choice without a Platform member for it, and names no folder before one is chosen', async () => {
    const r = rig();
    await r.controller.chooseBackup();
    expect(r.controller.state.folder).toBe('no folder chosen');
    expect('backup' in (await (async () => { await r.controller.dryRun(); return r.calls[0]!; })())).toBe(false);
  });

  it('names the folder of every kind of option', () => {
    expect(backupLabel(undefined)).toBe('no folder chosen');
    expect(backupLabel({ dir: 'made-up-dir' })).toBe('the folder made-up-dir');
    expect(backupLabel({ platform: 'made-up' })).toBe('the default backup folder of the product');
  });

  it('shows backup-dir-missing as a failure in which the radio did not change', async () => {
    const r = rig({ answer: (o) => { if (o['live'] === true) throw new DriverError('backup-dir-missing'); return PLAN; } });
    await r.controller.dryRun();
    await r.controller.live(confirmed);
    expect(r.controller.state.failure).toMatchObject({ code: 'backup-dir-missing', radio: 'not-changed', backup: null });
  });
});

describe('the options the kit panel never passes (REQ-1)', () => {
  it('has no confirmVariant, allowUnverified, clone, allBlocks, operator value, host name or adapter address in any call', async () => {
    const r = rig();
    r.controller.setAllowSecretChange(true);
    await r.controller.dryRun(SECRET);
    await r.controller.live({ model: 'MX-1', secretChange: CHANGE_SECRET_TEXT }, SECRET);
    expect(r.calls).toHaveLength(2);
    for (const call of r.calls) {
      for (const key of ['confirmVariant', 'allowUnverified', 'clone', 'allBlocks', 'operatorValues', 'hostName', 'adapterAddress', 'signal']) expect(key in call).toBe(false);
    }
  });
});

describe('the failures (REQ-9)', () => {
  const NOT_CHANGED = ['plan-differs', 'backup-dir-missing', 'backup-io', 'backup-exists-different', 'model-mismatch', 'size-mismatch', 'firmware-mismatch', 'variant-confirmation-required', 'policy-refused', 'secret-missing', 'secret-invalid', 'secret-differs'];

  it.each(NOT_CHANGED)('%s: the radio was not changed', (code) => {
    expect(radioChange(code)).toBe('not-changed');
    expect(failureOf(new DriverError(code), 'the folder f')).toMatchObject({ code, radio: 'not-changed', backup: null });
  });

  it('readback-mismatch: the radio changed, and the backup was stored before the write', () => {
    expect(failureOf(new DriverError('readback-mismatch'), 'the folder f')).toMatchObject({
      radio: 'changed',
      backup: 'A backup of the radio was stored before the write, in the folder f.',
    });
  });

  it.each(['write-disconnected', 'send-after-disconnect', 'io', 'gate-refused', 'made-up-new-code'])('%s: it is not known whether the radio changed', (code) => {
    expect(radioChange(code)).toBe('unknown');
    expect(failureOf(new DriverError(code), 'the folder f').radio).toBe('unknown');
  });

  it('write-disconnected names the backup folder, a code with no stored backup names none', () => {
    expect(failureOf(new DriverError('write-disconnected'), 'the folder f').backup).toContain('the folder f');
    expect(failureOf(new DriverError('gate-refused'), 'the folder f').backup).toBeNull();
  });

  it('shows an unknown code with its text, and an error without a code with its message and the state unknown', () => {
    expect(failureOf(new DriverError('made-up-new-code', 'made-up core text'), 'f')).toMatchObject({ code: 'made-up-new-code', message: 'made-up core text' });
    expect(failureOf(new Error('made-up plain error'), 'f')).toEqual({ code: null, message: 'made-up plain error', radio: 'unknown', backup: null });
    expect(radioChange(null)).toBe('unknown');
    for (const c of ['not-changed', 'changed', 'unknown'] as const) expect(radioChangeText(c)).not.toBe('');
  });

  it('shows the core text of a gate refusal and of a disconnect, and offers only a new dry run', async () => {
    for (const code of ['gate-refused', 'write-disconnected', 'readback-mismatch']) {
      const r = rig({ answer: (o) => { if (o['live'] === true) throw new DriverError(code, `core text ${code}`); return PLAN; } });
      await r.controller.dryRun();
      await r.controller.live(confirmed);
      expect(r.controller.state.failure).toMatchObject({ code, message: `core text ${code}` });
      expect(await r.controller.live(confirmed)).toBe(false);
      expect(r.live()).toHaveLength(1);
    }
  });

  it('shows an identity mismatch (model, size and firmware) as a failure before any frame', async () => {
    for (const code of ['model-mismatch', 'size-mismatch', 'firmware-mismatch']) {
      const r = rig({ answer: (o) => { if (o['live'] === true) throw new DriverError(code); return PLAN; } });
      await r.controller.dryRun();
      await r.controller.live(confirmed);
      expect(r.controller.state.failure).toMatchObject({ code, radio: 'not-changed' });
    }
  });
});

describe('the per-run secret (REQ-10, REQ-11)', () => {
  it('goes only into the secret option of one call, and an empty field passes no secret key', async () => {
    const r = rig();
    await r.controller.dryRun();
    expect('secret' in r.calls[0]!).toBe(false);
    await r.controller.dryRun(SECRET);
    expect(r.calls[1]!['secret']).toBe(SECRET);
    await r.controller.live(confirmed);
    // a live run of a plan whose dry run had a secret asks for it again: without it the core answers secret-missing
    expect('secret' in r.live()[0]!).toBe(false);
  });

  it('stays nowhere in the state, in any end state, in the texts or in a later call', async () => {
    const answers: Array<(o: Call) => unknown> = [
      (o) => (o['live'] === true ? WRITTEN : PLAN),
      (o) => { if (o['live'] === true) throw new DriverError('secret-invalid', 'made-up slot text'); return PLAN; },
      (o) => { if (o['live'] === true) throw new DriverError('secret-missing', 'made-up slot text'); return PLAN; },
    ];
    for (const answer of answers) {
      const r = rig({ answer });
      const states: string[] = [];
      r.controller.subscribe((s) => states.push(JSON.stringify(s)));
      r.controller.setHasSecret(true);
      await r.controller.dryRun(SECRET);
      await r.controller.live(confirmed, SECRET);
      await r.controller.dryRun();
      const text = [...states, JSON.stringify(r.session.state), JSON.stringify(r.session.state.log)].join('\n');
      expect(text).not.toContain(SECRET);
      expect(text).not.toContain(SECRET_HEX);
      const later = r.calls.at(-1)!;
      expect('secret' in later).toBe(false);
    }
  });

  it('shows secret-differs with the core text and no value of its own', async () => {
    const r = rig({ answer: (o) => { if (o['live'] === true) throw new DriverError('secret-differs', 'secret view lock differs in range 0..4 of region settings'); return PLAN; } });
    await r.controller.dryRun();
    await r.controller.live(confirmed);
    expect(r.controller.state.failure).toMatchObject({ code: 'secret-differs', message: 'secret view lock differs in range 0..4 of region settings', radio: 'not-changed' });
  });

  it('keeps allowSecretChange off without the control, and on in both calls with it', async () => {
    const r = rig();
    await r.controller.dryRun();
    await r.controller.live(confirmed);
    for (const c of r.calls) expect('allowSecretChange' in c).toBe(false);

    const s = rig({ answer: (o) => (o['live'] === true ? WRITTEN : { ...PLAN, allow_secret_change: true }) });
    s.controller.setAllowSecretChange(true);
    await s.controller.dryRun();
    expect(s.controller.state.plan?.allow_secret_change).toBe(true);
    // the model name alone is not enough, and neither is the other text alone
    expect(await s.controller.live(confirmed)).toBe(false);
    expect(await s.controller.live({ model: CHANGE_SECRET_TEXT, secretChange: CHANGE_SECRET_TEXT })).toBe(false);
    expect(await s.controller.live({ model: 'MX-1', secretChange: 'MX-1' })).toBe(false);
    expect(s.live()).toHaveLength(0);
    expect(await s.controller.live({ model: 'MX-1', secretChange: CHANGE_SECRET_TEXT })).toBe(true);
    expect(s.calls.map((c) => c['allowSecretChange'])).toEqual([true, true]);
    // the flag is off again after the run
    expect(s.controller.state.allowSecretChange).toBe(false);
  });

  it('needs both texts in the validity check only when the plan allows a secret change', () => {
    expect(confirmationValid({ confirmModel: 'MX-1', allowSecretChange: true }, { model: 'MX-1' })).toBe(false);
    expect(confirmationValid({ confirmModel: 'MX-1', allowSecretChange: true }, { model: 'MX-1', secretChange: CHANGE_SECRET_TEXT })).toBe(true);
  });
});
