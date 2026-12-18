// @vitest-environment jsdom
// Integration tier: the simplified shell over the real rigpack-js and the conformance corpus: a guided task per synthetic pack,
// offline (the radio functions throw), and a shell switch that keeps the document and its history.
import { cleanup, fireEvent, screen, waitFor } from '@testing-library/svelte';
import { afterEach, describe, expect, it } from 'vitest';
import { createSession, mount } from '../../src/index.js';
import type { TaskDefinition } from '../../src/index.js';
import { api as real, editCase, baseOf, hex, memoryPlatform, readBytes, readJson } from './support.js';

afterEach(() => {
  cleanup();
  document.body.innerHTML = '';
});

const radio = (): never => {
  throw new Error('no radio in this test');
};
const api = { ...real, identify: radio, read: radio, write: radio };
const button = (name: string): HTMLButtonElement => screen.getByRole('button', { name }) as HTMLButtonElement;

function start(name: string, bytes: Uint8Array, tasks: TaskDefinition[]) {
  const target = document.createElement('div');
  document.body.append(target);
  const platform = memoryPlatform({ files: [] });
  const session = createSession(api);
  expect(session.open(name, bytes)).toBe(true);
  mount({ target, api, platform, session, shell: 'simplified', tasks });
  return { session, platform };
}

describe('a guided task over toyclone', () => {
  const uiCase = readJson<{ base: string; outcome: { image: string } }>('toyclone', 'ui_e2e', 'channel_and_setting.json');
  const task: TaskDefinition = {
    id: 'rename',
    title: 'Rename and set squelch',
    steps: [
      { kind: 'edit-entries', title: 'Name', list: 'tc.channels' },
      { kind: 'edit-settings', title: 'Squelch', keys: ['squelch'] },
    ],
  };

  it('saves the same bytes as the two edits through the edit API, after a switch of shells and back', async () => {
    const { session, platform } = start('image_a_basic.tcimg', readBytes('toyclone', uiCase.base), [task]);
    const opened = session.state.document;
    await fireEvent.click(button(task.title));
    expect(session.setChannel('tc.channels', 1, { name: 'Edit 1' })).toBe(true);
    await fireEvent.click(button('Next'));
    await fireEvent.change(screen.getByRole('textbox'), { target: { value: '7' } });
    const edited = session.state.document;
    await fireEvent.click(button('Advanced view'));
    await fireEvent.click(button('Undo'));
    expect(session.state.document).not.toBe(edited);
    await fireEvent.click(button('Redo'));
    await fireEvent.click(button('Simplified view'));
    expect(session.state.document).toBe(edited);
    expect(screen.getByRole('heading', { name: /step 2 of 3, Squelch/ })).toBeTruthy();
    await fireEvent.click(button('Next'));
    expect(screen.getByText('Changes since the task started')).toBeTruthy();
    await fireEvent.click(button('Finish'));
    await fireEvent.click(button('Save edited file'));
    await waitFor(() => expect(platform.saved).toHaveLength(1));
    expect(hex(platform.saved[0]!.data as Uint8Array)).toBe(hex(readBytes('toyclone', 'ui_e2e', uiCase.outcome.image)));
    expect(session.state.document).not.toBe(opened);
    expect(platform.transports).toBe(0);
  });

  it('undoes the task on Cancel', async () => {
    const { session } = start('image_a_basic.tcimg', readBytes('toyclone', uiCase.base), [task]);
    const opened = session.state.document;
    await fireEvent.click(button(task.title));
    expect(session.setChannel('tc.channels', 1, { name: 'Edit 1' })).toBe(true);
    await fireEvent.click(button('Cancel'));
    await fireEvent.click(button('Undo the edits'));
    expect(session.state.document).toBe(opened);
    expect(session.state.dirty).toBe(false);
  });
});

describe('a guided task over toypacket', () => {
  it('shows a refused value on the step and keeps Next disabled until a valid one', async () => {
    const c = editCase('toypacket', 'setting_range');
    const task: TaskDefinition = { id: 'volume', title: 'Set the volume', steps: [{ kind: 'edit-settings', title: 'Volume', keys: ['volume'] }] };
    const { session } = start('image_d_lists.tpimg', baseOf(c), [task]);
    const opened = session.state.document;
    await fireEvent.click(button(task.title));
    const input = screen.getByRole('textbox') as HTMLInputElement;
    await fireEvent.change(input, { target: { value: '99' } });
    await waitFor(() => expect(button('Next').disabled).toBe(true));
    expect(screen.getByRole('alert').textContent).toContain('15');
    expect(input.value).toBe('99');
    expect(session.state.document).toBe(opened);
    await fireEvent.change(input, { target: { value: '9' } });
    await waitFor(() => expect(button('Next').disabled).toBe(false));
    expect(session.state.dirty).toBe(true);
  });
});
