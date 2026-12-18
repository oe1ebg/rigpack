// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/svelte';
import { afterEach, describe, expect, it } from 'vitest';
import SimplifiedShell from '../../src/shells/SimplifiedShell.svelte';
import { createRecentList } from '../../src/logic/host.js';
import type { RecentEntry } from '../../src/logic/host.js';
import { createSession } from '../../src/logic/session.js';
import { openSession } from './component-support.js';
import { fakeApi, fakePlatform, file } from './support.js';

afterEach(cleanup);

const button = (name: string): HTMLButtonElement => screen.getByRole('button', { name }) as HTMLButtonElement;

describe('the simplified shell', () => {
  it('opens a file and saves it, and never calls a radio function or asks for a transport', async () => {
    const boom = () => {
      throw new Error('radio');
    };
    const api = fakeApi({ identify: boom, read: boom, write: boom });
    const session = createSession(api);
    const platform = fakePlatform({ files: [file('a.bin')] });
    render(SimplifiedShell, { props: { api, session, platform, recent: createRecentList(undefined) } });
    await fireEvent.click(button('Open a file…'));
    await waitFor(() => expect(session.state.source?.name).toBe('a.bin'));
    session.setSetting('volume', 5);
    await fireEvent.click(button('Undo'));
    await fireEvent.click(button('Redo'));
    await fireEvent.click(button('Save edited file'));
    await waitFor(() => expect(platform.saved).toHaveLength(1));
    expect(api.calls['write']).toBeUndefined();
    expect(api.calls['read']).toBeUndefined();
    expect(platform.requested).toEqual([]);
  });

  it('asks before it drops unsaved edits', async () => {
    const { api, session } = openSession();
    const platform = fakePlatform({ files: [file('b.bin')] });
    session.setSetting('volume', 5);
    render(SimplifiedShell, { props: { api, session, platform, recent: createRecentList(undefined) } });
    await fireEvent.click(button('Edit settings'));
    await fireEvent.click(button('Open'));
    await fireEvent.click(button('Keep the file open'));
    expect(platform.opens).toBe(0);
    expect(button('Back to start')).toBeTruthy();
    await fireEvent.click(button('Open'));
    await fireEvent.click(button('Discard the edits'));
    await waitFor(() => expect(session.state.source?.name).toBe('b.bin'));
    await fireEvent.click(button('Close file'));
    expect(session.state.source).toBeNull();
  });

  it('reopens a recent file, and shows a message for one that is refused or fails', async () => {
    const api = fakeApi();
    const session = createSession(api);
    const recent = createRecentList({
      listRecent: async () => ['good', 'gone', 'broken'].map((name) => ({ name, ref: name })),
      openRecent: async (e: RecentEntry) => {
        if (e.ref === 'broken') throw new Error('disk');
        return e.ref === 'gone' ? null : file('good.bin');
      },
    });
    render(SimplifiedShell, { props: { api, session, platform: fakePlatform(), recent } });
    await waitFor(() => button('gone'));
    await fireEvent.click(button('gone'));
    await waitFor(() => expect(screen.getByRole('alert').textContent).toContain('gone cannot be opened'));
    await fireEvent.click(button('Dismiss'));
    await fireEvent.click(button('broken'));
    await waitFor(() => expect(screen.getByRole('alert').textContent).toContain('disk'));
    expect(session.state.source).toBeNull();
    await fireEvent.click(button('good'));
    await waitFor(() => expect(session.state.source?.name).toBe('good.bin'));
  });
});
