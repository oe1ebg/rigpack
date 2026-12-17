// @vitest-environment jsdom
// The advanced shell: the Findings section, setting links and the loading, empty, error and partial-failure states.
import { cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/svelte';
import { afterEach, describe, expect, it } from 'vitest';
import AdvancedShell from '../../src/shells/AdvancedShell.svelte';
import { createSession } from '../../src/logic/session.js';
import type { OpenedFile } from '../../src/logic/platform.js';
import { fakeApi, fakePlatform, file, finding, textFile } from './support.js';

afterEach(cleanup);

const nav = () => screen.getByRole('navigation', { name: 'Sections' });
const go = (name: string) => fireEvent.click(within(nav()).getByRole('button', { name }));
const main = () => screen.getByRole('main');
const toolbar = (name: string) => within(screen.getByRole('toolbar', { name: 'Actions' })).getByRole('button', { name });
const click = (name: string) => fireEvent.click(within(main()).getByRole('button', { name }));

function mount(over: Parameters<typeof fakeApi>[0] = {}, platform = fakePlatform({ files: [file('made.bin')] })) {
  const api = fakeApi(over);
  const session = createSession(api);
  render(AdvancedShell, { props: { api, platform, session } });
  return { api, session, platform };
}

async function open(over: Parameters<typeof fakeApi>[0] = {}) {
  const m = mount(over);
  await fireEvent.click(toolbar('Open'));
  await waitFor(() => expect(m.session.state.source).not.toBeNull());
  return m;
}

/** A platform whose open requests are answered by the test. */
function slowPlatform() {
  const asked: Array<{ resolve: (f: OpenedFile | null) => void; reject: (e: Error) => void }> = [];
  const platform = fakePlatform();
  platform.openFile = () => new Promise((resolve, reject) => void asked.push({ resolve, reject }));
  return { platform, asked };
}

describe('AdvancedShell: Findings and setting links', () => {
  const found = () => ({ format: 'madeup_img', findings: [finding({ path: 'settings.volume' })], notes: [], ok: false });

  it('shows the findings once in the section, and a setting link opens the setting and clears a hiding search', async () => {
    await open({ check: found });
    await go('Findings');
    expect(screen.queryByRole('region', { name: 'Findings' })).toBeNull();
    expect(main().textContent).toContain('The file made.bin: 1 error.');
    await go('Settings');
    await fireEvent.input(screen.getByLabelText('Search settings'), { target: { value: 'theme' } });
    await fireEvent.click(within(screen.getByRole('region', { name: 'Findings' })).getByRole('button'));
    await waitFor(() => expect(document.activeElement?.id).toBe('s-volume'));
    expect((screen.getByLabelText('Search settings') as HTMLInputElement).value).toBe('');
    const inspector = screen.getByRole('complementary', { name: 'Inspector' });
    expect(inspector.querySelector('h3')?.textContent).toBe('volume');
  });

  it('gives a path that names no setting no link, and says how to select a setting', async () => {
    await open({ check: () => ({ format: 'madeup_img', findings: [finding({ path: 'settings.none' })], notes: [], ok: false }) });
    expect(within(screen.getByRole('region', { name: 'Findings' })).queryByRole('button')).toBeNull();
    await go('Settings');
    expect(screen.getByRole('complementary', { name: 'Inspector' }).textContent).toContain('Click a setting');
  });
});

describe('AdvancedShell: loading, empty, error and partial failure', () => {
  it('shows a pending open with Cancel, refuses a second one and ignores the late file', async () => {
    const { platform, asked } = slowPlatform();
    const { session } = mount({}, platform);
    await fireEvent.click(toolbar('Open'));
    expect(within(main()).getByRole('status').textContent).toContain('Waiting for a file to open');
    expect((toolbar('Open') as HTMLButtonElement).disabled).toBe(true);
    await session.openWith(platform);
    expect(asked).toHaveLength(1);
    await click('Cancel');
    asked[0]!.resolve(file('late.bin'));
    await Promise.resolve();
    expect(session.state.source).toBeNull();
    expect(session.state.pending).toEqual([]);
    expect(screen.queryByText(/Waiting for/)).toBeNull();
  });

  it('ends the loading state for a cancelled dialog without an error, and shows a rejection', async () => {
    const { platform, asked } = slowPlatform();
    const { session } = mount({}, platform);
    await fireEvent.click(toolbar('Open'));
    asked[0]!.resolve(null);
    await waitFor(() => expect(screen.queryByText(/Waiting for/)).toBeNull());
    expect(screen.queryByRole('alert')).toBeNull();
    await fireEvent.click(toolbar('Open'));
    asked[1]!.reject(new Error('made-up open failure'));
    await waitFor(() => expect(screen.getByRole('alert').textContent).toContain('made-up open failure'));
    expect(session.state.pending).toEqual([]);
    await click('Dismiss');
    expect(screen.queryByRole('alert')).toBeNull();
  });

  it('shows a pending import and a pending compare', async () => {
    const { platform, asked } = slowPlatform();
    const { session } = mount({}, platform);
    session.open('made.bin', file('made.bin').bytes);
    await waitFor(() => expect((within(nav()).getByRole('button', { name: 'Diff' }) as HTMLButtonElement).disabled).toBe(false));
    await go('Diff');
    await click('Choose a file…');
    expect(within(main()).getByText('Waiting for a file to compare…')).toBeTruthy();
    await click('Cancel');
    await go('Export / import');
    await click('Import a JSON or YAML file…');
    expect(within(main()).getByText('Waiting for a document to import…')).toBeTruthy();
    asked[1]!.resolve(textFile('made.json', '{}'));
    await waitFor(() => expect(session.state.source?.name).toBe('made.bin'));
    await waitFor(() => expect(within(nav()).getByRole('button', { name: 'Overview' }).getAttribute('aria-current')).toBe('page'));
  });

  it('shows a rejected save and keeps the edit and the edited mark; the session still rejects', async () => {
    const platform = fakePlatform({ files: [file('made.bin')] });
    platform.saveFile = () => Promise.reject(new Error('made-up save failure'));
    const { session } = mount({}, platform);
    await fireEvent.click(toolbar('Open'));
    await waitFor(() => expect(session.state.source).not.toBeNull());
    session.setSetting('volume', 6);
    for (const name of ['Save edited file', 'Save as JSON']) {
      session.clearError();
      await fireEvent.click(toolbar(name));
      await waitFor(() => expect(screen.getByRole('alert').textContent).toContain('made-up save failure'));
    }
    expect(session.state.dirty).toBe(true);
    expect(session.state.canUndo).toBe(true);
    await expect(session.saveEdited(platform)).rejects.toThrow('made-up save failure');
    // a retry that works takes the alert away
    platform.saveFile = () => Promise.resolve();
    await fireEvent.click(toolbar('Save as JSON'));
    await waitFor(() => expect(screen.queryByRole('alert')).toBeNull());
  });

  it('shows failed lists apart from the other sections, and reads them again', async () => {
    let fail = true;
    await open({
      channelLists: () => {
        if (fail) throw new Error('made-up list failure');
        return { pack: 'madeup', lists: [] };
      },
    });
    await go('Lists');
    expect(screen.getByRole('alert').textContent).toBe('made-up list failure');
    await go('Settings');
    expect(screen.getByLabelText('volume')).toBeTruthy();
    await go('Lists');
    fail = false;
    await click('Try again');
    expect(main().textContent).toContain('no editable lists');
    expect(within(main()).getByRole('button', { name: 'Open another file…' })).toBeTruthy();
  });

  it('reads a failed list and failed file facts again', async () => {
    let fail = true;
    const guard = <T>(value: T, text: string): T => {
      if (fail) throw new Error(text);
      return value;
    };
    const base = fakeApi();
    await open({
      info: () => guard({ widget_count: 3 }, 'made-up info failure'),
      channelsGet: (d, l) => guard(base.channelsGet(d as never, l as string), 'made-up entries failure'),
    });
    await go('Overview');
    expect(screen.getByRole('alert').textContent).toContain('facts are missing: made-up info failure');
    await go('madeup.list_a');
    expect(screen.getByRole('alert').textContent).toBe('made-up entries failure');
    fail = false;
    await click('Try again');
    expect(within(main()).getByText('Two')).toBeTruthy();
    await go('Overview');
    fail = true;
    await click('Try again');
    fail = false;
    await click('Try again');
    expect(main().textContent).toContain('widget_count');
  });

  it('reads failed regions again and offers a file for a document without bytes', async () => {
    let fail = true;
    const base = fakeApi();
    const { session } = await open({
      regions: (b) => {
        if (fail) throw new Error('made-up region failure');
        return base.regions(b as never);
      },
    });
    await go('Bytes');
    expect(screen.getByRole('alert').textContent).toContain('made-up region failure');
    fail = false;
    await click('Try again');
    expect(screen.queryByRole('alert')).toBeNull();
    session.open('made.json', textFile('made.json', '{}').bytes);
    await waitFor(() => expect(session.state.source?.kind).toBe('document'));
    await go('Bytes');
    expect(within(main()).getByRole('button', { name: 'Open a file…' })).toBeTruthy();
  });

  it('keeps the edit when the check fails, says so, takes the links away and checks again', async () => {
    let fail = false;
    const { session } = await open({
      check: () => {
        if (fail) throw new Error('made-up check failure');
        return { format: 'madeup_img', findings: [finding({ path: 'settings.volume' })], notes: [], ok: false };
      },
    });
    fail = true;
    session.setSetting('volume', 6);
    await waitFor(() => expect(screen.getByRole('alert').textContent).toContain('earlier state'));
    expect(within(screen.getByRole('region', { name: 'Findings' })).queryByRole('button')).toBeNull();
    await click('Check again');
    expect(screen.getByRole('alert').textContent).toContain('earlier state');
    fail = false;
    await click('Check again');
    expect(screen.queryByRole('alert')).toBeNull();
    expect(session.state.canUndo).toBe(true);
    expect(within(screen.getByRole('region', { name: 'Findings' })).getByRole('button')).toBeTruthy();
  });
});
