// @vitest-environment jsdom
// Integration tier: the write panel of the advanced shell over the built rigpack-js (the test product's session core) and the
// conformance fake radios (SPEC R15, R16, R10, G3; ADR 0044). Only synthetic data. A refusal before the write asserts that no
// write-path frame was sent; `backup-dir-missing`, `plan-differs` and `secret-missing` also assert zero opens and zero frames.
import { cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/svelte';
import { existsSync, readdirSync } from 'node:fs';
import path from 'node:path';
import { afterEach, describe, expect, it } from 'vitest';
import type { BackupOption, WriteOptions } from 'rigpack-js';
import AdvancedShell from '../../src/shells/AdvancedShell.svelte';
import { createSession } from '../../src/logic/session.js';
import { createWriteController } from '../../src/logic/write.js';
import { entriesOf } from '../../src/logic/radio.js';
import type { RigpackApi } from '../../src/logic/platform.js';
import { PACKS, api, fakeTransport, memoryPlatform, packOfRadio, readBytes, readJson, tempDir } from './support.js';
import type { FakeTransport, Pack } from './support.js';

afterEach(cleanup);

// the pump of the core runs at the pace of the fake radio's clock: give a run time
const LONG = { timeout: 30_000 };
const nav = () => screen.getByRole('navigation', { name: 'Sections' });

/** The image the first session of a scenario writes, a corpus path. */
function imagePath(pack: Pack, scenario: string): string {
  const meta = readJson<{ driver: { image?: string; write_image?: string } }>(pack, 'driver', scenario, '01-backup.json').driver;
  return meta.image ?? meta.write_image ?? '';
}
const imageOf = (pack: Pack, scenario: string): Uint8Array => readBytes(...imagePath(pack, scenario).split('/'));

const entryOf = (pack: Pack) => {
  const e = entriesOf(api.radios()).find((x) => packOfRadio(x.radio) === pack && x.way !== 'bluetooth');
  if (!e) throw new Error(`no radio entry for ${pack}`);
  return e;
};

interface Rig {
  pack: Pack;
  session: ReturnType<typeof createSession>;
  transport: FakeTransport;
  calls: WriteOptions[];
  dir: string;
}

/** The advanced shell over the real API object (its `write` recorded), a file opened, and a fake radio that replays `scenario`. */
async function mountShell(
  pack: Pack,
  scenario: string,
  options: { backup?: BackupOption | null; image?: Uint8Array; over?: Partial<RigpackApi>; session?: ReturnType<typeof createSession> } = {},
): Promise<Rig> {
  const dir = path.join(tempDir(), 'backups');
  const transport = fakeTransport(pack, scenario, dir);
  const calls: WriteOptions[] = [];
  const recorded: RigpackApi = {
    ...api,
    write: (o) => {
      calls.push(o);
      return api.write!(o);
    },
    ...options.over,
  };
  const platform = memoryPlatform({ transport: () => transport });
  if (options.backup !== null) platform.backup = options.backup ?? { dir };
  const session = options.session ?? createSession(recorded);
  expect(session.open(`made.${pack}`, options.image ?? imageOf(pack, scenario))).toBe(true);
  render(AdvancedShell, { props: { api: recorded, platform, session } });
  await fireEvent.click(within(nav()).getByRole('button', { name: 'Write' }));
  await fireEvent.change(screen.getByLabelText('Radio'), { target: { value: entryOf(pack).key } });
  return { pack, session, transport, calls, dir };
}

const dryRun = () => fireEvent.click(screen.getByRole('button', { name: 'Dry run' }));
const modelOfPlan = async () => (await screen.findByRole('region', { name: 'Plan' }, LONG)).querySelector('[data-field="model"]')!.textContent ?? '';
async function confirmAndWrite(): Promise<void> {
  const model = await modelOfPlan();
  await fireEvent.input(screen.getByLabelText(/Type the model name/), { target: { value: model } });
  await fireEvent.click(screen.getByRole('button', { name: 'Write to the radio' }));
}
const failure = async () => (await screen.findByRole('region', { name: 'Failure' }, LONG)).textContent ?? '';
const files = (dir: string): string[] => (existsSync(dir) ? readdirSync(dir) : []);

describe.each(PACKS)('%s: a write through the panel', (pack) => {
  it('plans, confirms and writes: the digest of the live call is the one of the dry run, and the backup is stored first', async () => {
    const rig = await mountShell(pack, 'success');
    await dryRun();
    const plan = await screen.findByRole('region', { name: 'Plan' }, LONG);
    expect(plan.textContent).toContain(String(imageOf(pack, 'success').length));
    // a dry run opens no link, sends no frame and stores no file
    expect(rig.transport.fake.opens()).toBe(0);
    expect(rig.transport.sentPaths()).toEqual([]);
    expect(files(rig.dir)).toEqual([]);
    expect(rig.calls).toHaveLength(1);
    expect('live' in rig.calls[0]!).toBe(false);
    await confirmAndWrite();
    await waitFor(() => expect(screen.queryByRole('region', { name: 'Result' }) ?? screen.queryByRole('region', { name: 'Failure' })).not.toBeNull(), LONG);
    expect(screen.queryByRole('region', { name: 'Failure' })?.textContent ?? '').toBe('');
    const result = await screen.findByRole('region', { name: 'Result' }, LONG);
    expect(result.textContent).toContain('Write and read-back matched');
    expect(rig.calls).toHaveLength(2);
    const digest = rig.calls[1]!.expectedPlan;
    expect(digest).toMatch(/^[0-9a-f]{64}$/);
    // the dry run's digest, asked again from the core for the same options, is the one the live call carried
    const again = await api.write!({ ...rig.calls[0]!, transport: fakeTransport(pack, 'success') });
    expect((again as unknown as { plan_digest: string }).plan_digest).toBe(digest);
    expect(rig.transport.filesAtFirstWrite?.length ?? 0).toBeGreaterThan(0);
    expect(rig.transport.sentPaths()).toContain('write');
    expect(result.querySelector('[data-field="backup"]')?.textContent).toContain(rig.dir);
    // the progress reports came in the core's order
    const steps = Array.from(screen.getByRole('region', { name: 'Progress' }).querySelectorAll('li')).map((li) => li.textContent ?? '');
    expect(steps.length).toBeGreaterThan(0);
    expect(steps[0]).toMatch(/^[a-z-]+: /);
  });

  it('ends with plan-differs for an image that changed after the dry run when the UI missed it: zero opens, zero frames, no file', async () => {
    const dir = path.join(tempDir(), 'backups');
    const transport = fakeTransport(pack, 'success', dir);
    const session = createSession(api);
    session.open(`made.${pack}`, imageOf(pack, 'success'));
    // a session that does not tell the controller about later changes: the core's check is the only one left
    const blind = new Proxy(session, { get: (t, k) => (k === 'subscribe' ? (run: (v: unknown) => void) => (run(t.state), () => undefined) : (t as never)[k]) });
    const platform = memoryPlatform({ transport: () => transport });
    platform.backup = { dir };
    const controller = createWriteController(api, platform, blind)!;
    controller.setEntry(entryOf(pack).key);
    expect(await controller.dryRun()).toBe(true);
    const lists = session.lists();
    const call = (() => {
      const got = session.channels(lists[0]!.list);
      const first = got.ok ? (got.value.entries[0] as { slot: number }) : { slot: 0 };
      return { list: lists[0]!.list, slot: first.slot, column: got.ok ? got.value.columns.find((c) => !c.read_only && c.type !== 'bool')?.key ?? '' : '' };
    })();
    const before = session.state.document;
    // an edit of the working document: the image of the live call differs from the confirmed plan
    const edit = readJson<{ call: { fn: string; list: string; slot: number; values: Record<string, unknown> } }>(pack, 'api_edits', 'set_in_place.json').call;
    expect(session.setChannel(edit.list, edit.slot, edit.values), session.state.error ?? call.column).toBe(true);
    expect(session.state.document).not.toBe(before);
    expect(controller.state.plan).not.toBeNull();
    expect(await controller.live({ model: controller.state.confirmModel ?? '' })).toBe(false);
    expect(controller.state.failure).toMatchObject({ code: 'plan-differs', radio: 'not-changed' });
    expect(transport.fake.opens()).toBe(0);
    expect(transport.sentPaths()).toEqual([]);
    expect(files(dir)).toEqual([]);
  });

  it('ends with plan-differs for a write option that changed after the dry run when the UI missed it', async () => {
    const dir = path.join(tempDir(), 'backups');
    const transport = fakeTransport(pack, 'success', dir);
    const session = createSession(api);
    session.open(`made.${pack}`, imageOf(pack, 'success'));
    const platform = memoryPlatform({ transport: () => transport });
    platform.backup = { dir };
    const controller = createWriteController(api, platform, session)!;
    controller.setEntry(entryOf(pack).key);
    expect(await controller.dryRun()).toBe(true);
    // set the option past the controller's own drop of the plan (the private store), as a missed invalidation would
    const store = (controller as unknown as { store: { set(v: unknown): void } }).store;
    store.set({ ...controller.state, allowSecretChange: true });
    expect(controller.state.plan).not.toBeNull();
    expect(await controller.live({ model: controller.state.confirmModel ?? '', secretChange: 'change secret' })).toBe(false);
    expect(controller.state.failure).toMatchObject({ code: 'plan-differs', radio: 'not-changed' });
    expect(transport.fake.opens()).toBe(0);
    expect(transport.sentPaths()).toEqual([]);
    expect(files(dir)).toEqual([]);
  });

  it('ends with backup-dir-missing without a usable folder: zero opens, zero frames', async () => {
    const rig = await mountShell(pack, 'success', { backup: { download: true } });
    await dryRun();
    await confirmAndWrite();
    expect(await failure()).toContain('backup-dir-missing');
    expect(screen.getByRole('region', { name: 'Failure' }).textContent).toContain('The radio was not changed');
    expect(rig.transport.fake.opens()).toBe(0);
    expect(rig.transport.sentPaths()).toEqual([]);
  });

  it('drops the plan after an edit: a new live start makes no call and the fake radio sees nothing', async () => {
    const rig = await mountShell(pack, 'success');
    await dryRun();
    await screen.findByRole('region', { name: 'Plan' }, LONG);
    const edit = readJson<{ call: { list: string; slot: number; values: Record<string, unknown> } }>(pack, 'api_edits', 'set_in_place.json').call;
    expect(rig.session.setChannel(edit.list, edit.slot, edit.values)).toBe(true);
    await waitFor(() => expect(screen.queryByRole('region', { name: 'Plan' })).toBeNull());
    expect(screen.queryByRole('button', { name: 'Write to the radio' })).toBeNull();
    expect(rig.calls).toHaveLength(1);
    expect(rig.transport.fake.opens()).toBe(0);
    expect(rig.transport.sentPaths()).toEqual([]);
  });
});

describe('toyclone: refusals and failures of the real core, shown through the panel', () => {
  const REFUSALS: Array<[string, string]> = [
    ['model_mismatch', 'model-mismatch'],
    ['size_mismatch', 'size-mismatch'],
    ['firmware_mismatch', 'firmware-mismatch'],
    ['variant_unconfirmed', 'variant-confirmation-required'],
    ['secret_refused', 'secret-differs'],
  ];

  it.each(REFUSALS)('%s ends with %s, the radio is not changed and no write-path frame is sent', async (scenario, code) => {
    const rig = await mountShell('toyclone', scenario);
    await dryRun();
    await confirmAndWrite();
    const text = await failure();
    expect(text).toContain(code);
    expect(text).toContain('The radio was not changed');
    expect(rig.transport.sentPaths()).not.toContain('write');
    expect(rig.transport.filesAtFirstWrite).toBeUndefined();
    // the only way on is a new dry run
    expect(screen.queryByRole('button', { name: 'Write to the radio' })).toBeNull();
  });

  it('secret-differs shows no byte value of the secret', async () => {
    await mountShell('toyclone', 'secret_refused');
    await dryRun();
    await confirmAndWrite();
    const text = await failure();
    const values = Object.values(readJson<{ secrets: Record<string, unknown> }>('toyclone', 'files', 'image_a_basic.secrets.json').secrets).map(String);
    for (const v of values) expect(text).not.toContain(v);
  });

  it('read-back differences end with readback-mismatch: the radio changed, and the backup folder is named', async () => {
    const rig = await mountShell('toyclone', 'read_back_mismatch');
    await dryRun();
    await confirmAndWrite();
    const text = await failure();
    expect(text).toContain('readback-mismatch');
    expect(text).toContain('The radio was changed');
    expect(text).toContain(rig.dir);
  });

  it('a disconnect during the write ends with write-disconnected: not known, the backup folder is named', async () => {
    const rig = await mountShell('toyclone', 'disconnect_during_write');
    await dryRun();
    await confirmAndWrite();
    const text = await failure();
    expect(text).toContain('write-disconnected');
    expect(text).toContain('not known whether the radio was changed');
    expect(text).toContain(rig.dir);
  });

  it('an image the radio already holds ends as unchanged', async () => {
    const rig = await mountShell('toyclone', 'unchanged');
    await dryRun();
    await confirmAndWrite();
    const result = await screen.findByRole('region', { name: 'Result' }, LONG);
    expect(result.textContent).toContain('already had this image');
    expect(rig.transport.sentPaths()).not.toContain('write');
  });

  // the core's own policy-refused: a deleted slot changes the bitmap, which is outside the writable ranges of the pack
  it('policy-refused comes from the real core for an edit outside the writable ranges: the radio was not changed, no write frame', async () => {
    const rig = await mountShell('toyclone', 'success');
    expect(rig.session.deleteChannels('tc.channels', [1, 3]), rig.session.state.error ?? '').toBe(true);
    await dryRun();
    await confirmAndWrite();
    const text = await failure();
    expect(text).toContain('policy-refused');
    expect(text).toContain('The radio was not changed');
    expect(rig.transport.sentPaths()).not.toContain('write');
  });

  // no driver scenario gives a gate refusal for an image write through this panel: this one code is injected at the API boundary
  it('gate-refused, injected at the API boundary, is shown with its code and text', async () => {
    const over: Partial<RigpackApi> = {
      write: async (o) => {
        if (o.live === true) throw Object.assign(new Error('made-up core text gate-refused'), { name: 'RigpackError', kind: 'driver', code: 'gate-refused' });
        return api.write!(o);
      },
    };
    await mountShell('toyclone', 'success', { over });
    await dryRun();
    await confirmAndWrite();
    const text = await failure();
    expect(text).toContain('gate-refused');
    expect(text).toContain('made-up core text gate-refused');
    expect(text).toContain('not known whether');
  });
});

describe('toypacket: the per-run secret over the locked image', () => {
  const SECRET = 'q7z9';
  const HEX = Buffer.from(SECRET).toString('hex');
  const locked = (): Uint8Array => readBytes('toypacket', 'unlock', 'radio_locked.tpimg');
  // the locked test image has a check finding by design (an unknown firmware version), which the core's build refuses unless it
  // is forced: the test forces it at the API boundary, so that the write path of the secret is reached
  const forced: Partial<RigpackApi> = { build: (doc, options) => api.build(doc, { ...(options ?? {}), force: true }) };

  it('ends with secret-missing without a secret: zero opens, zero frames', async () => {
    const rig = await mountShell('toypacket', 'success', { image: locked(), over: forced });
    await dryRun();
    expect(await failure()).toContain('secret-missing');
    expect(rig.transport.fake.opens()).toBe(0);
    expect(rig.transport.sentPaths()).toEqual([]);
  });

  it('plans with the secret, asks for it again at the live run, and keeps the value out of the page, the state and the later calls', async () => {
    const rig = await mountShell('toypacket', 'success', { image: locked(), over: forced });
    const field = screen.getByLabelText('Secret of this run') as HTMLInputElement;
    await fireEvent.input(field, { target: { value: SECRET } });
    await dryRun();
    await screen.findByRole('region', { name: 'Plan' }, LONG);
    expect(field.value).toBe('');
    expect(rig.calls[0]!.secret).toBe(SECRET);
    // the live run without the secret: the core answers secret-missing before anything opens
    await confirmAndWrite();
    expect(await failure()).toContain('secret-missing');
    expect(rig.calls).toHaveLength(2);
    expect('secret' in rig.calls[1]!).toBe(false);
    expect(rig.transport.fake.opens()).toBe(0);
    expect(rig.transport.sentPaths()).toEqual([]);
    const everything = [document.body.innerHTML, document.body.textContent ?? '', JSON.stringify(rig.session.state), JSON.stringify(rig.session.state.log)].join('\n').toLowerCase();
    expect(everything).not.toContain(SECRET);
    expect(everything).not.toContain(HEX);
    expect(JSON.stringify(Object.keys(localStorage))).not.toContain(SECRET);
    expect(JSON.stringify(Object.keys(sessionStorage))).not.toContain(SECRET);
  });
});
