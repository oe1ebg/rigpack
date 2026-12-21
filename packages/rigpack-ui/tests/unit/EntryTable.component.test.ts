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
import { DOC, EDITED, fakeApi, fakePlatform, file } from './support.js';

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

describe('the delete confirmation names every effect of the trial delete', () => {
  const column = (key: string, type: string) => ({ key, type, choices: null, range: null, unit: null, read_only: false });
  const entries = (level: number) => [
    { slot: 0, label: 'One', level: 3 },
    { slot: 1, label: 'Two', level },
  ];

  async function ask(after: Rec, level = 4, result: Record<string, unknown> = {}) {
    await shell({
      channelsGet: (doc, list) => ({ pack: 'madeup', list, count: 2, columns: [column('label', 'text'), column('level', 'u8')], entries: entries(doc === DOC ? 4 : level) }),
      channelsDelete: (_doc, list) => ({ document: after, list, removed: 1, slots: [0], applied: true, findings: [], data: new Uint8Array(18), ...result }) as never,
    });
    await fireEvent.click(screen.getByText('One'));
    await fireEvent.click(screen.getByRole('button', { name: 'Delete' }));
    return screen.getByRole('dialog').textContent ?? '';
  }

  it('lists a value that the delete resets in an entry that stays', async () => {
    const text = await ask({ ...DOC } as never, 0);
    expect(text).not.toContain('No other value changes.');
    expect(text).toContain('madeup.list_a slot 1 level: 4 → 0');
  });

  it('lists a value that changes outside the lists and the settings', async () => {
    const before = DOC as unknown as Rec;
    before['made_parts'] = [{ first: 3 }];
    try {
      const text = await ask({ ...DOC, made_parts: [{ first: 2 }] } as never);
      expect(text).not.toContain('No other value changes.');
      expect(text).toContain('made_parts.0.first: 3 → 2');
    } finally {
      delete before['made_parts'];
    }
  });

  it('does not count the checksum of the source file as a value', async () => {
    const before = DOC as unknown as Rec;
    const was = before['source'];
    before['source'] = { file: { sha256: 'aa' } };
    try {
      const text = await ask({ ...DOC, source: { file: { sha256: 'bb' } } } as never);
      expect(text).toContain('No other value changes.');
      expect(text).not.toContain('sha256');
    } finally {
      before['source'] = was;
      if (was === undefined) delete before['source'];
    }
  });

  it('shows a companion field that a cleared reference changes, with its place, old and new value, once', async () => {
    const effects = [{ target: 'level', action: 'reset', old: 4, new: 0, cause: 'label' }];
    const text = await ask({ ...DOC } as never, 0, { effects });
    expect(text).toContain('A cleared reference also changes these fields of its record:');
    expect(text).toContain('madeup.list_a slot 1 level: 4 → 0 (reset because label is cleared)');
    expect(text.split('madeup.list_a slot 1 level').length - 1).toBe(1);
    expect(text).not.toContain('No other value changes.');
    expect(screen.getByRole('dialog').querySelector('button')).toBeTruthy();
  });

  it('shows the refusal of a lock on the companion field and offers no delete', async () => {
    const findings = [{ code: 'field-not-editable', message: 'index.home is not editable: the condition on channel_total does not hold' }];
    const text = await ask(null as never, 4, { document: null, applied: false, removed: 0, findings });
    expect(text).toContain('The delete is refused');
    expect(text).toContain('index.home is not editable');
    const dialog = screen.getByRole('dialog');
    expect(within(dialog).queryByRole('button', { name: 'Delete' })).toBeNull();
    expect(within(dialog).getByRole('button', { name: 'Cancel' })).toBeTruthy();
  });

  it('says that no other value changes when the trial delete reports no effect', async () => {
    expect(await ask({ ...DOC } as never)).toContain('No other value changes.');
  });
});

describe('the new-entry form keeps offering Default', () => {
  const column = (key: string, over: Record<string, unknown> = {}) => ({ key, type: 'u8', choices: null, range: null, unit: null, read_only: false, ...over });
  const tagged = (list: string, value: number) => ({ list, base: 0, none: [], tag: { key: 'made_kind', value } });

  async function openForm(reference: Record<string, unknown>) {
    const added: unknown[] = [];
    await shell({
      channelsGet: (_doc, list) => ({
        pack: 'madeup',
        list,
        count: 2,
        columns: [column('label', { type: 'text' }), column('made_link', reference), column('made_flag', { type: 'bool' })],
        entries: [
          { slot: 0, label: 'One', made_link: 0, made_flag: false },
          { slot: 1, label: 'Two', made_link: 1, made_flag: true },
        ],
      }),
      channelsAdd: (_doc, list, values) => {
        if (Object.keys(values as object).length === 0) throw Object.assign(new Error('values are needed'), { name: 'RigpackError', kind: 'request' });
        added.push(values);
        return { document: EDITED, list, slot: 1, changed: [], effects: [], applied: true, findings: [], data: new Uint8Array(18) } as never;
      },
    });
    await fireEvent.click(screen.getByRole('button', { name: 'Add' }));
    const dialog = await screen.findByRole('dialog');
    return { added, dialog };
  }

  it.each([
    ['a single reference', { references: [{ list: LIST, base: 0, none: [] }] }],
    ['a tagged reference', { references: [tagged(LIST, 0), tagged('made_other', 1)] }],
  ])('after a target of %s is picked, and leaves the field out again', async (_name, reference) => {
    const { added, dialog } = await openForm(reference);
    const select = () => within(dialog).getByRole('combobox', { name: 'made_link' }) as HTMLSelectElement;
    const offered = () => Array.from(select().options).map((o) => o.textContent);
    expect(offered()).toContain('Default');
    await fireEvent.change(select(), { target: { value: '1' } });
    await waitFor(() => expect(select().value).toBe('1'));
    expect(offered()).toContain('Default');
    await fireEvent.input(within(dialog).getByRole('textbox', { name: 'label' }), { target: { value: 'New' } });
    expect(offered()).toContain('Default');
    await fireEvent.change(select(), { target: { value: '' } });
    await waitFor(() => expect(select().value).toBe(''));
    await fireEvent.click(within(dialog).getByRole('button', { name: 'Add entry' }));
    expect(added).toEqual([{ label: 'New' }]);
  });

  it('drops the picked target when the user changes the target list', async () => {
    const { added, dialog } = await openForm({ references: [tagged(LIST, 0), tagged('made_other', 1)] });
    const select = () => within(dialog).getByRole('combobox', { name: 'made_link' }) as HTMLSelectElement;
    await fireEvent.change(select(), { target: { value: '1' } });
    await waitFor(() => expect(select().value).toBe('1'));
    await fireEvent.change(within(dialog).getByRole('combobox', { name: 'Target list of made_link' }), { target: { value: '1' } });
    await waitFor(() => expect(select().value).toBe(''));
    await fireEvent.input(within(dialog).getByRole('textbox', { name: 'label' }), { target: { value: 'New' } });
    await fireEvent.click(within(dialog).getByRole('button', { name: 'Add entry' }));
    expect(added).toEqual([{ label: 'New' }]);
  });
});

describe('the grid shows the names of the targets of a reference', () => {
  const column = (key: string, type: string, over: Record<string, unknown> = {}) => ({ key, type, choices: null, range: null, unit: null, read_only: false, ...over });
  const lists = [
    { list: LIST, path: 'a', address: 'slot', fixed_size: null, create: true, delete: true },
    { list: 'made_targets', path: 'b', address: 'position', fixed_size: null, create: true, delete: true },
  ];

  async function grid(extra: { reference: Record<string, unknown>; value: unknown; type?: string; targetColumns?: unknown[]; secret?: boolean; entries?: Record<string, unknown>[] }) {
    const made_secret = extra.secret ? { redacted: true } : undefined;
    const targets = [
      { note: 'first note', title: 'Alpha', made_secret },
      { note: 'second note', title: 'Beta', made_secret },
    ];
    const rename = { ...EDITED, renamed: true };
    const made = await shell({
      channelLists: (pack) => ({ pack, lists }) as never,
      channelsGet: (doc, list) =>
        (list === LIST
          ? { pack: 'madeup', list, count: 1, columns: [column('label', 'text'), column('made_link', extra.type ?? 'u8', extra.reference)], entries: [{ slot: 0, label: 'One', made_link: extra.value }] }
          : { pack: 'madeup', list, count: 2, columns: extra.targetColumns ?? [column('note', 'text'), column('title', 'text')], entries: extra.entries ?? ((doc as unknown) === DOC ? targets : targets.map((t, i) => (i === 1 ? { ...t, title: 'Gamma', note: 'third note' } : t))) }) as never,
      channelsSet: (_doc, list, slot) => ({ document: rename, list, slot, created: false, changed: ['title'], applied: true, findings: [], data: new Uint8Array(18) }) as never,
    });
    const cellOf = () => within(screen.getByRole('grid')).getAllByRole('gridcell')[1]!.textContent?.trim();
    return { ...made, cellOf };
  }
  const ref = (over: Record<string, unknown> = {}) => ({ references: [{ list: 'made_targets', base: 1, none: [0], ...over }] });

  it('takes the column that name_key names', async () => {
    const { cellOf } = await grid({ reference: ref({ name_key: 'title' }), value: { index: 2, name: 'old' } });
    expect(cellOf()).toBe('2: Beta');
  });

  describe('and the marked substitute of an empty name', () => {
    const targetColumns = [column('title', 'text'), column('freq', 'u32', { display_unit: 'MHz', display_format: { divisor: 1000, decimals: 3 } }), column('code', 'text')];
    // `grid` has two targets, Alpha and Beta: the rename helper sets the title of the second; the empty names come from the data
    const cells = (substitute: string, value: unknown) => grid({ reference: ref({ name_key: 'title', substitute_key: substitute }), value, targetColumns });

    it('shows a name without the mark', async () => {
      const { cellOf } = await cells('freq', 2);
      expect(cellOf()).toBe('2: Beta');
    });

    it.each([
      ['missing name', { code: 'c1' }, 'code', '2: c1 (substitute)'],
      ['empty name', { title: '', freq: 433000 }, 'freq', '2: 433.000 MHz (substitute)'],
      ['whitespace-only name', { title: '  ', freq: 0 }, 'freq', '2: 0.000 MHz (substitute)'],
      ['empty substitute', { title: '', code: '' }, 'code', '2'],
    ])('%s', async (_name, second, substitute, want) => {
      const { cellOf } = await grid({
        reference: ref({ name_key: 'title', substitute_key: substitute }),
        value: 2,
        targetColumns,
        entries: [{ title: 'Alpha' }, second],
      });
      expect(cellOf()).toBe(want);
    });

    it('shows no substitute without a declaration', async () => {
      const { cellOf } = await grid({ reference: ref({ name_key: 'title' }), value: 2, targetColumns, entries: [{ title: 'Alpha' }, { title: '', freq: 1000 }] });
      expect(cellOf()).toBe('2');
    });
  });

  it('takes the first text column without a name_key', async () => {
    const { cellOf } = await grid({ reference: ref(), value: 2 });
    expect(cellOf()).toBe('2: second note');
  });

  it('never takes a redacted column as the name', async () => {
    const { cellOf } = await grid({ reference: ref({ name_key: 'made_secret' }), value: 2, targetColumns: [column('made_secret', 'text'), column('title', 'text')], secret: true });
    expect(cellOf()).toBe('2');
  });

  it.each([
    ['a none value', 0],
    ['a value without an entry', 9],
  ])('shows the stored value alone for %s', async (_name, value) => {
    const { cellOf } = await grid({ reference: ref(), value });
    expect(cellOf()).toBe(String(value));
  });

  it('names the members of a collection', async () => {
    const { cellOf } = await grid({ reference: { ...ref(), limits: { capacity: 4 } }, value: [1, 2, 9] });
    expect(cellOf()).toBe('1: first note, 2: second note, 9');
  });

  it('shows the new name after the target is renamed', async () => {
    const { session, cellOf } = await grid({ reference: ref({ name_key: 'title' }), value: 2 });
    expect(cellOf()).toBe('2: Beta');
    session.setChannel('made_targets', 1, { title: 'Gamma' });
    await waitFor(() => expect(cellOf()).toBe('2: Gamma'));
  });

  it('keeps sort and filter on the stored value and the edit in the reference picker', async () => {
    const { cellOf } = await grid({ reference: ref(), value: 2 });
    await fireEvent.change(screen.getByLabelText('Filter column'), { target: { value: 'made_link' } });
    await fireEvent.input(screen.getByLabelText('Filter text'), { target: { value: '2' } });
    expect(cellOf()).toBe('2: second note');
    await fireEvent.click(screen.getByText('One'));
    expect(screen.getByRole('combobox', { name: 'made_link' })).toBeTruthy();
  });
});
