// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/svelte';
import { afterEach, describe, expect, it, vi } from 'vitest';
import FileBar from '../../src/components/FileBar.svelte';
import { createSession } from '../../src/logic/session.js';
import { openSession } from './component-support.js';
import { EDITED, fakeApi, fakePlatform } from './support.js';

afterEach(cleanup);

describe('FileBar', () => {
  it('offers only Open when nothing is open', async () => {
    const onopen = vi.fn();
    render(FileBar, { props: { st: createSession(fakeApi()).state, session: createSession(fakeApi()), onopen } });
    expect(screen.queryByRole('button', { name: 'Close' })).toBeNull();
    await fireEvent.click(screen.getByRole('button', { name: 'Open…' }));
    expect(onopen).toHaveBeenCalledOnce();
  });

  it('disables Open while an open is pending, and only then', async () => {
    const onopen = vi.fn();
    const session = createSession(fakeApi());
    const button = () => screen.getByRole('button', { name: 'Open…' }) as HTMLButtonElement;
    const view = render(FileBar, { props: { st: { ...session.state, pending: ['open'] }, session, onopen } });
    expect(button().disabled).toBe(true);
    await view.rerender({ st: { ...session.state, pending: ['import', 'compare'] }, session, onopen });
    expect(button().disabled).toBe(false);
    await view.rerender({ st: session.state, session, onopen });
    await fireEvent.click(button());
    expect(onopen).toHaveBeenCalledOnce();
  });

  it('shows the open file and undoes an edit', async () => {
    const { session } = openSession();
    const platform = fakePlatform();
    session.setSetting('volume', 6);
    render(FileBar, { props: { st: session.state, session, platform, onopen: () => undefined } });
    expect(screen.getByText('made.bin')).toBeTruthy();
    expect(screen.getByText('edited')).toBeTruthy();
    await fireEvent.click(screen.getByRole('button', { name: 'Save edited file…' }));
    expect(platform.saved[0]?.suggestedName).toBe('made.edited.bin');
    await waitFor(() => expect(session.state.dirty).toBe(false));
    await fireEvent.click(screen.getByRole('button', { name: 'Undo' }));
    expect(session.state.dirty).toBe(true);
    await fireEvent.click(screen.getByRole('button', { name: 'Close' }));
    expect(session.state.source).toBeNull();
  });

  it('drops the edited chip and disables the buttons after a save, and brings them back with the next edit', async () => {
    const { session } = openSession({
      settingsSet: (_d, setting, value) => ({ document: { ...EDITED, value } as never, setting, old: 4, new: value, applied: true, findings: [], data: new Uint8Array(18) }),
    });
    const platform = fakePlatform();
    session.setSetting('volume', 6);
    const view = render(FileBar, { props: { st: session.state, session, platform, onopen: () => undefined } });
    const save = () => screen.getByRole('button', { name: 'Save edited file…' }) as HTMLButtonElement;
    const revert = () => screen.getByRole('button', { name: 'Revert' }) as HTMLButtonElement;
    expect(screen.getByText('edited')).toBeTruthy();
    expect([save().disabled, revert().disabled]).toEqual([false, false]);
    await fireEvent.click(save());
    await waitFor(() => expect(session.state.dirty).toBe(false));
    await view.rerender({ st: session.state, session, platform, onopen: () => undefined });
    expect(screen.queryByText('edited')).toBeNull();
    expect([save().disabled, revert().disabled]).toEqual([true, true]);
    session.setSetting('volume', 7);
    await view.rerender({ st: session.state, session, platform, onopen: () => undefined });
    expect(screen.getByText('edited')).toBeTruthy();
    expect([save().disabled, revert().disabled]).toEqual([false, false]);
  });

  it('keeps the edited chip when the save is rejected', async () => {
    const { session } = openSession();
    const platform = fakePlatform();
    platform.saveFile = async () => {
      throw new Error('disk full');
    };
    session.setSetting('volume', 6);
    render(FileBar, { props: { st: session.state, session, platform, onopen: () => undefined } });
    // the button's handler does not catch a rejection, so the save is driven through the session
    await expect(session.saveEdited(platform)).rejects.toThrow('disk full');
    expect(session.state.dirty).toBe(true);
    expect(screen.getByText('edited')).toBeTruthy();
  });
});
