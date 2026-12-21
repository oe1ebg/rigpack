// @vitest-environment jsdom
// Integration tier: the membership, order and reference editors of the advanced shell over the real rigpack-js and both
// synthetic packs (SPEC R15, R16, R21).
import { cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/svelte';
import { afterEach, describe, expect, it } from 'vitest';
import App from '../../src/App.svelte';
import { createSession } from '../../src/logic/session.js';
import type { Session } from '../../src/logic/session.js';
import { sessionRefs, semanticsOf } from '../../src/logic/refs.js';
import AdvancedShell from '../../src/shells/AdvancedShell.svelte';
import { api, hex, memoryPlatform, readBytes } from './support.js';

afterEach(cleanup);

function open(pack: 'toyclone' | 'toypacket', file: string): { session: Session; bytes: Uint8Array } {
  const session = createSession(api);
  const bytes = readBytes(pack, 'files', file);
  expect(session.open(file, bytes)).toBe(true);
  return { session, bytes };
}

const shell = (session: Session) => render(AdvancedShell, { props: { api, platform: memoryPlatform(), session } });
const openList = (list: string) => fireEvent.click(within(screen.getByRole('navigation', { name: 'Sections' })).getByRole('button', { name: list }));
const openSettings = () => fireEvent.click(within(screen.getByRole('navigation', { name: 'Sections' })).getByRole('button', { name: 'Settings' }));
const cell = (row: number) => within(screen.getAllByRole('row')[row + 1]!).getAllByRole('gridcell')[0]!;
const combo = (name: string) => screen.getByRole('combobox', { name }) as HTMLSelectElement;
const button = (name: string | RegExp) => screen.getByRole('button', { name }) as HTMLButtonElement;

const entries = (session: Session, list: string): Array<Record<string, unknown>> => {
  const got = session.channels(list);
  return got.ok ? (got.value.entries as Array<Record<string, unknown>>) : [];
};
const built = (session: Session): string => {
  const r = session.build();
  expect(r.ok).toBe(true);
  return hex(session.state.built!.data);
};

async function add(name: string, value: string): Promise<void> {
  await fireEvent.change(combo(`Add to ${name}`), { target: { value } });
  await fireEvent.click(button(`Add to ${name}`));
}

describe('semantics of each collection', () => {
  it.each([
    ['toyclone', 'image_a_basic.tcimg', null, 'scan_list'],
    ['toypacket', 'image_d_lists.tpimg', 'tp.lists', 'members'],
    ['toypacket', 'image_d_tagged.tpimg', 'tp.crews', 'crew'],
    ['toypacket', 'image_d_teams.tpimg', 'tp.teams', 'members'],
  ] as const)('states what the core returns (%s %s %s %s)', (pack, file, list, key) => {
    const { session } = open(pack, file);
    const got = list === null ? session.settings() : session.channels(list);
    expect(got.ok).toBe(true);
    if (!got.ok) return;
    const field = ('settings' in got.value ? got.value.settings : got.value.columns).find((f) => f.key === key)!;
    const lines = semanticsOf(field, sessionRefs(session, field.references), 2);
    expect(lines[0]).toContain(`capacity ${field.limits?.capacity ?? 'not declared'}`);
    expect(lines[0]).toContain(`minimum ${field.limits?.minimum ?? 'not declared'}`);
    expect(lines[1]).toContain(field.type === 'bitmap' ? 'not stored' : 'is stored');
    for (const r of field.references ?? []) expect(lines[2]).toContain(r.list);
  });
});

describe('editors over the real core', () => {
  it('edits the bitmap members and the lead, and gives the bytes of the conformance cases', async () => {
    for (const [name, act] of [
      [
        'team_members_set',
        async () => {
          await fireEvent.click(button(/^Remove 1: .*, from members$/));
          await fireEvent.click(button(/^Remove 3: .*, from members$/));
          await add('members', '2');
        },
      ],
      ['team_lead_set', async () => void (await fireEvent.change(combo('lead'), { target: { value: '3' } }))],
    ] as const) {
      const { session, bytes } = open('toypacket', 'image_d_teams.tpimg');
      shell(session);
      await openList('tp.teams');
      await fireEvent.click(cell(0));
      await act();
      expect(built(session)).toBe(hex(readBytes('toypacket', 'api_edits', `${name}.tpimg`)));
      while (session.state.canUndo) session.undo();
      expect(built(session)).toBe(hex(bytes));
      cleanup();
    }
  });

  it('changes the order and the priority of a toypacket list with one undo step each', async () => {
    const { session, bytes } = open('toypacket', 'image_d_lists.tpimg');
    shell(session);
    await openList('tp.lists');
    const at = entries(session, 'tp.lists').findIndex((e) => (e['members'] as number[]).length > 1);
    await fireEvent.click(cell(at));
    const before = entries(session, 'tp.lists')[at]!['members'] as number[];
    const expected = [...before];
    [expected[0], expected[1]] = [expected[1]!, expected[0]!];
    await fireEvent.click(button(/^Move down .*, place 1 in members$/));
    expect(entries(session, 'tp.lists')[at]!['members']).toEqual(expected);
    expect(entries(session, 'tp.lists')[at]!['first_member']).toBe(expected[0]);
    const template = session.state.source!.bytes;
    const id = entries(session, 'tp.lists')[at]!['id'] as number;
    const direct = api.channelsSet(api.exportDocument(bytes, { lossless: true }), 'tp.lists', id, { members: expected }, { template });
    expect(built(session)).toBe(hex(direct.data!));
    session.undo();
    expect(entries(session, 'tp.lists')[at]!['members']).toEqual(before);
    session.redo();
    expect(entries(session, 'tp.lists')[at]!['members']).toEqual(expected);
    await fireEvent.change(combo('priority'), { target: { value: 'none' } });
    expect(entries(session, 'tp.lists')[at]!['priority']).toBe(0);
  });

  it('writes the stored form for the references of a list to channels, which declare a name', async () => {
    const { session } = open('toypacket', 'image_d_lists.tpimg');
    shell(session);
    await openList('tp.lists');
    const at = entries(session, 'tp.lists').findIndex((e) => (e['members'] as number[]).length > 0);
    await fireEvent.click(cell(at));
    const list = () => entries(session, 'tp.lists')[at]!;
    // a single reference and a member list of plain numbers: the table name gives the picker a name key, the stored form is a number
    const eligible = Array.from(combo('priority').options).find((o) => !o.disabled && /^\d+$/.test(o.value))!;
    await fireEvent.change(combo('priority'), { target: { value: eligible.value } });
    expect(list()['priority']).toBe(Number(eligible.value) + 1);
    const before = (list()['members'] as number[]).length;
    const free = Array.from(combo('Add to members').options).find((o) => !o.disabled && /^\d+$/.test(o.value))!;
    await add('members', free.value);
    expect(list()['members']).toHaveLength(before + 1);
    expect(list()['members']).toContain(Number(free.value) + 1);
  });

  it('adds a mark and a spot to the crew with their tags, and offers no ineligible spot', async () => {
    const { session, bytes } = open('toypacket', 'image_d_tagged.tpimg');
    shell(session);
    await openList('tp.crews');
    await fireEvent.click(cell(0));
    const crew = () => entries(session, 'tp.crews')[0]!['crew'] as unknown[];
    const before = crew();
    await add('crew', '2');
    expect(crew().at(-1)).toEqual({ kind: 0, target: 2 });
    expect(document.activeElement).not.toBe(document.body);
    session.undo();
    await fireEvent.click(button(/^Remove 0: Ma0, .*from crew$/));
    await fireEvent.change(combo('Target list of Add to crew'), { target: { value: '1' } });
    expect((screen.getByRole('option', { name: /Sp1 \(not eligible\)/ }) as HTMLOptionElement).disabled).toBe(true);
    await add('crew', '2');
    expect(crew().at(-1)).toEqual({ kind: 1, target: 2 });
    expect(crew()).toHaveLength(before.length);
    const template = session.state.source!.bytes;
    const direct = api.channelsSet(api.exportDocument(bytes, { lossless: true }), 'tp.crews', 0, { crew: crew() }, { template });
    expect(built(session)).toBe(hex(direct.data!));
  });

  it('edits the toyclone scan list as a setting, in the advanced shell and in the App', async () => {
    for (const app of [false, true]) {
      const { session, bytes } = open('toyclone', 'image_a_basic.tcimg');
      const scan = (): number[] => {
        const got = session.settings();
        return got.ok ? (got.value.settings.find((s) => s.key === 'scan_list')!.value as number[]) : [];
      };
      const before = scan();
      if (app) {
        render(App, { props: { api, platform: memoryPlatform(), session } });
        await fireEvent.click(screen.getByRole('button', { name: /^settings$/i }));
      } else {
        shell(session);
        await openSettings();
      }
      await fireEvent.click(screen.getAllByRole('button', { name: /^Move down .* in scan_list$/i })[0]!);
      const moved = [before[1]!, before[0]!, ...before.slice(2)];
      expect(scan()).toEqual(moved);
      const template = session.state.source!.bytes;
      const direct = api.settingsSet(api.exportDocument(bytes, { lossless: true }), 'scan_list', moved, { template });
      expect(built(session)).toBe(hex(direct.data!));
      cleanup();
    }
  });

  it('previews a delete by target and refuses the delete of a lead until another lead is picked', async () => {
    const { session } = open('toypacket', 'image_d_teams.tpimg');
    shell(session);
    await openList('tp.marks');
    await fireEvent.click(cell(0));
    await fireEvent.click(button('Delete'));
    const dialog = screen.getByRole('dialog');
    expect(dialog.textContent).toContain('tp.teams position 0, members: 0: Ma0 → removed from the collection');
    expect(dialog.textContent).toContain('keep their target');
    await fireEvent.click(within(dialog).getByRole('button', { name: 'Cancel' }));
    expect(session.state.canUndo).toBe(false);

    await fireEvent.click(cell(1));
    await fireEvent.click(button('Delete'));
    expect(screen.getByRole('dialog').textContent).toContain('The delete is refused');
    await fireEvent.click(button(/^Edit tp.teams position 0, field lead$/));
    await waitFor(() => expect(document.activeElement).toBe(combo('lead')));
    expect(session.state.canUndo).toBe(false);
    await fireEvent.change(combo('lead'), { target: { value: 'none' } });
    await openList('tp.marks');
    await fireEvent.click(cell(1));
    await fireEvent.click(button('Delete'));
    await fireEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Delete' }));
    expect(entries(session, 'tp.marks')).toHaveLength(3);
  });

  it('shows the path without a button for a referrer that is no editable list', async () => {
    const { session } = open('toypacket', 'image_a_basic.tpimg');
    const zone = api.exportDocument(readBytes('toypacket', 'files', 'image_a_basic.tpimg')) as unknown as { zones: Array<{ first_channel: number }> };
    const slot = zone.zones[0]!.first_channel;
    const got = session.previewDelete('tp.channels', [slot]);
    expect(got.ok && got.value.referrers.some((r) => !r.editable && r.path.startsWith('zones.'))).toBe(true);
  });

  it('lists the scan list member of a deleted toyclone channel', () => {
    const { session } = open('toyclone', 'image_a_basic.tcimg');
    const got = session.settings();
    const scan = got.ok ? (got.value.settings.find((s) => s.key === 'scan_list')!.value as number[]) : [];
    const preview = session.previewDelete('tc.channels', [scan[0]!]);
    expect(preview.ok && preview.value.references.join('\n')).toContain('removed from the collection');
  });

  it('lists the member and the priority of a deleted toypacket channel', () => {
    const { session } = open('toypacket', 'image_d_lists.tpimg');
    const list = entries(session, 'tp.lists').find((e) => (e['priority'] as number) > 0)!;
    const priority = list['priority'] as number;
    expect(session.setChannel('tp.lists', list['id'] as number, { members: [...new Set([priority, ...(list['members'] as number[])])] })).toBe(true);
    const preview = session.previewDelete('tp.channels', [priority - 1]);
    const text = preview.ok ? preview.value.references.join('\n') : '';
    expect(text).toContain('members: ');
    expect(text).toContain('priority: ');
    expect(text).toContain('→ none');
    expect(text).toContain('removed from the collection');
  });

  it.each([
    ['tp.lists', 'image_d_lists.tpimg', 'priority', 'priority'],
    ['tp.teams', 'image_d_teams.tpimg', 'lead', 'lead'],
  ] as const)('creates an entry of %s through the form', async (list, file, label, key) => {
    const { session } = open('toypacket', file);
    shell(session);
    await openList(list);
    const count = entries(session, list).length;
    await fireEvent.click(button('Add'));
    const dialog = screen.getByRole('dialog');
    await fireEvent.input(within(dialog).getByRole('textbox', { name: /^name/i }), { target: { value: 'New' } });
    await add('members', list === 'tp.lists' ? '1' : '0');
    await add('members', '2');
    await fireEvent.change(combo(label), { target: { value: '1' } });
    await fireEvent.click(within(dialog).getByRole('button', { name: 'Add entry' }));
    expect(entries(session, list)).toHaveLength(count + 1);
    const made = entries(session, list).find((e) => e['name'] === 'New')!;
    expect(made[key]).toBeDefined();
    expect((made['members'] as number[]).length).toBe(2);
    session.undo();
    expect(entries(session, list)).toHaveLength(count);
  });

  it('names the targets in the grid cells of a toypacket list', async () => {
    const { session } = open('toypacket', 'image_d_teams.tpimg');
    shell(session);
    await openList('tp.teams');
    const marks = entries(session, 'tp.marks');
    const lead = entries(session, 'tp.teams')[0]!['lead'] as number;
    const cells = () => within(screen.getByRole('grid')).getAllByRole('gridcell').map((c) => c.textContent?.trim() ?? '');
    const columns = session.channels('tp.teams');
    const at = columns.ok ? columns.value.columns.findIndex((c) => c.key === 'lead') : -1;
    expect(cells()[at]).toBe(`${lead}: ${marks[lead]!['name'] as string}`);
  });

  it('reports a delete that renumbers a reference outside the lists and the settings', async () => {
    const { session } = open('toypacket', 'image_a_basic.tpimg');
    shell(session);
    await openList('tp.channels');
    await fireEvent.click(cell(1));
    await fireEvent.click(button('Delete'));
    const dialog = screen.getByRole('dialog');
    expect(dialog.textContent).not.toContain('No other value changes.');
    expect(dialog.textContent).toContain('zones.1.first_channel: 3 → 2');
  });
});
