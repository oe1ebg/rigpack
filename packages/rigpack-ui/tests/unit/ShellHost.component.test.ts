// @vitest-environment jsdom
import { cleanup, fireEvent, screen, waitFor } from '@testing-library/svelte';
import { afterEach, describe, expect, it } from 'vitest';
import { createSession, mount } from '../../src/index.js';
import type { HostStorage, MountOptions } from '../../src/index.js';
import { fakeApi, fakePlatform, file } from './support.js';

afterEach(() => {
  cleanup();
  document.body.innerHTML = '';
});

const button = (name: string): HTMLButtonElement => screen.getByRole('button', { name }) as HTMLButtonElement;

function start(options: Partial<MountOptions> = {}) {
  const target = document.createElement('div');
  document.body.append(target);
  const api = fakeApi();
  const session = createSession(api);
  mount({ target, api, session, platform: fakePlatform(), ...options });
  return session;
}

const host = (stored: unknown) => {
  const preferences: unknown[] = [];
  const recorded: string[] = [];
  const storage: HostStorage = {
    getPreference: async () => stored,
    setPreference: async (_key, value) => void preferences.push(value),
    recordRecent: async (f) => void recorded.push(f.name),
  };
  return { storage, preferences, recorded };
};

describe('mount with the simplified shell', () => {
  it('shows the landing page and switches in place, with the focus on the new main heading', async () => {
    const session = start({ shell: 'simplified' });
    expect(screen.getByRole('heading', { name: 'Start' })).toBeTruthy();
    expect(screen.queryByRole('heading', { name: 'Recent files' })).toBeNull();
    session.open('made.bin', file('made.bin').bytes);
    session.setSetting('volume', 5);
    await fireEvent.click(button('Advanced view'));
    await waitFor(() => expect(document.activeElement?.textContent).toBe('rigpack'));
    expect(session.state.dirty).toBe(true);
    await fireEvent.click(button('Simplified view'));
    await waitFor(() => expect(screen.getByText('Edited')).toBeTruthy());
    expect(document.body.textContent).not.toMatch(/beginner/i);
  });

  it('keeps the task at its step across a switch', async () => {
    const session = start({ shell: 'simplified', tasks: [{ id: 't', title: 'Two steps', steps: [{ kind: 'check-findings', title: 'One' }, { kind: 'edit-settings', title: 'Two' }] }] });
    session.open('made.bin', file('made.bin').bytes);
    await waitFor(() => button('Two steps'));
    await fireEvent.click(button('Two steps'));
    await fireEvent.click(button('Next'));
    await fireEvent.click(button('Advanced view'));
    await fireEvent.click(button('Simplified view'));
    expect(screen.getByRole('heading', { name: /step 2 of 3, Two/ })).toBeTruthy();
    session.close();
    await waitFor(() => expect(screen.getByRole('heading', { name: 'Start' })).toBeTruthy());
  });

  it('starts the stored shell, stores a switch and records an opened file', async () => {
    const h = host('simplified');
    const session = start({ host: h.storage, labels: { advancedView: 'Full view' } });
    await waitFor(() => button('Full view'));
    session.open('made.bin', file('made.bin').bytes);
    await waitFor(() => expect(h.recorded).toEqual(['made.bin']));
    await fireEvent.click(button('Full view'));
    expect(h.preferences).toEqual(['advanced']);
  });

  it('starts the App without a usable stored shell, and an explicit shell ignores it', async () => {
    start({ host: host('nonsense').storage });
    await waitFor(() => expect(screen.getByRole('heading', { name: 'Open a codeplug file' })).toBeTruthy());
    cleanup();
    document.body.innerHTML = '';
    start({ host: host('simplified').storage, shell: 'advanced' });
    expect(screen.getByRole('toolbar', { name: 'Actions' })).toBeTruthy();
    expect(button('Simplified view')).toBeTruthy();
  });
});
