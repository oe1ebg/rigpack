// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from '@testing-library/svelte';
import { afterEach, describe, expect, it, vi } from 'vitest';
import FileBar from '../../src/components/FileBar.svelte';
import { createSession } from '../../src/logic/session.js';
import { openSession } from './component-support.js';
import { fakeApi, fakePlatform } from './support.js';

afterEach(cleanup);

describe('FileBar', () => {
  it('offers only Open when nothing is open', async () => {
    const onopen = vi.fn();
    render(FileBar, { props: { st: createSession(fakeApi()).state, session: createSession(fakeApi()), onopen } });
    expect(screen.queryByRole('button', { name: 'Close' })).toBeNull();
    await fireEvent.click(screen.getByRole('button', { name: 'Open…' }));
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
    await fireEvent.click(screen.getByRole('button', { name: 'Undo' }));
    expect(session.state.dirty).toBe(false);
    await fireEvent.click(screen.getByRole('button', { name: 'Close' }));
    expect(session.state.source).toBeNull();
  });
});
