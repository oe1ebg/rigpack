// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/svelte';
import { afterEach, describe, expect, it } from 'vitest';
import { columnsOf } from '../../src/logic/channels.js';
import type { Rec } from '../../src/logic/doc.js';
import { createSession } from '../../src/logic/session.js';
import EntryTable from '../../src/shells/EntryTable.svelte';
import AdvancedShell from '../../src/shells/AdvancedShell.svelte';
import { createUiState } from '../../src/state/ui.js';
import { openSession } from './component-support.js';
import { EDITED, fakeApi, fakePlatform, file } from './support.js';

afterEach(cleanup);

const LIST = 'madeup.list_a';

function direct(over: Parameters<typeof fakeApi>[0] = {}) {
  const { api, session } = openSession(over);
  const store = createUiState();
  store.selectList(LIST);
  const got = session.channels(LIST);
  if (!got.ok) throw new Error(got.error);
  const list = session.lists()[0]!;
  render(EntryTable, { props: { session, store, list, columns: columnsOf(got.value), entries: got.value.entries as Rec[], ui: store.state } });
  return { api, session, store };
}

async function shell(over: Parameters<typeof fakeApi>[0] = {}) {
  const api = fakeApi(over);
  const session = createSession(api);
  render(AdvancedShell, { props: { api, platform: fakePlatform({ files: [file('made.bin')] }), session } });
  await fireEvent.click(screen.getByRole('button', { name: 'Open' }));
  await waitFor(() => expect(session.state.source).not.toBeNull());
  await fireEvent.click(within(screen.getByRole('navigation', { name: 'Sections' })).getByRole('button', { name: LIST }));
  return { api, session };
}

describe('EntryTable', () => {
  it('shows the SVAR grid with the column headers and how many entries are visible', () => {
    direct();
    expect(screen.getByRole('grid')).toBeTruthy();
    expect(screen.getAllByRole('columnheader').map((h) => h.textContent?.trim())).toEqual(['label', 'mode', 'level', 'derived']);
    expect(screen.getByRole('status').textContent).toBe('2 of 2 entries');
  });

  it('names the region around the grid after the list', () => {
    direct();
    const region = screen.getByRole('region', { name: `Grid of ${LIST}` });
    expect(within(region).getByRole('grid')).toBeTruthy();
  });

  it('offers add, duplicate, delete and a move to a place for a list addressed by slot, and no move up or down', () => {
    direct();
    for (const name of ['Add', 'Duplicate', 'Delete', 'Move to place']) expect(screen.getByRole('button', { name })).toBeTruthy();
    expect(screen.queryByRole('button', { name: 'Move up' })).toBeNull();
    expect(screen.getByTestId('move-reason').textContent).toMatch(/free slot/);
  });

  it('offers no add and no move when the host API object lacks them', () => {
    const { api } = direct();
    expect(api).toBeTruthy();
    cleanup();
    const bare = fakeApi();
    delete (bare as unknown as Record<string, unknown>)['channelsAdd'];
    delete (bare as unknown as Record<string, unknown>)['channelsMove'];
    const session = createSession(bare);
    session.open('made.bin', file('made.bin').bytes);
    const store = createUiState();
    const got = session.channels(LIST);
    if (!got.ok) throw new Error(got.error);
    render(EntryTable, { props: { session, store, list: session.lists()[0]!, columns: columnsOf(got.value), entries: got.value.entries as Rec[], ui: store.state } });
    expect(screen.queryByRole('button', { name: 'Add' })).toBeNull();
    expect(screen.queryByRole('button', { name: 'Move to place' })).toBeNull();
  });
});

describe('the entry actions in the shell', () => {
  it('adds an entry through the session, one call', async () => {
    const { api } = await shell();
    await fireEvent.click(screen.getByRole('button', { name: 'Add' }));
    expect(api.calls['channelsAdd']).toHaveLength(1);
  });

  it('opens the new-entry form on a request error, sends only typed values and closes on success', async () => {
    let n = 0;
    await shell({
      channelsAdd: (_doc, list, values) => {
        n += 1;
        if (Object.keys(values as object).length === 0) {
          throw Object.assign(new Error('values are needed'), { name: 'RigpackError', kind: 'request' });
        }
        return { document: EDITED, list, slot: 2, changed: [], effects: [], applied: true, findings: [], data: new Uint8Array(18).fill(5) } as never;
      },
    });
    await fireEvent.click(screen.getByRole('button', { name: 'Add' }));
    const form = await screen.findByRole('dialog');
    expect(within(form).getByLabelText('Place (optional)')).toBeTruthy();
    expect(within(form).getByRole('alert').textContent).toMatch(/values are needed/);
    await fireEvent.click(within(form).getByRole('button', { name: 'Cancel' }));
    expect(screen.queryByRole('dialog')).toBeNull();
    expect(n).toBe(1);
    await fireEvent.click(screen.getByRole('button', { name: 'Add' }));
    const again = await screen.findByRole('dialog');
    const first = within(again).getAllByRole('textbox')[0] as HTMLInputElement;
    await fireEvent.input(first, { target: { value: 'x' } });
    await fireEvent.click(within(again).getByRole('button', { name: 'Add entry' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    expect(n).toBe(3);
  });

  it('has labelled sort controls that set and clear the sort', async () => {
    await shell();
    const by = screen.getByLabelText('Sort by') as HTMLSelectElement;
    const dir = screen.getByLabelText('Sort direction') as HTMLSelectElement;
    expect(by.value).toBe('');
    expect(dir.disabled).toBe(true);
    await fireEvent.change(by, { target: { value: by.options[1]!.value } });
    expect(screen.getByTestId('sort-state').textContent).toMatch(/ascending/);
    await fireEvent.change(screen.getByLabelText('Sort direction'), { target: { value: 'desc' } });
    expect(screen.getByTestId('sort-state').textContent).toMatch(/descending/);
    await fireEvent.change(by, { target: { value: '' } });
    expect(screen.getByTestId('sort-state').textContent).toMatch(/Stored order/);
  });

  it('refuses a place that is not a whole number and calls nothing', async () => {
    const { api } = await shell();
    await fireEvent.input(screen.getByLabelText('Place (optional)'), { target: { value: 'x' } });
    await fireEvent.click(screen.getByRole('button', { name: 'Add' }));
    expect(api.calls['channelsAdd']).toBeUndefined();
    expect(screen.getAllByRole('alert')[0]!.textContent).toMatch(/whole number/);
  });

  it('duplicates the selected entry and moves it to a place', async () => {
    const { api } = await shell();
    expect((screen.getByRole('button', { name: 'Duplicate' }) as HTMLButtonElement).disabled).toBe(true);
    await fireEvent.click(screen.getByText('Two'));
    await fireEvent.click(screen.getByRole('button', { name: 'Duplicate' }));
    expect(api.calls['channelsDuplicate']).toHaveLength(1);
    await fireEvent.click(screen.getByText('One'));
    await fireEvent.input(screen.getByLabelText('Place (optional)'), { target: { value: '5' } });
    await fireEvent.click(screen.getByRole('button', { name: 'Move to place' }));
    expect(api.calls['channelsMove']).toHaveLength(1);
    expect(api.calls['channelsMove']![0]!.slice(1, 4)).toEqual([LIST, 0, 5]);
  });

  it('asks before a delete: Cancel changes nothing, Delete removes the selected entries in one call', async () => {
    const { api, session } = await shell();
    await fireEvent.click(screen.getByText('Two'));
    await fireEvent.click(screen.getByRole('button', { name: 'Delete' }));
    const dialog = screen.getByRole('dialog');
    expect(dialog.getAttribute('aria-modal')).toBe('true');
    expect(screen.getByRole('dialog', { name: /delete/i })).toBe(dialog);
    expect(within(dialog).getByText(/madeup.list_a slot 1/)).toBeTruthy();
    expect(document.activeElement?.textContent).toContain('Cancel');
    await fireEvent.click(within(dialog).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    expect(session.state.canUndo).toBe(false);
    await fireEvent.click(screen.getByRole('button', { name: 'Delete' }));
    await fireEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Delete' }));
    expect(api.calls['channelsDelete']!.length).toBeGreaterThan(0);
    expect(session.state.canUndo).toBe(true);
  });

  it('shows the findings of a refused trial delete and offers no confirmation', async () => {
    await shell({ channelsDelete: () => ({ document: null, list: LIST, removed: 0, slots: [], applied: false, findings: [{ code: 'refused-code', message: 'not allowed' }] }) });
    await fireEvent.click(screen.getByText('Two'));
    await fireEvent.click(screen.getByRole('button', { name: 'Delete' }));
    expect(screen.queryByRole('dialog')).toBeNull();
    expect(screen.getAllByRole('alert')[0]!.textContent).toContain('refused-code');
  });

  it('sorts by a column header without touching the document, and shows the sort state', async () => {
    const { session } = await shell();
    await fireEvent.click(screen.getByRole('columnheader', { name: /label/ }));
    expect(screen.getByTestId('sort-state').textContent).toContain('ascending');
    expect(session.state.canUndo).toBe(false);
    expect(session.state.dirty).toBe(false);
    await fireEvent.click(screen.getByRole('columnheader', { name: /label/ }));
    await fireEvent.click(screen.getByRole('columnheader', { name: /label/ }));
    expect(screen.getByTestId('sort-state').textContent).toBe('Stored order');
  });

  it('filters by the text of a column and clears the view again', async () => {
    const { session } = await shell();
    await fireEvent.input(screen.getByLabelText('Filter text'), { target: { value: 'two' } });
    expect(screen.getByRole('status', { name: '' }).textContent).toBe('1 of 2 entries');
    expect(session.state.dirty).toBe(false);
    await fireEvent.click(screen.getByRole('button', { name: 'Clear search, filter and sort' }));
    expect(screen.getByRole('status', { name: '' }).textContent).toBe('2 of 2 entries');
  });
});
