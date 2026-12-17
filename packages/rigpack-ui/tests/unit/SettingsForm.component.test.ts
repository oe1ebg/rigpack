// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from '@testing-library/svelte';
import { afterEach, describe, expect, it } from 'vitest';
import SettingsForm from '../../src/components/SettingsForm.svelte';
import { openSession } from './component-support.js';
import { DOC, EDITED, EFFECTS, RULE_SETTINGS, SETTINGS, finding } from './support.js';

afterEach(cleanup);

describe('SettingsForm', () => {
  it('renders one control per setting: an enum shows its choices, a range its bounds and unit, a read-only setting is not editable', () => {
    const { session } = openSession();
    const { container } = render(SettingsForm, { props: { st: session.state, session } });
    expect(container.querySelectorAll('.setting')).toHaveLength(SETTINGS.length);
    expect(Array.from(container.querySelectorAll('select#s-theme option')).map((o) => o.textContent)).toEqual(['light', 'dark']);
    expect(screen.getByText('0 to 9, steps')).toBeTruthy();
    expect(container.querySelector('#s-serial_no')?.tagName).toBe('CODE');
    expect(container.querySelector('input#s-serial_no')).toBeNull();
  });

  it('calls settingsSet once with the setting and the value, then the form shows the returned document', async () => {
    const { api, session } = openSession();
    const view = render(SettingsForm, { props: { st: session.state, session } });
    await fireEvent.change(screen.getByDisplayValue('4'), { target: { value: '6' } });
    expect(api.calls['settingsSet']).toHaveLength(1);
    expect(api.calls['settingsSet']?.[0]?.slice(0, 3)).toEqual([DOC, 'volume', 6]);
    expect(session.state.document).toBe(EDITED);
    await view.rerender({ st: session.state, session });
    expect(api.calls['settingsGet']?.at(-1)?.[0]).toBe(EDITED);
    await fireEvent.change(screen.getByDisplayValue('light'), { target: { value: 'dark' } });
    expect(api.calls['settingsSet']?.[1]?.slice(1, 3)).toEqual(['theme', 'dark']);
  });

  it('refuses a value outside the range before the call, and shows a refusal of the core', async () => {
    const { api, session } = openSession({
      settingsSet: () => ({ document: null, applied: false, findings: [finding({ code: 'core-refusal', message: 'no way' })], old: 4, new: 5 }),
    });
    const { container } = render(SettingsForm, { props: { st: session.state, session } });
    const volume = container.querySelector('#s-volume');
    if (!volume) throw new Error('no volume input');
    await fireEvent.change(volume, { target: { value: '99' } });
    expect((await screen.findByRole('alert')).textContent).toContain('at most 9');
    expect(api.calls['settingsSet']).toBeUndefined();
    await fireEvent.change(volume, { target: { value: '5' } });
    expect(api.calls['settingsSet']).toHaveLength(1);
    expect((await screen.findByText(/core-refusal: no way/)).textContent).toBeTruthy();
  });

  it('says so when the document has no settings, and shows an error of settingsGet', () => {
    const none = openSession({ settingsGet: () => ({ pack: 'madeup', setting: null, settings: [] }) });
    render(SettingsForm, { props: { st: none.session.state, session: none.session } });
    expect(screen.getByText(/no settings/)).toBeTruthy();
    cleanup();
    const bad = openSession({ settingsGet: () => { throw new Error('settings unavailable'); } });
    render(SettingsForm, { props: { st: bad.session.state, session: bad.session } });
    expect(screen.getByRole('alert').textContent).toBe('settings unavailable');
  });
});

describe('SettingsForm: a declared group "Other"', () => {
  it('shows one group "Other" with the declared and the ungrouped setting', () => {
    const made = { type: 'bcd_be', choices: null, range: null, unit: null, read_only: false, value: 1 };
    const settings = [
      { ...made, key: 'made_declared', group: 'Other' },
      { ...made, key: 'made_plain' },
    ];
    const { session } = openSession({ settingsGet: () => ({ pack: 'madeup', setting: null, settings }) });
    const { container } = render(SettingsForm, { props: { st: session.state, session } });
    const legends = Array.from(container.querySelectorAll('legend')).filter((l) => l.textContent?.trim() === 'Other');
    expect(legends).toHaveLength(1);
    const fieldset = legends[0]!.closest('fieldset')!;
    expect(fieldset.querySelector('#s-made_declared')).not.toBeNull();
    expect(fieldset.querySelector('#s-made_plain')).not.toBeNull();
  });
});

describe('SettingsForm: redacted value', () => {
  const secret = { key: 'lock_code', type: 'bcd_be', choices: null, range: null, unit: null, read_only: false, value: { redacted: true } };

  it('shows the text redacted in a non-editable element, no control, and never calls settingsSet', async () => {
    const { api, session } = openSession({ settingsGet: () => ({ pack: 'madeup', setting: null, settings: [...SETTINGS, secret] }) });
    const { container } = render(SettingsForm, { props: { st: session.state, session } });
    const el = container.querySelector('#s-lock_code');
    expect(el?.tagName).toBe('CODE');
    expect(el?.textContent).toBe('redacted');
    expect(container.querySelector('input#s-lock_code, select#s-lock_code')).toBeNull();
    expect(container.textContent).not.toContain('[object Object]');
    if (el) {
      await fireEvent.change(el);
      await fireEvent.input(el);
    }
    expect(api.calls['settingsSet']).toBeUndefined();
    expect(session.state.document).toBe(DOC);
    expect(session.state.dirty).toBe(false);
  });
});

describe('SettingsForm: dependency rules', () => {
  const ruled = { settingsGet: () => ({ pack: 'madeup', setting: null, settings: RULE_SETTINGS }) };

  it('disables a setting that is not editable and shows the blocking field as the reason', () => {
    const { session } = openSession(ruled);
    const { container } = render(SettingsForm, { props: { st: session.state, session } });
    expect((container.querySelector('input#s-volume') as HTMLInputElement).disabled).toBe(true);
    expect(container.querySelector('[data-reason="volume"]')?.textContent).toBe('locked: theme must be dark');
    expect((container.querySelector('select#s-theme') as HTMLSelectElement).disabled).toBe(false);
    expect(container.querySelector('[data-reason="theme"]')).toBeNull();
  });

  it('selects a locked setting by a click or the focus of its row', async () => {
    const { session } = openSession(ruled);
    const selected: string[] = [];
    const { container } = render(SettingsForm, { props: { st: session.state, session, onselect: (key: string) => selected.push(key) } });
    const row = container.querySelector('#s-volume')!.closest('.setting') as HTMLElement;
    expect(row.getAttribute('tabindex')).toBe('0');
    await fireEvent.click(row);
    await fireEvent.focusIn(row);
    expect(selected).toEqual(['volume', 'volume']);
    await fireEvent.click(screen.getByText('theme', { selector: 'label' }));
    expect(selected.at(-1)).toBe('theme');
  });

  it('shows the declared side effects of a setting as a hint next to its control', () => {
    const { session } = openSession(ruled);
    const { container } = render(SettingsForm, { props: { st: session.state, session } });
    expect(container.querySelector('[data-effects="theme"]')?.textContent).toContain('sets volume to 8 when it becomes dark');
    expect(container.querySelector('[data-effects="volume"]')).toBeNull();
  });

  it('shows the side effects an applied edit reported', async () => {
    const { session } = openSession({
      ...ruled,
      settingsSet: (_d: unknown, setting: unknown, value: unknown) => ({ document: EDITED, setting, old: 'light', new: value, effects: EFFECTS, applied: true, findings: [], data: new Uint8Array(18) }),
    });
    const view = render(SettingsForm, { props: { st: session.state, session } });
    await fireEvent.change(screen.getByDisplayValue('light'), { target: { value: 'dark' } });
    await view.rerender({ st: session.state, session });
    expect(screen.getByRole('status', { name: 'Side effects' }).textContent).toContain('set volume: 4 → 8, caused by theme');
  });
});
