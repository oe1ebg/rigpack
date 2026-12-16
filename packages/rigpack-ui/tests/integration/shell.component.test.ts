// @vitest-environment jsdom
// Integration tier: the advanced shell over the real rigpack-js (built from the test product) and the shared conformance corpus.
// The step 1 edit cases of both synthetic packs run through the inspector: edit, undo, redo and save.
import { cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/svelte';
import path from 'node:path';
import { afterEach, describe, expect, it } from 'vitest';
import AdvancedShell from '../../src/shells/AdvancedShell.svelte';
import { columnsOf } from '../../src/logic/channels.js';
import { headerText, toDisplay } from '../../src/logic/display.js';
import { createSession } from '../../src/logic/session.js';
import * as rigpack from 'rigpack-js';
import { PACKS, api, baseOf, editCase, expectedOf, hex, memoryPlatform } from './support.js';
import type { ApiEditCase } from './support.js';

afterEach(cleanup);

type ChannelCall = Extract<ApiEditCase['call'], { fn: 'channels_set' }>;

describe.each(PACKS)('%s: the advanced shell over the real core', (pack) => {
  it('edits one channel through the inspector, undoes and redoes it, and saves the expected image', async () => {
    const c = editCase(pack, 'set_in_place');
    const call = c.call as ChannelCall;
    const platform = memoryPlatform({ files: [{ name: path.basename(c.base), bytes: baseOf(c) }] });
    const session = createSession(api);
    render(AdvancedShell, { props: { api, platform, session } });
    await fireEvent.click(within(screen.getByRole('toolbar', { name: 'Actions' })).getByRole('button', { name: 'Open' }));
    await waitFor(() => expect(session.state.source).not.toBeNull());
    const opened = session.state.document;
    expect(screen.getByRole('status', { name: 'Status' }).textContent).toContain(path.basename(c.base));

    const nav = screen.getByRole('navigation', { name: 'Sections' });
    await fireEvent.click(within(nav).getByRole('button', { name: call.list }));
    const got = rigpack.channelsGet(session.state.document!, call.list, { template: session.state.source!.bytes });
    const position = got.entries.findIndex((e) => (e as { slot?: number }).slot === call.slot);
    expect(position).toBeGreaterThanOrEqual(0);
    await fireEvent.click(screen.getAllByRole('row').slice(1)[position]!);

    const inspector = screen.getByRole('complementary', { name: 'Inspector' });
    for (const [key, value] of Object.entries(call.values)) {
      const column = columnsOf(got).find((c) => c.key === key);
      const control = within(inspector).getByLabelText(headerText(key, column), { exact: true });
      if (control instanceof HTMLInputElement && control.type === 'checkbox') await fireEvent.click(control);
      else {
        // a number is typed in display units, as the inspector asks for it
        const shown = typeof value === 'number' && column?.display_format ? toDisplay(value, column.display_format) : String(value);
        await fireEvent.input(control, { target: { value: shown } });
        await fireEvent.change(control);
      }
    }
    expect(session.state.error).toBeNull();
    expect(session.state.dirty).toBe(true);
    const edited = session.state.document;
    expect(edited).not.toEqual(opened);

    const bar = screen.getByRole('toolbar', { name: 'Actions' });
    await fireEvent.click(within(bar).getByRole('button', { name: 'Undo' }));
    await fireEvent.click(within(bar).getByRole('button', { name: 'Undo' }));
    expect(session.state.document).toEqual(opened);
    expect(screen.getByRole('status', { name: 'Status' }).textContent).toContain('Saved');
    await fireEvent.click(within(bar).getByRole('button', { name: 'Redo' }));
    await fireEvent.click(within(bar).getByRole('button', { name: 'Redo' }));
    expect(session.state.document).toEqual(edited);

    await fireEvent.click(within(bar).getByRole('button', { name: 'Save edited file' }));
    await waitFor(() => expect(platform.saved).toHaveLength(1));
    expect(hex(platform.saved[0]!.data as Uint8Array)).toBe(hex(expectedOf(c)));
  });
});
