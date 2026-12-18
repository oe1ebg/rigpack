// @vitest-environment jsdom
// The frame is driven through the simplified shell, which hands it the shared state.
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/svelte';
import { createRawSnippet } from 'svelte';
import { afterEach, describe, expect, it } from 'vitest';
import SimplifiedShell from '../../src/shells/SimplifiedShell.svelte';
import { createRecentList } from '../../src/logic/host.js';
import type { TaskDefinition } from '../../src/state/tasks.js';
import { createUiState } from '../../src/state/ui.js';
import { openSession } from './component-support.js';
import { fakePlatform } from './support.js';

afterEach(cleanup);

const button = (name: string): HTMLButtonElement => screen.getByRole('button', { name }) as HTMLButtonElement;
const heading = (): string => screen.getAllByRole('heading', { level: 2 })[0]!.textContent!.replace(/\s+/g, ' ').trim();

const TASK: TaskDefinition = {
  id: 'made',
  title: 'Made task',
  intro: 'What it does.',
  steps: [
    { kind: 'choose-list', title: 'Pick' },
    { kind: 'edit-entries', title: 'Entries' },
    { kind: 'edit-settings', title: 'Settings', keys: ['volume'] },
    { kind: 'check-findings', title: 'Check' },
  ],
};

function start(over: Parameters<typeof openSession>[0] = {}) {
  let n = 0;
  const opened = openSession({
    settingsSet: (_d, setting) => ({ document: { pack: 'madeup', n: ++n }, setting, old: 4, new: 5, applied: true, findings: [] }),
    ...over,
  });
  const ui = createUiState();
  const taskIntro = createRawSnippet<[TaskDefinition]>((t) => ({ render: () => `<p>Slot of ${t().id}</p>` }));
  render(SimplifiedShell, { props: { ...opened, platform: fakePlatform(), recent: createRecentList(undefined), ui, tasks: [TASK], taskIntro } });
  return { ...opened, ui };
}

const setVolume = async (value: string): Promise<void> => {
  await fireEvent.change(screen.getByRole('textbox', { name: 'volume' }), { target: { value } });
};

async function toSettings(): Promise<void> {
  await fireEvent.click(button('Made task'));
  await fireEvent.click(screen.getByRole('radio', { name: 'madeup.list_a' }));
  await fireEvent.click(button('Next'));
  await fireEvent.click(button('Next'));
}

describe('the task frame', () => {
  it('walks the steps to the review and finishes', async () => {
    const { ui, session } = start();
    await fireEvent.click(button('Made task'));
    expect(heading()).toBe('Made task: step 1 of 5, Pick');
    expect(screen.getByText('Slot of made')).toBeTruthy();
    expect(screen.getByText('What it does.')).toBeTruthy();
    expect(screen.queryByRole('button', { name: 'Back' })).toBeNull();
    expect(button('Next').disabled).toBe(true);
    await fireEvent.click(screen.getByRole('radio', { name: 'madeup.list_a' }));
    await fireEvent.click(button('Next'));
    expect(heading()).toContain('step 2 of 5, Entries');
    expect(ui.state.list).toBe('madeup.list_a');
    await fireEvent.click(button('Next'));
    expect(screen.getAllByRole('textbox')).toHaveLength(1);
    await setVolume('5');
    expect(session.state.dirty).toBe(true);
    await fireEvent.click(button('Next'));
    await fireEvent.click(button('Next'));
    expect(heading()).toContain('step 5 of 5, Review');
    expect(screen.getByText('a.b')).toBeTruthy();
    expect(screen.getAllByText(/made-up message/)).toHaveLength(2);
    await fireEvent.click(button('Back'));
    expect(heading()).toContain('Check');
    await fireEvent.click(button('Next'));
    await fireEvent.click(button('Finish'));
    expect(ui.state.task).toBeNull();
    expect(session.state.dirty).toBe(true);
  });

  it('keeps the step on a refused input until a good one', async () => {
    const { session } = start();
    await toSettings();
    await setVolume('99');
    await waitFor(() => expect(button('Next').disabled).toBe(true));
    expect(session.state.dirty).toBe(false);
    expect(screen.getByRole('alert').textContent).toContain('at most 9');
    await setVolume('5');
    await waitFor(() => expect(button('Next').disabled).toBe(false));
  });

  it('cancels at once without an edit, and asks with one', async () => {
    const { session, ui } = start();
    const opened = session.state.document;
    await toSettings();
    await fireEvent.click(button('Cancel'));
    expect(ui.state.task).toBeNull();

    await toSettings();
    await setVolume('5');
    await fireEvent.click(button('Cancel'));
    await fireEvent.click(button('Stay in the task'));
    expect(screen.queryByRole('alertdialog')).toBeNull();
    await fireEvent.click(button('Cancel'));
    await fireEvent.click(button('Undo the edits'));
    expect(ui.state.task).toBeNull();
    expect(session.state.document).toBe(opened);
    expect(session.state.dirty).toBe(false);

    await toSettings();
    await setVolume('6');
    await fireEvent.click(button('Cancel'));
    await fireEvent.click(button('Keep the edits'));
    expect(session.state.dirty).toBe(true);
  });

  it('says how far the history goes when it does not reach the start, and keeps the edits', async () => {
    const { session, ui } = start();
    await toSettings();
    await setVolume('5');
    // a history of depth one, after two edits
    session.setSetting('volume', 6);
    const now = session.state.document;
    let left = 1;
    let undone = 0;
    const undo = session.undo.bind(session);
    const redo = session.redo.bind(session);
    session.undo = () => left > 0 && undo() && (left--, undone++, true);
    session.redo = () => undone > 0 && redo() && (left++, undone--, true);
    const log = session.state.log;
    await fireEvent.click(button('Cancel'));
    expect(screen.getByRole('alertdialog').textContent).toMatch(/goes back only 1 edit /);
    expect(screen.queryByRole('button', { name: 'Undo the edits' })).toBeNull();
    expect(session.state.document).toBe(now);
    expect(session.state.log).toBe(log);
    await fireEvent.click(button('Keep the edits'));
    expect(ui.state.task).toBeNull();
  });

  it('asks on Cancel without a step in the history', async () => {
    const { session } = start();
    await toSettings();
    await setVolume('5');
    const before = session.state;
    let published = 0;
    const stop = session.subscribe(() => (published += 1));
    await fireEvent.click(button('Cancel'));
    expect(screen.getByRole('alertdialog')).toBeTruthy();
    // no step is logged or published, so nothing is checked again and the selection stays
    expect(session.state).toBe(before);
    expect(published).toBe(1);
    expect(session.state.canUndo).toBe(true);
    stop();
  });

  it('does not hold the step for a notice of a command', async () => {
    start();
    await fireEvent.click(button('Made task'));
    await fireEvent.click(screen.getByRole('radio', { name: 'madeup.list_a' }));
    await fireEvent.click(button('Next'));
    await fireEvent.input(screen.getByRole('textbox', { name: 'Place (optional)' }), { target: { value: 'x' } });
    await fireEvent.click(button('Add'));
    expect(screen.getByRole('alert').textContent).toContain('whole number');
    await new Promise((done) => setTimeout(done));
    expect(button('Next').disabled).toBe(false);
  });

  it('says when the changes cannot be listed', async () => {
    start({
      diff: () => {
        throw new Error('no diff');
      },
    });
    await toSettings();
    await fireEvent.click(button('Next'));
    await fireEvent.click(button('Next'));
    expect(screen.getByText('The changes cannot be listed: no diff')).toBeTruthy();
  });

  it('opens a kit editor with no review and nothing to cancel', async () => {
    const { ui } = start();
    for (const name of ['Edit channels', 'Edit settings', 'Check a file']) {
      await fireEvent.click(button(name));
      expect(heading()).toBe(name);
      expect(screen.queryByRole('button', { name: 'Next' })).toBeNull();
      await fireEvent.click(button('Back to start'));
      expect(ui.state.task).toBeNull();
    }
  });
});
