// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from '@testing-library/svelte';
import { afterEach, describe, expect, it } from 'vitest';
import ChannelGrid from '../../src/components/ChannelGrid.svelte';
import { openSession } from './component-support.js';
import { COLUMNS, DOC, EDITED, finding } from './support.js';

afterEach(cleanup);

async function selectRow(text: string): Promise<void> {
  const row = screen.getByText(text).closest('tr');
  if (!row) throw new Error(text);
  await fireEvent.click(row);
}

describe('ChannelGrid', () => {
  it('renders exactly the columns of channelsGet, in order, for two different column sets', () => {
    const { session } = openSession();
    const first = render(ChannelGrid, { props: { st: session.state, session } });
    expect(screen.getAllByRole('columnheader').map((h) => h.textContent)).toEqual(['label', 'mode', 'level', 'derived']);
    first.unmount();
    const other = openSession({
      channelsGet: (_d: unknown, list: unknown) => ({ pack: 'madeup', list, count: 1, columns: [COLUMNS[2], COLUMNS[0]], entries: [{ slot: 0, label: 'Solo', level: 1 }] }),
    });
    render(ChannelGrid, { props: { st: other.session.state, session: other.session } });
    expect(screen.getAllByRole('columnheader').map((h) => h.textContent)).toEqual(['level', 'label']);
    expect(screen.getByText('Solo')).toBeTruthy();
  });

  it('calls channelsSet once with the list, the slot and only the changed field, then shows the returned document', async () => {
    const { api, session } = openSession();
    const view = render(ChannelGrid, { props: { st: session.state, session } });
    await selectRow('One');
    await fireEvent.input(screen.getByLabelText(/^level/), { target: { value: '7' } });
    await fireEvent.click(screen.getByRole('button', { name: 'Apply' }));
    expect(api.calls['channelsSet']).toHaveLength(1);
    expect(api.calls['channelsSet']?.[0]?.slice(0, 4)).toEqual([DOC, 'madeup.list_a', 0, { level: 7 }]);
    expect(session.state.document).toBe(EDITED);
    await view.rerender({ st: session.state, session });
    expect(api.calls['channelsGet']?.at(-1)?.[0]).toBe(EDITED);
  });

  it('shows a refused edit and keeps the same document', async () => {
    const { session } = openSession({
      channelsSet: () => ({ document: null, applied: false, findings: [finding({ code: 'refused-code', message: 'not allowed' })], changed: [], created: false }),
    });
    const before = session.state.document;
    render(ChannelGrid, { props: { st: session.state, session } });
    await selectRow('Two');
    await fireEvent.input(screen.getByLabelText(/^label/), { target: { value: 'Changed' } });
    await fireEvent.click(screen.getByRole('button', { name: 'Apply' }));
    expect((await screen.findByRole('alert')).textContent).toContain('refused-code: not allowed');
    expect(session.state.document).toBe(before);
  });

  it('checks a value before the call', async () => {
    const { api, session } = openSession();
    render(ChannelGrid, { props: { st: session.state, session } });
    await selectRow('One');
    await fireEvent.input(screen.getByLabelText(/^level/), { target: { value: '99' } });
    await fireEvent.click(screen.getByRole('button', { name: 'Apply' }));
    expect((await screen.findByRole('alert')).textContent).toContain('at most 9');
    expect(api.calls['channelsSet']).toBeUndefined();
  });

  it('deletes and creates entries when the list allows it', async () => {
    const { api, session } = openSession();
    render(ChannelGrid, { props: { st: session.state, session } });
    await selectRow('One');
    await fireEvent.click(screen.getByRole('button', { name: 'Delete this entry' }));
    expect(api.calls['channelsDelete']?.[0]?.slice(1, 3)).toEqual(['madeup.list_a', [0]]);
    await fireEvent.click(screen.getByRole('button', { name: 'Create' }));
    expect((await screen.findByRole('alert')).textContent).toContain('slot number');
    await fireEvent.input(screen.getByLabelText(/New entry in slot/), { target: { value: '5' } });
    await fireEvent.click(screen.getByRole('button', { name: 'Create' }));
    expect(api.calls['channelsSet']?.[0]?.slice(1, 4)).toEqual(['madeup.list_a', 5, {}]);
  });

  it('says so when there is no editable list or the list is empty', () => {
    const none = openSession({ channelLists: (pack: unknown) => ({ pack, lists: [] }) });
    render(ChannelGrid, { props: { st: none.session.state, session: none.session } });
    expect(screen.getByText(/no editable lists/)).toBeTruthy();
    cleanup();
    const empty = openSession({
      channelsGet: (_d: unknown, list: unknown) => ({ pack: 'madeup', list, count: 0, columns: COLUMNS, entries: [] }),
      channelLists: (pack: unknown) => ({ pack, lists: [{ list: 'l', path: 'p', address: 'slot', fixed_size: 4, create: false, delete: false }] }),
    });
    render(ChannelGrid, { props: { st: empty.session.state, session: empty.session } });
    expect(screen.getByText(/This list is empty/)).toBeTruthy();
    expect(screen.getByText(/4 fixed entries/)).toBeTruthy();
    expect(screen.queryByRole('button', { name: 'Create' })).toBeNull();
  });
});
