// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/svelte';
import { afterEach, describe, expect, it } from 'vitest';
import App from '../../src/App.svelte';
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

  it('opens the radio panel without a file, and has no control that names a write', async () => {
    const api = fakeApi();
    render(App, { props: { api, platform: fakePlatform() } });
    await fireEvent.click(screen.getByRole('button', { name: 'Read from a radio…' }));
    expect(screen.getByRole('heading', { name: 'Radio' })).toBeTruthy();
    const labels = [...screen.queryAllByRole('button'), ...screen.queryAllByRole('textbox'), ...screen.queryAllByRole('combobox')].map((e) => e.textContent ?? '');
    expect(labels.join(' ').toLowerCase()).not.toMatch(/\bwrite\b/);
  });
});
