// @vitest-environment jsdom
// Integration tier: the whole App over the real rigpack-js (built from the test product) and the shared conformance corpus. The
// edit flows run on the step 1 edit cases of both synthetic packs; the read flow runs on the fake radios of the test module.
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/svelte';
import { readdirSync } from 'node:fs';
import path from 'node:path';
import { afterEach, describe, expect, it } from 'vitest';
import App from '../../src/App.svelte';
import DiffView from '../../src/components/DiffView.svelte';
import { createSession } from '../../src/logic/session.js';
import type { Session } from '../../src/logic/session.js';
import type { RadioInfo } from 'rigpack-js';
import * as rigpack from 'rigpack-js';
import {
  PACKS,
  api,
  baseOf,
  bluetoothTransport,
  editCase,
  expectedOf,
  fakeTransport,
  hex,
  memoryPlatform,
  packOfRadio,
  readBytes,
  readJson,
  sessionImage,
  tempDir,
} from './support.js';
import type { ApiEditCase, MemoryPlatform, Pack } from './support.js';

afterEach(cleanup);

const CHANNEL_CASE = 'set_in_place';
const SETTING_CASE: Record<Pack, string> = { toyclone: 'setting_range', toypacket: 'setting_enum' };

type ChannelCall = Extract<ApiEditCase['call'], { fn: 'channels_set' }>;
type SettingCall = Extract<ApiEditCase['call'], { fn: 'settings_set' }>;

/** Mount the App with the real API object and open the base file of a case through the in-memory Platform. */
async function openBase(c: ApiEditCase): Promise<{ platform: MemoryPlatform; session: Session }> {
  const platform = memoryPlatform({ files: [{ name: path.basename(c.base), bytes: baseOf(c) }] });
  const session = createSession(api);
  render(App, { props: { api, platform, session } });
  await fireEvent.click(screen.getByRole('button', { name: 'Open…' }));
  await screen.findByRole('heading', { name: 'Findings' });
  return { platform, session };
}

const tab = (name: string) => fireEvent.click(screen.getByRole('button', { name }));

/** Set a control (an input or a select) found by its label. */
async function setControl(label: string, value: unknown): Promise<void> {
  const span = Array.from(document.querySelectorAll('.field .label')).find((s) => s.textContent === label);
  const control = span?.parentElement?.querySelector('input, select');
  if (!control) throw new Error(`no control for ${label}`);
  if (control instanceof HTMLSelectElement) await fireEvent.change(control, { target: { value: String(value) } });
  else await fireEvent.input(control, { target: { value: String(value) } });
}

/** Edit the case's channel through the grid: pick the list, pick the entry by its slot, change the fields, apply. */
async function editChannel(session: Session, call: ChannelCall): Promise<void> {
  await tab('Channels');
  const select = document.querySelectorAll('select')[0];
  if (!select) throw new Error('no list select');
  await fireEvent.change(select, { target: { value: call.list } });
  const got = rigpack.channelsGet(session.state.document!, call.list, { template: session.state.source!.bytes });
  const position = got.entries.findIndex((e) => (e as { slot?: number }).slot === call.slot);
  expect(position).toBeGreaterThanOrEqual(0);
  const rows = screen.getAllByRole('row').slice(1);
  await fireEvent.click(rows[position]!);
  for (const [key, value] of Object.entries(call.values)) await setControl(key, value);
  await fireEvent.click(screen.getByRole('button', { name: 'Apply' }));
}

/** Edit the case's setting through the form. */
async function editSetting(call: SettingCall): Promise<void> {
  await tab('Settings');
  const control = document.getElementById(`s-${call.setting}`);
  if (!control) throw new Error(`no control for ${call.setting}`);
  await fireEvent.change(control, { target: { value: String(call.value) } });
}

describe.each(PACKS)('%s: the edit cases through the UI', (pack) => {
  it('a channel edit through the grid, saved, gives the expected image of the case', async () => {
    const c = editCase(pack, CHANNEL_CASE);
    const { platform, session } = await openBase(c);
    await editChannel(session, c.call as ChannelCall);
    expect(session.state.error).toBeNull();
    expect(session.state.dirty).toBe(true);
    expect(screen.getByText('edited')).toBeTruthy();
    await fireEvent.click(screen.getByRole('button', { name: 'Save edited file…' }));
    await waitFor(() => expect(platform.saved).toHaveLength(1));
    await waitFor(() => expect(screen.queryByText('edited')).toBeNull());
    expect(session.state.dirty).toBe(false);
    const saved = platform.saved[0]!;
    expect(saved.suggestedName).not.toBe(path.basename(c.base));
    expect(hex(saved.data as Uint8Array)).toBe(hex(expectedOf(c)));
  });

  it('a setting edit through the form, saved, gives the expected image of the case', async () => {
    const c = editCase(pack, SETTING_CASE[pack]);
    const { platform, session } = await openBase(c);
    await editSetting(c.call as SettingCall);
    expect(session.state.error).toBeNull();
    await fireEvent.click(screen.getByRole('button', { name: 'Save edited file…' }));
    await waitFor(() => expect(platform.saved).toHaveLength(1));
    expect(hex(platform.saved[0]!.data as Uint8Array)).toBe(hex(expectedOf(c)));
  });

  it('both edits, exported as JSON and YAML, equal what rigpack-js returns for the same edits called directly', async () => {
    const channel = editCase(pack, CHANNEL_CASE);
    const setting = editCase(pack, SETTING_CASE[pack]);
    expect(setting.base).toBe(channel.base);
    const { platform, session } = await openBase(channel);
    await editChannel(session, channel.call as ChannelCall);
    await editSetting(setting.call as SettingCall);
    await tab('Export / import');
    await fireEvent.click(screen.getByRole('button', { name: 'Save as JSON…' }));
    await fireEvent.click(screen.getByRole('button', { name: 'Save as YAML…' }));
    await waitFor(() => expect(platform.saved).toHaveLength(2));

    const base = baseOf(channel);
    const c = channel.call as ChannelCall;
    const s = setting.call as SettingCall;
    let doc = rigpack.exportDocument(base, { lossless: true });
    doc = rigpack.channelsSet(doc, c.list, c.slot, c.values, { template: base }).document!;
    doc = rigpack.settingsSet(doc, s.setting, s.value, { template: base }).document!;
    expect(JSON.parse(String(platform.saved[0]!.data))).toEqual(JSON.parse(JSON.stringify(doc)));
    expect(platform.saved[1]!.data).toBe(rigpack.documentToYaml(doc));
  });
});

describe('a secret setting in the Settings view', () => {
  it('shows lock_code as redacted with no enabled control and none of the secret values of the file, other settings keep their controls', async () => {
    const name = 'image_a_basic.tcimg';
    const secrets = readJson<{ secrets: Record<string, unknown> }>('toyclone', 'files', 'image_a_basic.secrets.json').secrets;
    const platform = memoryPlatform({ files: [{ name, bytes: readBytes('toyclone', 'files', name) }] });
    const session = createSession(api);
    render(App, { props: { api, platform, session } });
    await fireEvent.click(screen.getByRole('button', { name: 'Open…' }));
    await screen.findByRole('heading', { name: 'Findings' });
    await tab('Settings');
    const root = document.body;
    expect(root.textContent).not.toContain('[object Object]');
    const lock = document.getElementById('s-lock_code');
    expect(lock).not.toBeNull();
    expect(lock!.textContent).toBe('redacted');
    expect(document.querySelector('input#s-lock_code, select#s-lock_code')).toBeNull();
    for (const value of Object.values(secrets)) expect(root.textContent).not.toContain(String(value));
    const others = Array.from(document.querySelectorAll('.setting input:not(:disabled), .setting select:not(:disabled)'));
    expect(others.length).toBeGreaterThan(0);
    expect(others.every((el) => el.id !== 's-lock_code')).toBe(true);
  });
});

describe.each(PACKS)('%s: the read panel over the fake radio', (pack) => {
  it('reads the expected image through the Platform transport, with a backup under the temporary folder, and opens it with findings first', async () => {
    const expected = readBytes(sessionImage(pack, 'success'));
    const backup = path.join(tempDir(), 'backups');
    const platform = memoryPlatform({ transport: (radio: RadioInfo) => fakeTransport(packOfRadio(radio), 'success'), backup });
    const session = createSession(api);
    render(App, { props: { api, platform, session } });
    // the API object has `write`, and the App still shows no control that names a write or a live run
    expect(api.write).toBeTypeOf('function');
    expect(screen.queryByRole('button', { name: /write|live/i })).toBeNull();

    await fireEvent.click(screen.getByRole('button', { name: 'Read from a radio…' }));
    const radio = api.radios().find((r) => packOfRadio(r) === pack);
    if (!radio) throw new Error(`no radio for ${pack}`);
    const model = rigpack.detect(expected).model as string;
    const [radioSelect, modelSelect] = Array.from(document.querySelectorAll('select'));
    await fireEvent.change(radioSelect!, { target: { value: radio.id } });
    await fireEvent.change(document.querySelectorAll('select')[1] ?? modelSelect!, { target: { value: model } });
    await fireEvent.click(screen.getByRole('button', { name: /Read from the radio/ }));

    await screen.findByRole('heading', { name: 'Findings' });
    // the image the same fake radio gives when read straight through rigpack-js
    const direct = await api.read({
      radio: radio.id,
      model,
      transport: fakeTransport(pack, 'success'),
      backup: { dir: path.join(tempDir(), 'direct') },
    });
    expect(hex(session.state.source!.bytes)).toBe(hex(direct.image));
    expect(platform.transports).toBe(1);
    expect(platform.saved).toEqual([]);
    expect(readdirSync(backup)).toHaveLength(2);
    expect(screen.getByRole('button', { name: 'Findings' }).getAttribute('aria-current')).toBe('page');
  });
});

describe('the Bluetooth entry of the picker', () => {
  afterEach(cleanup);

  it('identifies toypacket over webBluetooth', async () => {
    const ways: unknown[] = [];
    const platform = memoryPlatform({
      transport: (radio, way) => {
        ways.push(way);
        return bluetoothTransport(radio, 'identify');
      },
    });
    render(App, { props: { api, platform, session: createSession(api) } });
    await fireEvent.click(screen.getByRole('button', { name: 'Read from a radio…' }));
    const radio = api.radios().find((r) => packOfRadio(r) === 'toypacket');
    if (!radio) throw new Error('no radio for toypacket');
    const picker = document.body.querySelectorAll('select')[0]!;
    const entry = Array.from(picker.options).find((o) => o.textContent === `${radio.name} (Bluetooth)`);
    if (!entry) throw new Error('no Bluetooth entry');
    await fireEvent.change(picker, { target: { value: entry.value } });
    await fireEvent.click(screen.getByRole('button', { name: 'Identify' }));
    await waitFor(() => expect(document.body.querySelector('code.json')?.textContent).toContain('identify'));
    expect(ways).toEqual(['bluetooth']);
    expect(screen.queryByRole('alert')).toBeNull();
  });
});

describe('Compare: a secret that differs', () => {
  it('shows the placeholder and the word changed in the lock code row, and no value', async () => {
    const files = [{ name: 'image_a_full.tcimg', bytes: readBytes('toyclone', 'files', 'image_a_full.tcimg') }];
    const platform = memoryPlatform({ files });
    const session = createSession(api);
    expect(session.open('image_a_basic.tcimg', readBytes('toyclone', 'files', 'image_a_basic.tcimg'))).toBe(true);
    const view = render(DiffView, { props: { st: session.state, session, platform } });
    await fireEvent.click(screen.getByRole('button', { name: /Compare with another file/ }));
    await waitFor(() => expect(session.state.diff).not.toBeNull());
    await view.rerender({ st: session.state, session, platform });
    const row = Array.from(document.querySelectorAll('tbody tr')).find((r) => r.textContent?.includes('settings.lock_code'));
    expect(row).toBeTruthy();
    const cells = Array.from(row?.querySelectorAll('td') ?? []).map((c) => c.textContent);
    expect(cells.slice(1)).toEqual(['redacted', 'redacted', 'changed']);
    const text = document.body.textContent ?? '';
    expect(text).not.toContain('1234');
    expect(text).not.toContain('1111');
    expect(text).not.toContain('"redacted"');
  });
});
