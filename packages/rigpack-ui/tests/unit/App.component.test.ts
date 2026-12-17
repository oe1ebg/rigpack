// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/svelte';
import { afterEach, describe, expect, it } from 'vitest';
import App from '../../src/App.svelte';
import type { OpenedFile } from '../../src/logic/platform.js';
import { createSession } from '../../src/logic/session.js';
import { fakeApi, fakePlatform, file } from './support.js';

afterEach(cleanup);

const open = async () => {
  const api = fakeApi();
  const platform = fakePlatform({ files: [file('made.bin')] });
  render(App, { props: { api, platform } });
  await fireEvent.click(screen.getByRole('button', { name: 'Open…' }));
  await screen.findByRole('heading', { name: 'Findings' });
  return { api, platform };
};

const button = (name: string) => screen.getByRole('button', { name }) as HTMLButtonElement;

/** A platform whose open requests are answered by the test. */
function slowPlatform() {
  const asked: Array<{ resolve: (f: OpenedFile | null) => void; reject: (e: Error) => void }> = [];
  const platform = fakePlatform();
  platform.openFile = () => new Promise((resolve, reject) => void asked.push({ resolve, reject }));
  return { platform, asked };
}

describe('App', () => {
  it('shows the findings table first, with every finding of the fake check by code, offset and region', async () => {
    await open();
    const rows = screen.getAllByRole('row').slice(1);
    expect(rows).toHaveLength(2);
    expect(within(rows[0]!).getByText('made-up-code')).toBeTruthy();
    expect(within(rows[0]!).getByText('made_up_region · offset 0xFF')).toBeTruthy();
    expect(within(rows[1]!).getByText('other_region · offset 0x10')).toBeTruthy();
    expect(screen.getByRole('button', { name: 'Findings' }).getAttribute('aria-current')).toBe('page');
  });

  it('offers the other views after the findings', async () => {
    await open();
    for (const name of ['Overview', 'Channels', 'Settings', 'Bytes', 'Compare', 'Export / import', 'Radio']) {
      await fireEvent.click(screen.getByRole('button', { name }));
      expect(screen.getByRole('button', { name }).getAttribute('aria-current')).toBe('page');
    }
  });

  it('leaves the session unchanged when the open dialog is cancelled', async () => {
    const api = fakeApi();
    const session = createSession(api);
    const platform = fakePlatform({ files: [null] });
    render(App, { props: { api, platform, session } });
    await fireEvent.click(screen.getByRole('button', { name: 'Open…' }));
    await waitFor(() => expect(platform.opens).toBe(1));
    expect(session.state.source).toBeNull();
    expect(screen.getByRole('heading', { name: 'Open a codeplug file' })).toBeTruthy();
  });

  it('shows the message of a RigpackError from detect and keeps the earlier document', async () => {
    const api = fakeApi({
      documentFromYaml: () => {
        throw new Error('bad yaml');
      },
    });
    const platform = fakePlatform({ files: [file('made.bin'), { name: 'bad.json', bytes: new Uint8Array([0x7b, 0x22, 0x61, 0x22, 0x3a]) }] });
    const session = createSession(api);
    render(App, { props: { api, platform, session } });
    await fireEvent.click(screen.getByRole('button', { name: 'Open…' }));
    await screen.findByRole('heading', { name: 'Findings' });
    const before = session.state.document;
    await fireEvent.click(screen.getByRole('button', { name: 'Open…' }));
    const banner = (await screen.findByRole('alert')).textContent ?? '';
    expect(banner).toContain('bad.json');
    expect(banner).toContain('not a known file');
    expect(session.state.document).toBe(before);
    await fireEvent.click(screen.getByRole('button', { name: 'Dismiss' }));
    expect(screen.queryByRole('alert')).toBeNull();
  });

  it('cancels an open that never settles, opens the next file and ignores the late one', async () => {
    const api = fakeApi();
    const session = createSession(api);
    const { platform, asked } = slowPlatform();
    render(App, { props: { api, platform, session } });
    await fireEvent.click(button('Open…'));
    expect(screen.getByRole('status').textContent).toBe('Waiting for a file to open…');
    expect([button('Open…').disabled, button('Open a file…').disabled]).toEqual([true, true]);
    await fireEvent.click(button('Cancel'));
    expect(screen.queryByRole('status')).toBeNull();
    expect(session.state.pending).toEqual([]);
    expect([button('Open…').disabled, button('Open a file…').disabled]).toEqual([false, false]);
    await fireEvent.click(button('Open a file…'));
    asked[1]!.resolve(file('second.bin'));
    await screen.findByRole('heading', { name: 'Findings' });
    expect(session.state.source?.name).toBe('second.bin');
    asked[0]!.resolve(file('late.bin'));
    await Promise.resolve();
    expect(session.state.source?.name).toBe('second.bin');
  });

  it('enables Open again after a cancelled dialog and after a failed request', async () => {
    const api = fakeApi();
    const { platform, asked } = slowPlatform();
    render(App, { props: { api, platform } });
    await fireEvent.click(button('Open…'));
    asked[0]!.resolve(null);
    await waitFor(() => expect(button('Open…').disabled).toBe(false));
    expect(button('Open a file…').disabled).toBe(false);
    await fireEvent.click(button('Open…'));
    asked[1]!.reject(new Error('made-up failure'));
    await screen.findByRole('alert');
    expect([button('Open…').disabled, button('Open a file…').disabled]).toEqual([false, false]);
    expect(screen.queryByRole('status')).toBeNull();
  });

  it('cancels a pending import and compare each on their own, and keeps the document and its edits', async () => {
    const api = fakeApi();
    const session = createSession(api);
    const { platform, asked } = slowPlatform();
    render(App, { props: { api, platform, session } });
    await fireEvent.click(button('Open…'));
    asked[0]!.resolve(file('made.bin'));
    await screen.findByRole('heading', { name: 'Findings' });
    session.setSetting('volume', 6);
    const edited = session.state.document;

    void session.importWith(platform);
    void session.openSecondWith(platform);
    await waitFor(() => expect(screen.getAllByRole('status')).toHaveLength(2));
    expect(button('Open…').disabled).toBe(false);
    const cancelOf = (text: string) => within(screen.getByText(text).parentElement!).getByRole('button', { name: 'Cancel' });
    await fireEvent.click(cancelOf('Waiting for a document to import…'));
    expect(session.state.pending).toEqual(['compare']);
    await fireEvent.click(cancelOf('Waiting for a file to compare…'));
    expect(session.state.pending).toEqual([]);
    expect(screen.queryByText(/Waiting for/)).toBeNull();
    expect(session.state.document).toBe(edited);
    expect(session.state.dirty).toBe(true);
  });

  it('opens the radio panel without a file, and has no control that names a write', async () => {
    const api = fakeApi();
    render(App, { props: { api, platform: fakePlatform() } });
    await fireEvent.click(screen.getByRole('button', { name: 'Read from a radio…' }));
    expect(screen.getByRole('heading', { name: 'Radio' })).toBeTruthy();
    const labels = [...screen.queryAllByRole('button'), ...screen.queryAllByRole('textbox'), ...screen.queryAllByRole('combobox')].map((e) => e.textContent ?? '');
    expect(labels.join(' ').toLowerCase()).not.toMatch(/\bwrite\b/);
  });
});
