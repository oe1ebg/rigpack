// @vitest-environment jsdom
// Integration tier: the channel editor of the advanced shell over the real rigpack-js and both synthetic packs (SPEC R15, R16,
// ADR 0045): equal side effects of a bulk set, finding links, the selection after undo and redo, the focus after Enter.
import { cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/svelte';
import { afterEach, describe, expect, it } from 'vitest';
import { createSession } from '../../src/logic/session.js';
import AdvancedShell from '../../src/shells/AdvancedShell.svelte';
import { api, memoryPlatform, readBytes } from './support.js';

afterEach(cleanup);

const lists = {
  toyclone: { list: 'tc.channels', base: 'image_a_basic.tcimg', broken: 'enum_out_of_range.tcimg' },
  toypacket: { list: 'tp.channels', base: 'image_d_lists.tpimg', broken: 'enum_out_of_range.tpimg' },
} as const;

type Pack = keyof typeof lists;

async function shell(pack: Pack, file: 'base' | 'broken' = 'base') {
  const session = createSession(api);
  const bytes = readBytes(pack, file === 'base' ? 'files' : 'check', lists[pack][file]);
  expect(session.open(lists[pack][file], bytes)).toBe(true);
  render(AdvancedShell, { props: { api, platform: memoryPlatform(), session } });
  const entries = (): Array<Record<string, unknown>> => {
    const got = session.channels(lists[pack].list);
    return got.ok ? (got.value.entries as Array<Record<string, unknown>>) : [];
  };
  return { session, entries };
}

const openList = (pack: Pack) => fireEvent.click(within(screen.getByRole('navigation', { name: 'Sections' })).getByRole('button', { name: lists[pack].list }));
const inspector = () => screen.getByRole('complementary', { name: 'Inspector' });
const field = (key: string) => inspector().querySelector<HTMLInputElement>(`[data-field="${key}"] input, [data-field="${key}"] select`)!;
const dataRows = () => screen.getAllByRole('row').slice(1);
const command = (name: string) => screen.getByRole('button', { name }) as HTMLButtonElement;

async function type(input: HTMLInputElement, value: string): Promise<void> {
  input.focus();
  await fireEvent.input(input, { target: { value } });
  await fireEvent.change(input);
}

describe('channel editor over the real core', () => {
  it('shows equal side effects of a bulk set without an error and goes on editing (toypacket)', async () => {
    const { session, entries } = await shell('toypacket');
    for (const i of [0, 1]) expect(session.setChannel(lists.toypacket.list, i, { mode: 'NFM', power: 2, dwell_ms: 400 })).toBe(true);
    await openList('toypacket');
    await fireEvent.click(within(dataRows()[0]!).getAllByRole('gridcell')[0]!);
    await fireEvent.click(within(dataRows()[1]!).getAllByRole('gridcell')[0]!, { ctrlKey: true });
    await fireEvent.change(field('mode'), { target: { value: 'AM' } });
    expect(entries().slice(0, 2).map((e) => e['mode'])).toEqual(['AM', 'AM']);
    expect(within(inspector()).getByRole('status', { name: 'Side effects' }).textContent).toBeTruthy();
    await fireEvent.click(within(dataRows()[1]!).getAllByRole('gridcell')[0]!);
    await waitFor(() => expect(within(inspector()).getByRole('heading', { level: 3 }).textContent).toContain('entry 1'));
    await type(field('name'), 'Zz');
    expect(entries()[1]!['name']).toBe('Zz');
  });

  it('sets an empty text in bulk, and refuses an emptied number field by its name', async () => {
    const { session, entries } = await shell('toyclone');
    const slots = entries().slice(0, 2).map((e) => e['slot'] as number);
    for (const s of slots) expect(session.setChannel(lists.toyclone.list, s, { name: 'Same' })).toBe(true);
    await openList('toyclone');
    await fireEvent.click(within(dataRows()[0]!).getAllByRole('gridcell')[0]!);
    await fireEvent.click(within(dataRows()[1]!).getAllByRole('gridcell')[0]!, { ctrlKey: true });
    await type(field('name'), '');
    const refused = session.state.log.length;
    const names = entries().slice(0, 2).map((e) => e['name']);
    // the core takes the empty text, or its refusal is shown
    if (names.join('') !== '') expect(within(inspector()).getByRole('alert').textContent).toBeTruthy();
    const number = [...inspector().querySelectorAll<HTMLElement>('[data-field]')].find((f) => f.querySelector('input[type="text"], input:not([type])') && f.dataset['field'] !== 'name')!;
    const input = number.querySelector('input')!;
    await fireEvent.input(input, { target: { value: '1' } });
    await fireEvent.input(input, { target: { value: '' } });
    await fireEvent.change(input);
    expect(within(inspector()).getByRole('alert').textContent).toContain(`${number.dataset['field']}:`);
    expect(session.state.log).toHaveLength(refused);
  });

  it('shows the document value again after the core refused a value, for one entry and in bulk (toypacket)', async () => {
    const { session, entries } = await shell('toypacket');
    for (const i of [0, 1]) expect(session.setChannel(lists.toypacket.list, i, { name: 'Same' })).toBe(true);
    await openList('toypacket');
    for (const more of [false, true]) {
      await fireEvent.click(within(dataRows()[0]!).getAllByRole('gridcell')[0]!);
      if (more) await fireEvent.click(within(dataRows()[1]!).getAllByRole('gridcell')[0]!, { ctrlKey: true });
      await type(field('name'), 'Abcde');
      expect(within(inspector()).getByRole('alert').textContent).toContain('does not build');
      await waitFor(() => expect(field('name').value).toBe('Same'));
      expect(entries().slice(0, 2).map((e) => e['name'])).toEqual(['Same', 'Same']);
    }
  });

  it.each([
    { pack: 'toyclone' as const, slot: 2, at: (e: Array<Record<string, unknown>>) => e.findIndex((x) => x['slot'] === 2) },
    { pack: 'toypacket' as const, slot: 1, at: () => 1 },
  ])('leads the finding of $pack to the mode of its entry, once for each use of the link', async (c) => {
    const { entries } = await shell(c.pack, 'broken');
    const link = () => screen.getAllByRole('button').find((b) => /\.mode\b/.test(b.textContent ?? ''))!;
    expect(link()).toBeTruthy();
    await fireEvent.click(link());
    await waitFor(() => expect(document.activeElement).toBe(field('mode')));
    expect(within(inspector()).getByRole('heading', { level: 3 }).textContent).toContain(`entry ${c.at(entries())}`);
    // the same link puts the focus there again
    field('name').focus();
    await fireEvent.click(link());
    await waitFor(() => expect(document.activeElement).toBe(field('mode')));
    // an edit of another field, another entry, undo and redo do not take the focus back
    await type(field('name'), 'Ed1');
    for (const step of [() => Promise.resolve(true), () => fireEvent.click(command('Undo')), () => fireEvent.click(command('Redo')), () => fireEvent.click(within(dataRows()[0]!).getAllByRole('gridcell')[0]!)]) {
      await step();
      await new Promise((done) => setTimeout(done, 5));
      expect(document.activeElement).not.toBe(field('mode'));
    }
  });

  it('clears the selection after undoing a move, and keeps it after undoing a value', async () => {
    const { entries } = await shell('toypacket');
    await openList('toypacket');
    await fireEvent.click(within(dataRows()[0]!).getAllByRole('gridcell')[0]!);
    const name = String(entries()[0]!['name']);
    await type(field('name'), 'Zz');
    await fireEvent.click(command('Undo'));
    await waitFor(() => expect(field('name').value).toBe(name));
    await fireEvent.input(screen.getByLabelText('Place (optional)'), { target: { value: '1' } });
    await fireEvent.click(command('Move to place'));
    expect(entries()[1]!['name']).toBe(name);
    for (const step of ['Undo', 'Redo', 'Undo']) {
      await fireEvent.click(command(step));
      expect(inspector().textContent).toContain('Nothing is selected');
      for (const c of ['Duplicate', 'Move to place', 'Delete']) expect(command(c).disabled, `${step} ${c}`).toBe(true);
    }
  });

  it('keeps the focus on a field after Enter, and shows the document value in its display format', async () => {
    const { entries } = await shell('toypacket');
    await openList('toypacket');
    await fireEvent.click(within(dataRows()[0]!).getAllByRole('gridcell')[0]!);
    const freq = field('freq_khz');
    const shown = freq.value;
    for (const [typed, expected] of [['433.125', '433.125'], ['433.12500', '433.125'], ['abc', '433.125']] as const) {
      await type(field('freq_khz'), typed);
      await waitFor(() => expect(field('freq_khz').value).toBe(expected));
      expect(field('freq_khz')).toBe(freq);
      expect(document.activeElement).toBe(freq);
    }
    expect(entries()[0]!['freq_khz']).toBe(433125);
    await fireEvent.click(command('Undo'));
    await waitFor(() => expect(field('freq_khz').value).toBe(shown));
  });
});
