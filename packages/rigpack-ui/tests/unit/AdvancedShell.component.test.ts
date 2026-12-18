// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/svelte';
import { createRawSnippet } from 'svelte';
import { afterEach, describe, expect, it } from 'vitest';
import AdvancedShell from '../../src/shells/AdvancedShell.svelte';
import { createSession } from '../../src/logic/session.js';
import type { NavigationEntry, ProductView } from '../../src/state/navigation.js';
import Probe from './ProductViewProbe.svelte';
import { seen } from './component-support.js';
import { fakeApi, fakePlatform, file, finding } from './support.js';

afterEach(cleanup);

const LIST = 'madeup.list_a';
const nav = () => screen.getByRole('navigation', { name: 'Sections' });
const rows = () => within(screen.getByRole('main')).getAllByRole('row');
const status = () => screen.getByRole('status', { name: 'Status' });
const go = (name: string) => fireEvent.click(within(nav()).getByRole('button', { name }));

async function open(over: Parameters<typeof fakeApi>[0] = {}, props: Record<string, unknown> = {}) {
  const api = fakeApi(over);
  const platform = fakePlatform({ files: [file('made.bin')] });
  const session = createSession(api);
  render(AdvancedShell, { props: { api, platform, session, ...props } });
  await fireEvent.click(within(screen.getByRole('toolbar', { name: 'Actions' })).getByRole('button', { name: 'Open' }));
  await waitFor(() => expect(session.state.source).not.toBeNull());
  return { api, platform, session };
}

describe('AdvancedShell', () => {
  it('has the landmarks, the empty state with an Open action and the four idle status items', () => {
    render(AdvancedShell, { props: { api: fakeApi(), platform: fakePlatform() } });
    expect(screen.getByRole('toolbar', { name: 'Actions' })).toBeTruthy();
    expect(nav()).toBeTruthy();
    expect(screen.getByRole('main')).toBeTruthy();
    expect(screen.getByRole('complementary', { name: 'Inspector' })).toBeTruthy();
    expect(status().textContent).toMatch(/No file.*No changes.*Not checked.*No radio/);
    expect(screen.getByRole('heading', { name: 'Open a codeplug file' })).toBeTruthy();
    expect(screen.queryByRole('region', { name: 'Findings' })).toBeNull();
    expect((within(nav()).getByRole('button', { name: 'Overview' }) as HTMLButtonElement).disabled).toBe(true);
    expect((within(nav()).getByRole('button', { name: 'Read' }) as HTMLButtonElement).disabled).toBe(false);
  });

  it('lists the sections of the open document and marks the current one', async () => {
    await open();
    const names = within(nav()).getAllByRole('button').map((b) => b.textContent);
    expect(names).toEqual(['Findings', 'Overview', LIST, 'Settings', 'Bytes', 'Diff', 'Export / import', 'Read']);
    expect(within(nav()).getByRole('button', { name: 'Overview' }).getAttribute('aria-current')).toBe('page');
    await go('Bytes');
    expect(within(nav()).getByRole('button', { name: 'Bytes' }).getAttribute('aria-current')).toBe('page');
    expect(within(nav())).toBeTruthy();
    for (const name of ['Settings', 'Diff', 'Export / import', LIST, 'Overview']) await go(name);
    expect(within(nav()).getByRole('button', { name: 'Overview' }).getAttribute('aria-current')).toBe('page');
  });

  it('shows the findings area with each finding, and the status items on their own', async () => {
    await open();
    const region = screen.getByRole('region', { name: 'Findings' });
    expect(region.textContent).toContain('made-up-code');
    expect(region.textContent).toContain('made_up_region');
    expect(region.textContent).toContain('0xFF');
    expect(region.textContent).toContain('made-up message');
    expect(status().textContent).toMatch(/made\.bin.*Saved.*2 findings.*No radio/);
  });

  it('takes no findings area while the check has no findings', async () => {
    await open({ check: () => ({ format: 'madeup_img', findings: [], notes: [], ok: true }) });
    expect(screen.queryByRole('region', { name: 'Findings' })).toBeNull();
    expect(status().textContent).toContain('No findings');
  });

  it('selects an entry for the inspector, edits it, undoes and redoes through the toolbar', async () => {
    const { api, session } = await open();
    const bar = screen.getByRole('toolbar', { name: 'Actions' });
    expect((within(bar).getByRole('button', { name: 'Undo' }) as HTMLButtonElement).disabled).toBe(true);
    await go(LIST);
    await fireEvent.click(screen.getByText('Two'));
    const inspector = screen.getByRole('complementary', { name: 'Inspector' });
    expect((within(inspector).getByLabelText('label') as HTMLInputElement).value).toBe('Two');
    await fireEvent.input(within(inspector).getByLabelText('label'), { target: { value: 'Zwei' } });
    await fireEvent.change(within(inspector).getByLabelText('label'));
    expect(api.calls['channelsSet']).toHaveLength(1);
    expect(status().textContent).toContain('Edited');
    expect((within(bar).getByRole('button', { name: 'Undo' }) as HTMLButtonElement).disabled).toBe(false);
    await fireEvent.click(within(bar).getByRole('button', { name: 'Undo' }));
    expect(session.state.canRedo).toBe(true);
    expect(status().textContent).toContain('Saved');
    await fireEvent.click(within(bar).getByRole('button', { name: 'Redo' }));
    expect(session.state.canUndo).toBe(true);
  });

  it('filters the list by the find field and selects the first match with Enter', async () => {
    await open();
    await go(LIST);
    const find = screen.getByLabelText('Find');
    await fireEvent.input(find, { target: { value: 'two' } });
    expect(rows()).toHaveLength(2);
    await fireEvent.keyDown(find, { key: 'Enter' });
    const inspector = screen.getByRole('complementary', { name: 'Inspector' });
    expect((within(inspector).getByLabelText('label') as HTMLInputElement).value).toBe('Two');
    await fireEvent.input(find, { target: { value: 'zzz' } });
    expect(screen.getByText(/No matching entries/)).toBeTruthy();
    await fireEvent.keyDown(find, { key: 'Enter' });
    await fireEvent.input(find, { target: { value: '' } });
    expect(rows()).toHaveLength(3);
  });

  it('shows the list when the find text is typed on another view, and the current setting in the inspector', async () => {
    await open();
    await fireEvent.input(screen.getByLabelText('Find'), { target: { value: 'one' } });
    expect(within(nav()).getByRole('button', { name: LIST }).getAttribute('aria-current')).toBe('page');
    await go('Settings');
    await fireEvent.focusIn(screen.getByRole('combobox', { name: 'theme' }));
    expect(screen.getByRole('heading', { name: 'theme' })).toBeTruthy();
    await fireEvent.focusIn(document.body);
  });

  it('hands one save request to the Platform for each save action, and offers no write action', async () => {
    const { platform } = await open();
    const bar = screen.getByRole('toolbar', { name: 'Actions' });
    await fireEvent.click(within(bar).getByRole('button', { name: 'Save as JSON' }));
    await waitFor(() => expect(platform.saved).toHaveLength(1));
    await fireEvent.click(within(bar).getByRole('button', { name: 'Save edited file' }));
    await waitFor(() => expect(platform.saved).toHaveLength(2));
    expect(within(bar).getAllByRole('button').map((b) => b.textContent)).toEqual(['Open', 'Undo', 'Redo', 'Save edited file', 'Save as JSON']);
  });

  it('shows the error state of a refused open and keeps the shell standing', async () => {
    const api = fakeApi({
      detect: () => {
        throw new Error('not a known file');
      },
    });
    const platform = fakePlatform({ files: [file('bad.bin', [0, 1, 2])] });
    render(AdvancedShell, { props: { api, platform } });
    await fireEvent.click(screen.getByRole('button', { name: 'Open a file…' }));
    expect((await screen.findByRole('alert')).textContent).toContain('bad.bin');
    expect(screen.getByRole('heading', { name: 'Open a codeplug file' })).toBeTruthy();
    expect(status().textContent).toContain('No file');
  });

  it('shows the result of a read from the radio panel and opens the image', async () => {
    render(AdvancedShell, { props: { api: fakeApi(), platform: fakePlatform() } });
    await go('Read');
    await fireEvent.click(screen.getByRole('button', { name: 'Read from the radio…' }));
    await waitFor(() => expect(status().textContent).toContain('Read done'));
    expect(within(nav()).getByRole('button', { name: 'Overview' }).getAttribute('aria-current')).toBe('page');
  });

  it('reports a cancelled read in the radio item', async () => {
    const api = fakeApi();
    const platform = fakePlatform({ transport: null });
    render(AdvancedShell, { props: { api, platform } });
    await go('Read');
    await fireEvent.click(screen.getByRole('button', { name: 'Read from the radio…' }));
    await waitFor(() => expect(status().textContent).toContain('Read cancelled'));
  });

  it('sets the scheme and density attributes on its root and renders the header slot, or its default header', () => {
    const header = createRawSnippet(() => ({ render: () => '<span>Product header</span>' }));
    const { container, unmount } = render(AdvancedShell, { props: { api: fakeApi(), platform: fakePlatform(), scheme: 'dark', density: 'compact', header } });
    const root = container.querySelector('.rp-shell') as HTMLElement;
    expect(root.getAttribute('data-rp-scheme')).toBe('dark');
    expect(root.getAttribute('data-rp-density')).toBe('compact');
    expect(root.querySelector('header')?.textContent).toContain('Product header');
    unmount();
    const plain = render(AdvancedShell, { props: { api: fakeApi(), platform: fakePlatform() } });
    const bare = plain.container.querySelector('.rp-shell') as HTMLElement;
    expect(bare.hasAttribute('data-rp-scheme')).toBe(false);
    expect(bare.querySelector('header')?.textContent).toContain('rigpack');
  });

  it('follows the findings of the current report after an edit', async () => {
    const found = [finding({ code: 'after-edit-code' })];
    const check = (bytes: unknown) => {
      const edited = new TextDecoder().decode(bytes as Uint8Array).includes('edited');
      return { format: 'madeup_img', findings: edited ? found : [], notes: [], ok: !edited };
    };
    await open({ check });
    expect(screen.queryByRole('region', { name: 'Findings' })).toBeNull();
    await go(LIST);
    await fireEvent.click(screen.getByText('Two'));
    await fireEvent.input(screen.getByLabelText('label'), { target: { value: 'Zwei' } });
    await fireEvent.change(screen.getByLabelText('label'));
    expect(screen.getByRole('region', { name: 'Findings' }).textContent).toContain('after-edit-code');
    expect(status().textContent).toContain('1 finding');
    await fireEvent.click(screen.getByRole('button', { name: 'Undo' }));
    expect(screen.queryByRole('region', { name: 'Findings' })).toBeNull();
    expect(status().textContent).toContain('No findings');
  });

  it('shows why a list cannot be read instead of an empty table', async () => {
    await open({
      channelsGet: () => {
        throw new Error('no template for the redacted secret');
      },
    });
    await go(LIST);
    expect(screen.getByRole('alert').textContent).toContain('no template for the redacted secret');
    expect(screen.queryByText('This list is empty.')).toBeNull();
  });

  it('shows the refusal of an edit in the inspector, not as a banner', async () => {
    await open({ channelsSet: () => ({ document: null, applied: false, created: false, changed: [], findings: [finding({ code: 'refused-code' })] }) });
    await go(LIST);
    await fireEvent.click(screen.getByText('One'));
    await fireEvent.input(screen.getByLabelText('label'), { target: { value: 'Nope' } });
    await fireEvent.change(screen.getByLabelText('label'));
    const alerts = screen.getAllByRole('alert');
    expect(alerts).toHaveLength(1);
    expect(alerts[0]!.textContent).toContain('refused-code');
  });
});

describe('the link of a finding on a locked setting', () => {
  const made = { type: 'u8', choices: null, range: null, unit: null, read_only: false, editable: false, blocked_by: 'made_mode', condition: null, effects: [] };
  const refs = [{ list: LIST, base: 0, none: [] }];
  it.each([
    ['collection', { ...made, key: 'made_scan', references: refs, limits: { capacity: 3 }, value: [0] }],
    ['single reference', { ...made, key: 'made_lead', references: refs, value: 0 }],
    ['read-only collection', { ...made, key: 'made_fixed', read_only: true, blocked_by: null, references: refs, limits: { capacity: 3 }, value: [0] }],
  ] as const)('selects the setting and puts the focus on its row (%s)', async (_kind, setting) => {
    await open({
      settingsGet: () => ({ pack: 'madeup', setting: null, settings: [setting] }),
      check: () => ({ format: 'madeup_img', findings: [finding({ path: `settings.${setting.key}` })], notes: [], ok: false }),
    });
    await fireEvent.click(screen.getByRole('button', { name: new RegExp(`settings\\.${setting.key}`) }));
    const row = () => screen.getByRole('group', { name: `Details of ${setting.key}` });
    await waitFor(() => expect(document.activeElement).toBe(row()));
    expect(within(screen.getByRole('complementary', { name: 'Inspector' })).getByRole('heading', { name: setting.key })).toBeTruthy();
    if (!setting.read_only) expect(screen.getByRole('complementary', { name: 'Inspector' }).textContent).toContain('locked by made_mode');
  });
});

describe('AdvancedShell with product navigation and views', () => {
  const probe = (over: Partial<ProductView> = {}): ProductView => ({ id: 'probe', label: 'Probe', component: Probe, needsDocument: true, ...over });
  const entry = (button: string): HTMLButtonElement => within(nav()).getByRole('button', { name: button }) as HTMLButtonElement;

  it('shows the label of a list entry in place of the derived one, and opens the list', async () => {
    const navigation: NavigationEntry[] = [
      { id: 'a', label: 'Channel table', list: LIST },
      { id: 'b', label: 'Gone', list: 'madeup.not_a_list' },
    ];
    await open({}, { navigation });
    expect(within(nav()).getAllByRole('button').map((b) => b.textContent)).toEqual([
      'Findings',
      'Overview',
      'Channel table',
      'Settings',
      'Bytes',
      'Diff',
      'Export / import',
      'Read',
    ]);
    await go('Channel table');
    expect(entry('Channel table').getAttribute('aria-current')).toBe('page');
    expect(rows().length).toBeGreaterThan(1);
  });

  it('disables a view that needs a document until one is open, and passes the session, the API object and the platform', async () => {
    const api = fakeApi();
    const platform = fakePlatform({ files: [file('made.bin')] });
    const session = createSession(api);
    seen.length = 0;
    render(AdvancedShell, { props: { api, platform, session, views: [probe(), probe({ id: 'free', label: 'Free', needsDocument: false })] } });
    expect(entry('Probe').disabled).toBe(true);
    expect(entry('Free').disabled).toBe(false);
    await go('Free');
    expect(screen.getByTestId('probe')).toBeTruthy();
    await fireEvent.click(within(screen.getByRole('toolbar', { name: 'Actions' })).getByRole('button', { name: 'Open' }));
    await waitFor(() => expect(session.state.source).not.toBeNull());
    expect(entry('Probe').disabled).toBe(false);
    await go('Probe');
    expect(entry('Probe').getAttribute('aria-current')).toBe('page');
    const last = seen[seen.length - 1];
    expect(last?.session).toBe(session);
    expect(last?.api).toBe(api);
    expect(last?.platform).toBe(platform);
    // closing the document shows the welcome panel in place of the view that needs one
    session.close();
    await waitFor(() => expect(screen.getByRole('heading', { name: 'Open a codeplug file' })).toBeTruthy());
    expect(screen.queryByTestId('probe')).toBeNull();
  });

  it('lists a view that no entry names after the list entries, and undoes an edit of the view', async () => {
    const { session } = await open({}, { views: [probe()] });
    expect(within(nav()).getAllByRole('button').map((b) => b.textContent)).toEqual([
      'Findings',
      'Overview',
      LIST,
      'Probe',
      'Settings',
      'Bytes',
      'Diff',
      'Export / import',
      'Read',
    ]);
    await go('Probe');
    await fireEvent.click(screen.getByRole('button', { name: 'Probe edit' }));
    expect(session.state.canUndo).toBe(true);
    const bar = screen.getByRole('toolbar', { name: 'Actions' });
    await fireEvent.click(within(bar).getByRole('button', { name: 'Undo' }));
    expect(session.state.canRedo).toBe(true);
    await fireEvent.click(within(bar).getByRole('button', { name: 'Redo' }));
    expect(session.state.canUndo).toBe(true);
  });

  it('keeps a product view with the id of a kit view apart from the kit view', async () => {
    await open({}, { views: [probe({ id: 'settings', label: 'Mine' })] });
    await go('Mine');
    expect(screen.getByTestId('probe')).toBeTruthy();
    await go('Settings');
    expect(screen.queryByTestId('probe')).toBeNull();
    expect(entry('Settings').getAttribute('aria-current')).toBe('page');
    expect(entry('Mine').getAttribute('aria-current')).toBeNull();
  });
});
