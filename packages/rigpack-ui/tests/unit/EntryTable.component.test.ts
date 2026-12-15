// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from '@testing-library/svelte';
import { afterEach, describe, expect, it, vi } from 'vitest';
import type { Column } from '../../src/logic/channels.js';
import EntryTable from '../../src/shells/EntryTable.svelte';

afterEach(cleanup);

const col = (key: string): Column => ({ key, type: 'text', kind: 'text', choices: null, readOnly: false, editable: true, blockedBy: null, reason: null, effects: [] });
const columns = [col('label'), col('mode')];
const matches = [
  { index: 0, entry: { label: 'One', mode: 'alpha' } },
  { index: 2, entry: { label: 'Three', mode: 'beta' } },
];

describe('EntryTable', () => {
  it('shows one row per match and selects by click, Enter and Space with the position in the list', async () => {
    const onselect = vi.fn();
    render(EntryTable, { props: { listName: 'made.list', columns, matches, total: 3, find: '', selected: 2, onselect } });
    expect(screen.getAllByRole('row')).toHaveLength(3);
    const row = screen.getByText('Three').closest('tr') as HTMLElement;
    expect(row.className).toContain('selected');
    await fireEvent.click(screen.getByText('One'));
    await fireEvent.keyDown(row, { key: 'Enter' });
    await fireEvent.keyDown(row, { key: ' ' });
    await fireEvent.keyDown(row, { key: 'a' });
    expect(onselect.mock.calls).toEqual([[0], [2], [2]]);
  });

  it('says so when nothing matches and when the list is empty', () => {
    const { unmount } = render(EntryTable, { props: { listName: 'made.list', columns, matches: [], total: 3, find: 'zz', selected: null, onselect: () => {} } });
    expect(screen.getByText(/No matching entries/)).toBeTruthy();
    unmount();
    render(EntryTable, { props: { listName: 'made.list', columns, matches: [], total: 0, find: '', selected: null, onselect: () => {} } });
    expect(screen.getByText('This list is empty.')).toBeTruthy();
  });
});
