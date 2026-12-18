// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/svelte';
import { afterEach, describe, expect, it } from 'vitest';
import Landing from '../../src/shells/Landing.svelte';
import { createRecentList } from '../../src/logic/host.js';
import { createSession } from '../../src/logic/session.js';
import { DEFAULT_LABELS } from '../../src/state/tasks.js';
import { NO_RADIO, radioStatus } from '../../src/state/ui.js';
import { openSession } from './component-support.js';
import { fakeApi } from './support.js';

afterEach(cleanup);

const button = (name: string): HTMLButtonElement => screen.getByRole('button', { name }) as HTMLButtonElement;
const none = () => {};

describe('the landing page', () => {
  it('shows the empty state, and the tasks that need a document are disabled with the reason', () => {
    const session = createSession(fakeApi());
    render(Landing, {
      props: { st: session.state, session, tasks: [], labels: DEFAULT_LABELS, recent: createRecentList(undefined), radio: NO_RADIO, onopen: none, onrecent: none, onstart: none },
    });
    expect(button('Open a file…').disabled).toBe(false);
    for (const name of ['Check a file', 'Edit channels', 'Edit settings']) expect(button(name).disabled).toBe(true);
    expect(screen.getAllByText('Open a file first.')).toHaveLength(3);
    expect(screen.queryByRole('heading', { name: 'Recent files' })).toBeNull();
    expect(screen.getByText('No radio')).toBeTruthy();
    expect(document.body.textContent).not.toMatch(/beginner/i);
  });

  it('shows the file, its counts, the radio status, the tasks and the recent files', async () => {
    const { session } = openSession();
    const started: Array<[string, boolean]> = [];
    const picked: string[] = [];
    let entries = [{ name: 'old.bin', ref: 1 }];
    const recent = createRecentList({
      listRecent: async () => entries,
      openRecent: async () => null,
      clearRecent: async () => {
        entries = [];
      },
    });
    await recent.refresh();
    render(Landing, {
      props: {
        st: session.state,
        session,
        tasks: [
          { id: 'good', title: 'Good task', steps: [{ kind: 'check-findings', title: 'x' }] },
          { id: 'bad', title: 'Bad task', steps: [{ kind: 'edit-settings', title: 'x', keys: ['nokey'] }] },
        ],
        labels: DEFAULT_LABELS,
        recent,
        radio: radioStatus('done'),
        onopen: none,
        onrecent: (e) => picked.push(e.name),
        onstart: (d, kit) => started.push([d.id, kit]),
      },
    });
    expect(screen.getByText('made.bin')).toBeTruthy();
    expect(screen.getByText('madeup')).toBeTruthy();
    expect(screen.getByText('1 error')).toBeTruthy();
    expect(screen.getByText('1 warning')).toBeTruthy();
    expect(screen.getByText('Read done')).toBeTruthy();
    expect(button('Bad task').disabled).toBe(true);
    expect(screen.getByText(/Not available: unknown setting "nokey"/)).toBeTruthy();
    await fireEvent.click(button('Good task'));
    await fireEvent.click(button('Show findings'));
    expect(started).toEqual([['good', false], ['kit:check', true]]);
    await fireEvent.click(button('old.bin'));
    expect(picked).toEqual(['old.bin']);
    await fireEvent.click(button('Clear recent files'));
    await waitFor(() => expect(screen.getByText('No recent files.')).toBeTruthy());
  });
});
