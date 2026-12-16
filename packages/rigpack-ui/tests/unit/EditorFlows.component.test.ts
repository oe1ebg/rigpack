// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/svelte';
import { afterEach, describe, expect, it } from 'vitest';
import { createSession } from '../../src/logic/session.js';
import AdvancedShell from '../../src/shells/AdvancedShell.svelte';
import { DOC, fakeApi, fakePlatform, file, finding } from './support.js';

afterEach(cleanup);

const LIST = 'madeup.list_a';
const WITH_ENTRIES = { ...DOC, a: [{ slot: 0, label: 'One' }, { slot: 1, label: 'Two' }] };

async function shell(over: Parameters<typeof fakeApi>[0] = {}) {
  const api = fakeApi({ exportDocument: () => WITH_ENTRIES, ...over });
  const session = createSession(api);
  render(AdvancedShell, { props: { api, platform: fakePlatform({ files: [file('made.bin')] }), session } });
  await fireEvent.click(screen.getByRole('button', { name: 'Open' }));
  await waitFor(() => expect(session.state.source).not.toBeNull());
  return { api, session };
}

const nav = () => screen.getByRole('navigation', { name: 'Sections' });
const inspector = () => screen.getByRole('complementary', { name: 'Inspector' });

describe('the links of the findings', () => {
  it('leads a finding that names a field of an entry to the list, the entry and the field', async () => {
    await shell({ check: () => ({ format: 'madeup_img', findings: [finding({ path: 'a.1.label' }), finding({ path: '', code: 'no-path' })], notes: [], ok: false }) });
    const links = screen.getAllByRole('button', { name: /a\.1\.label/ });
    expect(links).toHaveLength(1);
    await fireEvent.click(links[0]!);
    expect(within(nav()).getByRole('button', { name: LIST }).getAttribute('aria-current')).toBe('page');
    await waitFor(() => expect((within(inspector()).getByLabelText('label') as HTMLInputElement).value).toBe('Two'));
    await waitFor(() => expect(document.activeElement).toBe(within(inspector()).getByLabelText('label')));
  });

  it('offers no link for a finding without such a path', async () => {
    await shell();
    expect(screen.queryAllByRole('button', { name: /offset/ })).toHaveLength(0);
  });
});

describe('several entries', () => {
  async function selectBoth() {
    const made = await shell();
    await fireEvent.click(within(nav()).getByRole('button', { name: LIST }));
    await fireEvent.click(screen.getByText('One'));
    await fireEvent.click(screen.getByText('Two'), { ctrlKey: true });
    return made;
  }

  it('states how many are selected, marks a field whose values differ and sets one field of all in one call', async () => {
    const { api, session } = await selectBoth();
    expect(within(inspector()).getByText('2 entries selected')).toBeTruthy();
    expect(within(inspector()).getAllByText(/values of these entries differ/).length).toBeGreaterThan(0);
    expect(within(inspector()).queryByLabelText('derived')).toBeNull();
    const level = within(inspector()).getByLabelText('level');
    await fireEvent.input(level, { target: { value: '7' } });
    await fireEvent.change(level);
    expect(api.calls['channelsSetMany']).toHaveLength(1);
    expect((api.calls['channelsSetMany']![0]![2] as unknown[]).length).toBe(2);
    expect(session.state.canUndo).toBe(true);
  });

  it('names the number in the delete button and in the confirmation', async () => {
    await selectBoth();
    await fireEvent.click(screen.getByRole('button', { name: 'Delete 2 entries' }));
    expect(within(screen.getByRole('dialog')).getByText(/Delete 2 entries\?/)).toBeTruthy();
  });
});

describe('a list addressed by position', () => {
  const positional = { channelLists: (pack: unknown) => ({ pack, lists: [{ list: LIST, path: 'a', address: 'position', fixed_size: null, create: true, delete: true }] }) };

  it('moves an entry up or down while the stored order shows, and not while the view is narrowed', async () => {
    const { api } = await shell(positional);
    await fireEvent.click(within(nav()).getByRole('button', { name: LIST }));
    await fireEvent.click(screen.getByText('Two'));
    await fireEvent.click(screen.getByRole('button', { name: 'Move up' }));
    expect(api.calls['channelsMove']![0]!.slice(1, 4)).toEqual([LIST, 1, 0]);
    await fireEvent.input(screen.getByLabelText('Filter text'), { target: { value: 'o' } });
    expect(screen.queryByRole('button', { name: 'Move up' })).toBeNull();
    expect(screen.getByTestId('move-reason').textContent).toMatch(/Clear the search/);
  });

  it('shows the refusal of the core and leaves the history unchanged', async () => {
    const { session } = await shell({
      ...positional,
      channelsMove: () => ({ document: null, list: LIST, from: 1, to: 0, applied: false, findings: [{ code: 'sorted-list', message: 'the list is sorted' }] }),
    });
    await fireEvent.click(within(nav()).getByRole('button', { name: LIST }));
    await fireEvent.click(screen.getByText('Two'));
    await fireEvent.click(screen.getByRole('button', { name: 'Move up' }));
    expect(screen.getAllByRole('alert')[0]!.textContent).toContain('sorted-list');
    expect(session.state.canUndo).toBe(false);
  });
});

describe('presentation data and secrets', () => {
  const columns = [
    { key: 'freq', type: 'u32', choices: null, range: { min: 0, max: 999000000 }, unit: 'Hz', read_only: false, label: 'Frequency', display_unit: 'MHz', display_format: { divisor: 1000000, decimals: 3 }, group: 'Main', order: 2 },
    { key: 'tag', type: 'text', choices: null, range: null, unit: null, read_only: false, group: 'Main', order: 1 },
    { key: 'note', type: 'text', choices: null, range: null, unit: null, read_only: true },
  ];
  const entries = [{ slot: 0, freq: 145500000, tag: 'A', note: 'n' }];
  const present = { channelsGet: (_d: unknown, list: unknown) => ({ pack: 'madeup', list, count: 1, columns, entries }) };

  it('shows the label, the unit and the scaled value, converts the typed value exactly and keeps the groups in order', async () => {
    const { api } = await shell(present);
    await fireEvent.click(within(nav()).getByRole('button', { name: LIST }));
    expect(screen.getByRole('columnheader', { name: 'Frequency (MHz)' })).toBeTruthy();
    await fireEvent.click(screen.getByText('145.500'));
    const insp = inspector();
    expect(within(insp).getAllByRole('group').map((g) => g.querySelector('legend')?.textContent)).toEqual(['Main', 'Other']);
    const labels = [...insp.querySelectorAll('.group')[0]!.querySelectorAll('.field')].map((f) => f.getAttribute('data-field'));
    expect(labels).toEqual(['tag', 'freq']);
    const freq = within(insp).getByLabelText('Frequency (MHz)');
    expect((freq as HTMLInputElement).value).toBe('145.500');
    await fireEvent.input(freq, { target: { value: '146.025' } });
    await fireEvent.change(freq);
    expect(api.calls['channelsSet']![0]!.slice(1, 4)).toEqual([LIST, 0, { freq: 146025000 }]);
    expect(within(insp).getByText('note is read only.')).toBeTruthy();
  });

  it('refuses a value that is no whole document value and calls no edit', async () => {
    const { api } = await shell(present);
    await fireEvent.click(within(nav()).getByRole('button', { name: LIST }));
    await fireEvent.click(screen.getByText('145.500'));
    const freq = within(inspector()).getByLabelText('Frequency (MHz)');
    await fireEvent.input(freq, { target: { value: '1.0000001' } });
    await fireEvent.change(freq);
    expect(api.calls['channelsSet']).toBeUndefined();
    expect(within(inspector()).getByRole('alert').textContent).toContain('freq');
  });
});
