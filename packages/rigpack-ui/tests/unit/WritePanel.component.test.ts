// @vitest-environment jsdom
// The write panel over a fake API object (unit tier): the flow of ADR 0044 as the user sees it, with the shell's wiring.
import { cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/svelte';
import { afterEach, describe, expect, it } from 'vitest';
import WritePanel from '../../src/components/WritePanel.svelte';
import AdvancedShell from '../../src/shells/AdvancedShell.svelte';
import { createSession } from '../../src/logic/session.js';
import { createWriteController } from '../../src/logic/write.js';
import { fakeApi, fakePlatform, file } from './support.js';

afterEach(cleanup);

const DIGEST = 'e'.repeat(64);
const PLAN = {
  kind: 'dry-run',
  events: [],
  identity: { model: 'MX-1', firmware: '1.0', size: 18 },
  image_size: 18,
  sessions: [
    { name: 'backup', path: 'read', read_blocks: 2, write_blocks: 0 },
    { name: 'write', path: 'write', read_blocks: 0, write_blocks: 2 },
  ],
  missing: ['made-up precondition'],
  model_status: 'unverified',
  secret_views: [{ key: 'lock', ranges: [{ offset: 4, size: 2 }] }],
  allow_secret_change: false,
  plan_digest: DIGEST,
};
const WRITTEN = { kind: 'written', identity: PLAN.identity, backup: 'made-up-backup-file', sha256: 'a'.repeat(64), blocks_written: 2 };

class DriverError extends Error {
  override name = 'RigpackError';
  readonly kind = 'driver';
  constructor(readonly code: string, message: string) {
    super(message);
  }
}

type Call = Record<string, unknown>;

function mount(over: { answer?: (o: Call) => unknown; platform?: Parameters<typeof fakePlatform>[0]; requestBackup?: () => Promise<unknown>; blocked?: boolean } = {}) {
  const calls: Call[] = [];
  const api = fakeApi({
    write: async (o) => {
      calls.push(o as Call);
      if (over.answer) return over.answer(o as Call);
      return (o as Call)['live'] === true ? WRITTEN : PLAN;
    },
  });
  const platform = fakePlatform(over.platform);
  if (over.requestBackup) platform.requestBackup = over.requestBackup as never;
  const session = createSession(api);
  session.open('made.bin', file('made.bin').bytes);
  const controller = createWriteController(api, platform, session)!;
  const view = render(WritePanel, { props: { st: session.state, platform, controller, blocked: over.blocked ?? false } });
  return { calls, api, platform, session, controller, view };
}

const dry = () => screen.getByRole('button', { name: 'Dry run' }) as HTMLButtonElement;
const liveButton = () => screen.getByRole('button', { name: 'Write to the radio' }) as HTMLButtonElement;
const typeModel = (text: string) => fireEvent.input(screen.getByLabelText(/Type the model name/), { target: { value: text } });
const planned = async () => {
  await fireEvent.click(dry());
  await screen.findByRole('region', { name: 'Plan' });
};

describe('WritePanel', () => {
  it('shows the plan of the core: identity, sizes, sessions in order, missing preconditions, model status and secret views', async () => {
    mount();
    await planned();
    const plan = screen.getByRole('region', { name: 'Plan' });
    const text = plan.textContent ?? '';
    expect(text).toContain('MX-1');
    expect(text).toContain('1.0');
    expect(text).toContain('unverified');
    expect(text).toContain('made-up precondition');
    expect(text).toContain('lock: 2 bytes at 4');
    const sessions = Array.from(plan.querySelectorAll('[data-field="sessions"] li')).map((li) => li.textContent);
    expect(sessions).toEqual(['backup (read): 2 read blocks, 0 write blocks', 'write (write): 0 read blocks, 2 write blocks']);
  });

  it('keeps the live control disabled until the typed text equals the model name exactly', async () => {
    const { calls } = mount();
    await planned();
    expect(liveButton().disabled).toBe(true);
    for (const bad of ['mx-1', 'MX-1 ', 'MX']) {
      await typeModel(bad);
      expect(liveButton().disabled).toBe(true);
    }
    await typeModel('MX-1');
    expect(liveButton().disabled).toBe(false);
    expect(calls).toHaveLength(1);
  });

  it('runs the live write with the digest of the plan and shows the result, then needs a new dry run', async () => {
    const { calls } = mount();
    await planned();
    await typeModel('MX-1');
    await fireEvent.click(liveButton());
    const result = await screen.findByRole('region', { name: 'Result' });
    expect(result.textContent).toContain('Write and read-back matched');
    expect(result.textContent).toContain('made-up-backup-file');
    expect(result.textContent).toContain('a'.repeat(64));
    expect(calls[1]).toMatchObject({ live: true, expectedPlan: DIGEST });
    expect(screen.queryByRole('region', { name: 'Plan' })).toBeNull();
    expect(screen.queryByRole('button', { name: 'Write to the radio' })).toBeNull();
    expect(dry().disabled).toBe(false);
  });

  it('shows an unchanged result', async () => {
    mount({ answer: (o) => (o['live'] === true ? { kind: 'unchanged', identity: PLAN.identity, backup: 'made-up-backup-file', sha256: 'b'.repeat(64) } : PLAN) });
    await planned();
    await typeModel('MX-1');
    await fireEvent.click(liveButton());
    const result = await screen.findByRole('region', { name: 'Result' });
    expect(result.textContent).toContain('already had this image');
    expect(result.textContent).toContain('made-up-backup-file');
  });

  it('shows a failure with its code, the core text, the state of the radio and the backup folder', async () => {
    mount({ answer: (o) => { if (o['live'] === true) throw new DriverError('write-disconnected', 'made-up core text'); return PLAN; }, platform: { backup: { dir: 'made-up-dir' } } });
    await planned();
    await typeModel('MX-1');
    await fireEvent.click(liveButton());
    const failure = await screen.findByRole('region', { name: 'Failure' });
    expect(failure.textContent).toContain('write-disconnected');
    expect(failure.textContent).toContain('made-up core text');
    expect(failure.textContent).toContain('not known whether the radio was changed');
    expect(failure.textContent).toContain('made-up-dir');
    expect(failure.textContent).toContain('only way on is a new dry run');
    expect(screen.queryByRole('button', { name: 'Write to the radio' })).toBeNull();
  });

  it('drops the plan and the typed text when the document changes, and does not bring them back', async () => {
    const { session } = mount();
    await planned();
    await typeModel('MX-1');
    session.setChannel('madeup.list_a', 0, { label: 'x' });
    await waitFor(() => expect(screen.queryByRole('region', { name: 'Plan' })).toBeNull());
    expect(screen.getByRole('status').textContent).toContain('dropped');
    session.undo();
    expect(screen.queryByRole('region', { name: 'Plan' })).toBeNull();
    await planned();
    expect((screen.getByLabelText(/Type the model name/) as HTMLInputElement).value).toBe('');
  });

  it('has a masked secret field without autofill that is empty once a run starts', async () => {
    const { calls } = mount();
    const field = screen.getByLabelText('Secret of this run') as HTMLInputElement;
    expect(field.type).toBe('password');
    expect(field.getAttribute('autocomplete')).toBe('off');
    await fireEvent.input(field, { target: { value: 'made-up-secret' } });
    await fireEvent.click(dry());
    await screen.findByRole('region', { name: 'Plan' });
    expect(field.value).toBe('');
    expect(calls[0]!['secret']).toBe('made-up-secret');
    expect(document.body.innerHTML).not.toContain('made-up-secret');
  });

  it('asks for the separate text for a secret change, and one text never stands for the other', async () => {
    const { calls } = mount({ answer: (o) => (o['live'] === true ? WRITTEN : { ...PLAN, allow_secret_change: true }) });
    await fireEvent.click(screen.getByLabelText('Allow a change of secret bytes'));
    await planned();
    const secretText = screen.getByLabelText(/Type change secret/);
    await typeModel('MX-1');
    expect(liveButton().disabled).toBe(true);
    await fireEvent.input(secretText, { target: { value: 'MX-1' } });
    expect(liveButton().disabled).toBe(true);
    await fireEvent.input(secretText, { target: { value: 'change secret' } });
    expect(liveButton().disabled).toBe(false);
    await fireEvent.click(liveButton());
    await screen.findByRole('region', { name: 'Result' });
    expect(calls.map((c) => c['allowSecretChange'])).toEqual([true, true]);
    expect((screen.getByLabelText('Allow a change of secret bytes') as HTMLInputElement).checked).toBe(false);
  });

  it('locks every control while a run is active and while another run of the shell is', async () => {
    let release: () => void = () => undefined;
    const gate = new Promise<void>((resolve) => (release = resolve));
    mount({ answer: async (o) => { if (o['live'] === true) await gate; return o['live'] === true ? WRITTEN : PLAN; } });
    await planned();
    await typeModel('MX-1');
    await fireEvent.click(liveButton());
    await waitFor(() => expect(dry().disabled).toBe(true));
    expect((screen.getByLabelText('Radio') as HTMLSelectElement).disabled).toBe(true);
    expect((screen.getByLabelText('Secret of this run') as HTMLInputElement).disabled).toBe(true);
    release();
    await screen.findByRole('region', { name: 'Result' });
    expect(dry().disabled).toBe(false);
    cleanup();
    mount({ blocked: true });
    expect(dry().disabled).toBe(true);
  });

  it('locks the controls while the folder chooser is open', async () => {
    let release: (v: unknown) => void = () => undefined;
    const pending = new Promise((resolve) => (release = resolve));
    mount({ requestBackup: () => pending });
    await fireEvent.click(screen.getByRole('button', { name: /Choose the backup folder/ }));
    await waitFor(() => expect(dry().disabled).toBe(true));
    expect((screen.getByLabelText('Radio') as HTMLSelectElement).disabled).toBe(true);
    expect((screen.getByRole('button', { name: /Choose the backup folder/ }) as HTMLButtonElement).disabled).toBe(true);
    release(null);
    await waitFor(() => expect(dry().disabled).toBe(false));
  });

  it('asks for the secret again only when the plan was made with one', async () => {
    mount();
    await planned();
    expect(document.querySelector('[data-field="secret-again"]')).toBeNull();
    cleanup();
    mount();
    await fireEvent.input(screen.getByLabelText('Secret of this run'), { target: { value: 'made-up-secret' } });
    await planned();
    expect(document.querySelector('[data-field="secret-again"]')).not.toBeNull();
  });

  it('shows the progress reports in order', async () => {
    mount({ answer: async (o) => {
      if (o['live'] !== true) return PLAN;
      const progress = o['onProgress'] as (p: unknown) => void;
      progress({ session: 'backup', step: 'read', done: 1, total: 2 });
      progress({ session: 'write', step: 'send', done: 0, total: 0 });
      return WRITTEN;
    } });
    await planned();
    await typeModel('MX-1');
    await fireEvent.click(liveButton());
    const steps = await screen.findByRole('region', { name: 'Progress' });
    expect(Array.from(steps.querySelectorAll('li')).map((li) => li.textContent)).toEqual(['backup: read 1 of 2', 'write: send']);
  });

  it('names the backup folder and offers the choice only when the Platform has one', async () => {
    const { calls } = mount({ requestBackup: async () => ({ dir: 'made-up-chosen' }) });
    expect(screen.getByText('no folder chosen')).toBeTruthy();
    await fireEvent.click(screen.getByRole('button', { name: /Choose the backup folder/ }));
    await waitFor(() => expect(screen.getByText('the folder made-up-chosen')).toBeTruthy());
    await planned();
    expect(calls[0]!['backup']).toEqual({ dir: 'made-up-chosen' });
    cleanup();
    mount();
    expect(screen.queryByRole('button', { name: /Choose the backup folder/ })).toBeNull();
  });

  it('shows a dry-run refusal and a message for no plan digest', async () => {
    mount({ answer: () => ({ ...PLAN, plan_digest: undefined }) });
    await fireEvent.click(dry());
    expect((await screen.findByRole('alert')).textContent).toContain('no plan digest');
    expect(screen.queryByRole('button', { name: 'Write to the radio' })).toBeNull();
  });

  it('has no control for the options of the kit', () => {
    mount();
    const text = document.body.textContent ?? '';
    for (const word of [/variant/i, /unverified/i, /clone/i, /restore/i, /all blocks/i, /retry/i]) expect(text).not.toMatch(word);
    expect(screen.queryByRole('button', { name: /Retry|Again/ })).toBeNull();
  });

  it('says so when the product has no radio', () => {
    const api = fakeApi({ radios: () => [], write: async () => PLAN });
    const session = createSession(api);
    session.open('made.bin', file('made.bin').bytes);
    render(WritePanel, { props: { st: session.state, platform: fakePlatform(), controller: createWriteController(api, fakePlatform(), session)! } });
    expect(screen.getByText(/no radio to write to/)).toBeTruthy();
  });
});

describe('the Write section of the advanced shell', () => {
  const nav = () => screen.getByRole('navigation', { name: 'Sections' });
  const status = () => screen.getByRole('status', { name: 'Status' });

  async function shell(over: Parameters<typeof fakeApi>[0]) {
    const api = fakeApi(over);
    const platform = fakePlatform({ files: [file('made.bin')] });
    const session = createSession(api);
    render(AdvancedShell, { props: { api, platform, session } });
    return { api, platform, session };
  }
  const openFile = async (session: ReturnType<typeof createSession>) => {
    await fireEvent.click(within(screen.getByRole('toolbar', { name: 'Actions' })).getByRole('button', { name: 'Open' }));
    await waitFor(() => expect(session.state.source).not.toBeNull());
  };

  it('has a Write entry only with a write function, disabled while no file is open', async () => {
    const { session } = await shell({ write: async () => PLAN });
    const entry = within(nav()).getByRole('button', { name: 'Write' }) as HTMLButtonElement;
    expect(entry.disabled).toBe(true);
    await openFile(session);
    expect(entry.disabled).toBe(false);
    cleanup();
    await shell({});
    expect(within(nav()).queryByRole('button', { name: 'Write' })).toBeNull();
  });

  it('keeps a run going when the view changes and shows its status with texts of its own', async () => {
    let release: () => void = () => undefined;
    const gate = new Promise<void>((resolve) => (release = resolve));
    const { session } = await shell({ write: async (o) => { if ((o as Call)['live'] === true) await gate; return (o as Call)['live'] === true ? WRITTEN : PLAN; } });
    await openFile(session);
    await fireEvent.click(within(nav()).getByRole('button', { name: 'Write' }));
    await planned();
    expect(status().textContent).toContain('Write planned');
    await typeModel('MX-1');
    await fireEvent.click(liveButton());
    await waitFor(() => expect(status().textContent).toContain('Writing'));
    await fireEvent.click(within(nav()).getByRole('button', { name: 'Read' }));
    expect(status().textContent).toContain('Writing');
    // the read controls are locked while the write runs
    expect((screen.getByRole('button', { name: 'Identify' }) as HTMLButtonElement).disabled).toBe(true);
    expect((screen.getByRole('button', { name: /Read from the radio/ }) as HTMLButtonElement).disabled).toBe(true);
    await fireEvent.click(within(nav()).getByRole('button', { name: 'Write' }));
    expect(screen.getByRole('button', { name: 'Dry run' }) && (screen.getByRole('button', { name: 'Dry run' }) as HTMLButtonElement).disabled).toBe(true);
    release();
    await waitFor(() => expect(status().textContent).toContain('Write done'));
    expect(status().textContent).toContain('No radio');
  });

  it('shows a failed run in the status line, and locks the write controls while a read runs', async () => {
    let release: () => void = () => undefined;
    const gate = new Promise<void>((resolve) => (release = resolve));
    const { session } = await shell({
      write: async (o) => { if ((o as Call)['live'] === true) throw new DriverError('io', 'made-up'); return PLAN; },
      read: async () => { await gate; return { kind: 'read', image: new Uint8Array([9, 8, 7, 6]) }; },
    });
    await openFile(session);
    await fireEvent.click(within(nav()).getByRole('button', { name: 'Read' }));
    await fireEvent.click(screen.getByRole('button', { name: /Read from the radio/ }));
    await fireEvent.click(within(nav()).getByRole('button', { name: 'Write' }));
    expect((screen.getByRole('button', { name: 'Dry run' }) as HTMLButtonElement).disabled).toBe(true);
    release();
    await waitFor(() => expect(session.state.source?.name).toBe('made-a-ma1.bin'));
    await fireEvent.click(within(nav()).getByRole('button', { name: 'Write' }));
    await waitFor(() => expect((screen.getByRole('button', { name: 'Dry run' }) as HTMLButtonElement).disabled).toBe(false));
    await planned();
    await typeModel('MX-1');
    await fireEvent.click(liveButton());
    await waitFor(() => expect(status().textContent).toContain('Write failed'));
  });
});
