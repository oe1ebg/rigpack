// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from '@testing-library/svelte';
import { afterEach, describe, expect, it } from 'vitest';
import { columnsOf } from '../../src/logic/channels.js';
import type { Rec } from '../../src/logic/doc.js';
import Inspector from '../../src/shells/Inspector.svelte';
import type { UiState } from '../../src/state/ui.js';
import { NO_RADIO } from '../../src/state/ui.js';
import { openSession } from './component-support.js';
import { finding } from './support.js';

afterEach(cleanup);

const ui = (over: Partial<UiState> = {}): UiState => ({ view: 'list', list: 'madeup.list_a', entry: null, setting: null, find: '', selection: [], sort: null, filters: {}, focus: null, settingsFind: '', settingFocus: null, radio: NO_RADIO, ...over });

// a typed value reaches the SVAR input through its input event, the commit through its change event
async function type(el: HTMLElement, value: string): Promise<void> {
  await fireEvent.input(el, { target: { value } });
  await fireEvent.change(el);
}

function props(session: ReturnType<typeof openSession>['session'], state: UiState) {
  const list = session.lists()[0];
  const got = session.channels('madeup.list_a');
  if (!got.ok) throw new Error(got.error);
  return { st: session.state, session, ui: state, list, result: got.value, columns: columnsOf(got.value), entries: got.value.entries as Rec[] };
}

describe('Inspector', () => {
  it('has a short empty text and no input with nothing selected', () => {
    const { session } = openSession();
    render(Inspector, { props: props(session, ui()) });
    expect(screen.getByRole('complementary', { name: 'Inspector' })).toBeTruthy();
    expect(screen.getByText(/Nothing is selected/)).toBeTruthy();
    expect(screen.queryAllByRole('textbox')).toHaveLength(0);
  });

  it('shows the fields of the selected entry and applies one session edit for a change', async () => {
    const { api, session } = openSession();
    render(Inspector, { props: props(session, ui({ entry: 1 })) });
    expect((screen.getByLabelText('label') as HTMLInputElement).value).toBe('Two');
    expect((screen.getByLabelText('mode') as HTMLSelectElement).value).toBe('beta');
    expect((screen.getByLabelText('derived') as HTMLInputElement).disabled).toBe(true);
    await type(screen.getByLabelText('label'), 'Zwei');
    expect(api.calls['channelsSet']).toHaveLength(1);
    expect(api.calls['channelsSet']![0]!.slice(1, 4)).toEqual(['madeup.list_a', 1, { label: 'Zwei' }]);
    expect(session.state.canUndo).toBe(true);
    await fireEvent.change(screen.getByLabelText('mode'), { target: { value: 'alpha' } });
    expect(api.calls['channelsSet']).toHaveLength(2);
  });

  it('sends no edit for an unchanged value and shows the parse refusal for a bad one', async () => {
    const { api, session } = openSession();
    render(Inspector, { props: props(session, ui({ entry: 0 })) });
    await type(screen.getByLabelText('label'), 'One');
    expect(api.calls['channelsSet']).toBeUndefined();
    await type(screen.getByLabelText('level'), 'abc');
    expect(api.calls['channelsSet']).toBeUndefined();
    expect(screen.getByRole('alert').textContent).toContain('level');
    expect((screen.getByLabelText('level') as HTMLInputElement).value).toBe('3');
  });

  it('shows the refusal text of the session and changes nothing', async () => {
    const { session } = openSession({
      channelsSet: () => ({ document: null, applied: false, created: false, changed: [], findings: [finding({ code: 'refused-code', message: 'not allowed' })] }),
    });
    render(Inspector, { props: props(session, ui({ entry: 0 })) });
    await type(screen.getByLabelText('label'), 'Nope');
    expect(screen.getByRole('alert').textContent).toContain('refused-code');
    expect((screen.getByLabelText('label') as HTMLInputElement).value).toBe('One');
    expect(session.state.error).toBeNull();
    expect(session.state.canUndo).toBe(false);
  });

  it('shows a secret field as the placeholder with no input', () => {
    const { session } = openSession({
      channelsGet: (_d: unknown, list: unknown) => ({
        pack: 'madeup',
        list,
        count: 1,
        columns: [{ key: 'label', type: 'text', choices: null, range: null, unit: null, read_only: false }],
        entries: [{ slot: 0, label: { redacted: true } }],
      }),
    });
    render(Inspector, { props: props(session, ui({ entry: 0 })) });
    expect(screen.getByText('redacted')).toBeTruthy();
    expect(screen.queryAllByRole('textbox')).toHaveLength(0);
  });

  it('shows a raw code of a choice field as an option without a name', () => {
    const { session } = openSession({
      channelsGet: (_d: unknown, list: unknown) => ({
        pack: 'madeup',
        list,
        count: 1,
        columns: [{ key: 'mode', type: 'enum', choices: ['alpha', 'beta'], range: null, unit: null, read_only: false }],
        entries: [{ slot: 0, mode: 5 }],
      }),
    });
    render(Inspector, { props: props(session, ui({ entry: 0 })) });
    const select = screen.getByLabelText('mode') as HTMLSelectElement;
    expect(select.value).toBe('5');
    expect(select.selectedOptions[0]?.textContent).toBe('5 (no name)');
  });

  it('shows the help of the current setting', () => {
    const { session } = openSession();
    render(Inspector, { props: { ...props(session, ui({ view: 'settings', setting: 'volume' })) } });
    expect(screen.getByRole('heading', { name: 'volume' })).toBeTruthy();
    expect(screen.getByText(/Type: u8/)).toBeTruthy();
  });

  it('shows a read-only setting as such', () => {
    const { session } = openSession();
    render(Inspector, { props: { ...props(session, ui({ view: 'settings', setting: 'serial_no' })) } });
    expect(screen.getByText('This setting is read only.')).toBeTruthy();
  });
});
