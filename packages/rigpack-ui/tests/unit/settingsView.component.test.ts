// @vitest-environment jsdom
// The grouped settings form: groups, order, labels, display units, search and contextual help. Everything is made up.
import { cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/svelte';
import { afterEach, describe, expect, it } from 'vitest';
import SettingsForm from '../../src/components/SettingsForm.svelte';
import { settingTarget } from '../../src/logic/findings.js';
import { coerceSetting, formOf, helpOf, searchSettings, settingGroups } from '../../src/logic/settingsForm.js';
import { openSession } from './component-support.js';
import { RULE_SETTINGS, SETTINGS } from './support.js';

afterEach(cleanup);

const GROUPED = [
  { key: 'plain', type: 'u8', choices: null, range: null, unit: null, read_only: false, value: 1 },
  { key: 'second', type: 'u8', choices: null, range: null, unit: null, read_only: false, value: 2, group: 'Made group', order: 2 },
  { key: 'first', type: 'u32', choices: null, range: { min: 1000, max: 30000 }, unit: 'u', read_only: false, value: 12500, group: 'Made group', order: 1, label: 'First thing', display_unit: 'ku', display_format: { divisor: 1000, decimals: 3 } },
  { key: 'code', type: 'bcd_be', choices: null, range: null, unit: null, read_only: false, value: { redacted: true }, group: 'Hidden' },
];
const grouped = { settingsGet: () => ({ pack: 'madeup', setting: null, settings: GROUPED }) };
const fields = formOf({ settings: GROUPED } as never);

describe('settings form logic', () => {
  it('groups in first appearance with Other last, in declared order', () => {
    expect(settingGroups(fields).map((g) => [g.group, g.items.map((f) => f.key)])).toEqual([
      ['Made group', ['first', 'second']],
      ['Hidden', ['code']],
      ['Other', ['plain']],
    ]);
  });

  it('searches the label, the key and the group, every word, and never a value', () => {
    const keys = (q: string) => searchSettings(fields, q).map((f) => f.key);
    expect(keys('  FIRST thing ')).toEqual(['first']);
    expect(keys('made second')).toEqual(['second']);
    expect(keys('other')).toEqual(['plain']);
    expect(keys('redacted')).toEqual([]);
    expect(keys('12500')).toEqual([]);
    expect(keys('')).toHaveLength(4);
  });

  it('takes a number in display units and refuses what is not a whole value in range', () => {
    const first = fields.find((f) => f.key === 'first')!;
    expect(coerceSetting(first, '25')).toEqual({ ok: true, value: 25000 });
    expect(coerceSetting(first, 'abc').ok).toBe(false);
    expect(coerceSetting(first, '1.0000001').ok).toBe(false);
    expect(coerceSetting(first, '31')).toEqual({ ok: false, error: 'at most 30.000' });
  });

  it('gives help from the field data, with no value of a secret', () => {
    expect(helpOf(fields.find((f) => f.key === 'first')!)).toEqual({ heading: 'First thing', key: 'first', group: 'Made group', type: 'u32', lines: ['Range: 1.000 to 30.000 ku.'] });
    expect(helpOf(fields.find((f) => f.key === 'code')!).lines).toEqual(['This setting is secret and is not edited here.']);
    const ruled = formOf({ settings: RULE_SETTINGS } as never);
    expect(helpOf(ruled[0]!).lines.join(' ')).toContain('locked: theme must be dark.');
    expect(helpOf(ruled[1]!).lines.join(' ')).toContain('Choices: light, dark.');
    expect(helpOf(ruled[1]!).lines.join(' ')).toContain('A change sets volume to 8');
    expect(helpOf(ruled[2]!).lines).toContain('This setting is read only.');
    expect(helpOf(formOf({ settings: [{ ...SETTINGS[2], unit: 'u', read_only: false }] } as never)[0]!).lines).toContain('Unit: u.');
  });

  it('finds the setting a finding path names', () => {
    const keys = new Set(['volume']);
    expect(settingTarget('settings.volume', keys)).toBe('volume');
    expect(settingTarget('settings.volume.0', keys)).toBe('volume');
    for (const path of ['settings.none', 'settings', '', 'channels.1.volume']) expect(settingTarget(path, keys)).toBeNull();
  });
});

describe('SettingsForm: groups, display units and search', () => {
  it('shows fieldsets with labels, keeps the ids, and shows each setting once', () => {
    const { session } = openSession(grouped);
    const { container } = render(SettingsForm, { props: { st: session.state, session } });
    expect(screen.getAllByRole('group').map((g) => g.querySelector('legend')?.textContent).filter(Boolean)).toEqual(['Made group', 'Hidden', 'Other']);
    expect((screen.getByLabelText('First thing') as HTMLInputElement).id).toBe('s-first');
    expect((screen.getByLabelText('First thing') as HTMLInputElement).value).toBe('12.500');
    expect(container.querySelectorAll('.setting')).toHaveLength(GROUPED.length);
  });

  it('shows a read-only number in its display unit', () => {
    const settings = GROUPED.map((s) => (s.key === 'first' ? { ...s, read_only: true } : s));
    const { session } = openSession({ settingsGet: () => ({ pack: 'madeup', setting: null, settings }) });
    const { container } = render(SettingsForm, { props: { st: session.state, session } });
    expect(container.querySelector('#s-first')?.textContent).toBe('12.500');
  });

  it('calls settingsSet with the document value and makes no edit for the shown value', async () => {
    const { api, session } = openSession(grouped);
    render(SettingsForm, { props: { st: session.state, session } });
    const input = screen.getByLabelText('First thing') as HTMLInputElement;
    await fireEvent.change(input, { target: { value: '12.5' } });
    await waitFor(() => expect(input.value).toBe('12.500'));
    expect(api.calls['settingsSet']).toBeUndefined();
    await fireEvent.change(input, { target: { value: '25' } });
    expect(api.calls['settingsSet']?.[0]?.slice(1, 3)).toEqual(['first', 25000]);
    expect(api.calls['settingsSet']).toHaveLength(1);
  });

  it('filters by the search, offers to clear a query without a match and edits nothing', async () => {
    const { api, session } = openSession(grouped);
    const { container } = render(SettingsForm, { props: { st: session.state, session } });
    const search = screen.getByRole('searchbox', { name: 'Search settings' });
    await fireEvent.input(search, { target: { value: 'first' } });
    expect(screen.getByRole('status', { name: 'Settings shown' }).textContent).toBe('1 of 4 settings shown');
    expect(screen.queryByRole('group', { name: 'Other' })).toBeNull();
    await fireEvent.input(search, { target: { value: 'zzz' } });
    expect(screen.getByText('No setting matches the search.')).toBeTruthy();
    await fireEvent.click(screen.getByRole('button', { name: 'Show every setting' }));
    expect(container.querySelectorAll('.setting')).toHaveLength(4);
    expect(session.state.dirty).toBe(false);
    expect(api.calls['settingsSet']).toBeUndefined();
  });

  it('focuses the requested control, or the row of a setting without one, once', async () => {
    const { session } = openSession(grouped);
    let served = 0;
    const view = render(SettingsForm, { props: { st: session.state, session, onselect: () => undefined, focus: { key: 'first' }, onfocused: () => (served += 1) } });
    await waitFor(() => expect(document.activeElement?.id).toBe('s-first'));
    await view.rerender({ focus: { key: 'code' } });
    await waitFor(() => expect(within(document.activeElement as HTMLElement).getByText('redacted')).toBeTruthy());
    await view.rerender({ focus: { key: 'none' } });
    expect(served).toBe(2);
  });

  it('asks again after a failed read, and offers another file for a document without settings', async () => {
    let fail = true;
    const { session } = openSession({
      settingsGet: () => {
        if (fail) throw new Error('made-up settings failure');
        return { pack: 'madeup', setting: null, settings: [] };
      },
    });
    let opened = 0;
    render(SettingsForm, { props: { st: session.state, session, onopen: () => (opened += 1) } });
    expect(screen.getByRole('alert').textContent).toBe('made-up settings failure');
    fail = false;
    await fireEvent.click(screen.getByRole('button', { name: 'Try again' }));
    await fireEvent.click(await screen.findByRole('button', { name: 'Open another file…' }));
    expect(opened).toBe(1);
  });
});
