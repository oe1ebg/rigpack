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

describe('a bulk edit of a tagged reference', () => {
  const column = (key: string, over: Record<string, unknown> = {}) => ({ key, type: 'u8', choices: null, range: null, unit: null, read_only: false, ...over });
  const tagged = (list: string, value: number) => ({ list, base: 0, none: [], tag: { key: 'made_kind', value } });
  const targets: Record<string, unknown[]> = { 'made.a': [{ name: 'A0' }, { name: 'A1' }], 'made.b': [{ name: 'B0' }, { name: 'B1' }] };

  function bulk(kinds: [number, number], links: [number, number]) {
    const made = openSession({
      channelLists: (pack) => ({
        pack,
        lists: ['madeup.list_a', 'made.a', 'made.b'].map((list) => ({ list, path: list, address: 'position', fixed_size: null, create: true, delete: true })),
      }) as never,
      channelsGet: (_doc, list) =>
        (list === 'madeup.list_a'
          ? { pack: 'madeup', list, count: 2, columns: [column('made_kind'), column('made_link', { references: [tagged('made.a', 0), tagged('made.b', 1)] })], entries: kinds.map((k, i) => ({ made_kind: k, made_link: links[i] })) }
          : { pack: 'madeup', list, count: 2, columns: [column('name', { type: 'text' })], entries: targets[list as string] }) as never,
    });
    render(Inspector, { props: props(made.session, ui({ entry: 0, selection: [0, 1] })) });
    return made;
  }
  const link = () => screen.getByRole('combobox', { name: 'made_link' }) as HTMLSelectElement;
  const tagList = () => screen.getByRole('combobox', { name: 'Target list of made_link' }) as HTMLSelectElement;
  const offered = () => Array.from(link().options).map((o) => o.textContent).filter((t) => /: /.test(t ?? ''));
  const written = (api: ReturnType<typeof bulk>['api']) => (api.calls['channelsSetMany']![0]![2] as Array<{ values: unknown }>).map((i) => i.values);

  it('offers the list of the chosen tag, not the list of the first entry, when the tags differ', async () => {
    const { api } = bulk([1, 0], [1, 1]);
    expect(tagList().value).toBe('0');
    expect(offered()).toEqual(['0: A0', '1: A1']);
    expect(link().value).toBe('');
    expect(screen.queryByText(/Current:/)).toBeNull();
    await fireEvent.change(tagList(), { target: { value: '1' } });
    expect(offered()).toEqual(['0: B0', '1: B1']);
    await fireEvent.change(link(), { target: { value: '1' } });
    expect(written(api)).toEqual([{ made_link: 1, made_kind: 1 }, { made_link: 1, made_kind: 1 }]);
  });

  it('starts with the list of a tag that the entries share, also when their values differ', async () => {
    const { api } = bulk([1, 1], [0, 1]);
    expect(tagList().value).toBe('1');
    expect(offered()).toEqual(['0: B0', '1: B1']);
    await fireEvent.change(link(), { target: { value: '0' } });
    expect(written(api)).toEqual([{ made_link: 0, made_kind: 1 }, { made_link: 0, made_kind: 1 }]);
  });
});
