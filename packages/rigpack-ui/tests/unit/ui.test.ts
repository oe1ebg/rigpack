import { describe, expect, it } from 'vitest';
import type { Column } from '../../src/logic/channels.js';
import { findEntries } from '../../src/state/find.js';
import { NO_RADIO, NO_WRITE, createUiState, radioStatus, writeStatus } from '../../src/state/ui.js';

const col = (key: string): Column => ({ key, type: 'text', kind: 'text', choices: null, readOnly: false, editable: true, blockedBy: null, reason: null, effects: [] });
const columns = [col('label'), col('mode')];
const entries = [
  { label: 'One', mode: 'alpha' },
  { label: 'Two', mode: 'beta' },
  { label: 'Three', mode: 'alpha' },
];

describe('the shared UI state', () => {
  it('starts on the overview with nothing selected and no radio', () => {
    const ui = createUiState();
    expect(ui.state).toEqual({ view: 'overview', list: null, entry: null, setting: null, find: '', selection: [], sort: null, filters: {}, focus: null, settingsFind: '', settingFocus: null, radio: NO_RADIO });
  });

  it('hands every change to its subscribers', () => {
    const ui = createUiState();
    const seen: string[] = [];
    const stop = ui.subscribe((s) => seen.push(`${s.view}/${s.list}/${s.entry}/${s.setting}/${s.find}/${s.radio.phase}`));
    ui.selectList('a.list');
    ui.selectEntry(2);
    ui.selectView('settings');
    ui.selectSetting('volume');
    ui.setFind('on');
    ui.setRadio(radioStatus('reading'));
    stop();
    ui.setFind('later');
    expect(seen.at(-1)).toBe('settings/a.list/2/volume/on/reading');
    expect(seen).toHaveLength(7);
  });

  it('starts the entry again with a list, and forgets the selection but not the radio status on reset', () => {
    const ui = createUiState();
    ui.selectList('a');
    ui.selectEntry(1);
    ui.selectList('b');
    expect(ui.state.entry).toBeNull();
    ui.selectEntry(0);
    ui.selectSetting('s');
    ui.setFind('x');
    ui.setRadio(radioStatus('done'));
    ui.reset();
    expect(ui.state).toEqual({ view: 'overview', list: null, entry: null, setting: null, find: '', selection: [], sort: null, filters: {}, focus: null, settingsFind: '', settingFocus: null, radio: radioStatus('done') });
  });

  it('names every radio phase', () => {
    expect(['none', 'reading', 'done', 'failed', 'cancelled'].map((p) => radioStatus(p as 'none').text)).toEqual([
      'No radio',
      'Reading',
      'Read done',
      'Read failed',
      'Read cancelled',
    ]);
  });
});

describe('findEntries', () => {
  it('returns every entry for an empty text', () => {
    expect(findEntries(entries, columns, '').map((m) => m.index)).toEqual([0, 1, 2]);
    expect(findEntries(entries, columns, '   ')).toHaveLength(3);
  });

  it('matches the displayed values, ignoring case, and keeps the positions', () => {
    expect(findEntries(entries, columns, 'ALPHA').map((m) => m.index)).toEqual([0, 2]);
    expect(findEntries(entries, columns, 'two')).toEqual([{ index: 1, entry: entries[1] }]);
    expect(findEntries(entries, columns, 'nothing')).toEqual([]);
  });
});

describe('writeStatus', () => {
  it('has texts of its own, apart from the read texts', () => {
    expect(writeStatus('idle')).toBe(NO_WRITE);
    const texts = (['planning', 'planned', 'running', 'done', 'failed'] as const).map((p) => writeStatus(p).text);
    expect(texts).toEqual(['Planning a write', 'Write planned', 'Writing', 'Write done', 'Write failed']);
    for (const p of ['none', 'reading', 'done', 'failed', 'cancelled'] as const) expect(texts).not.toContain(radioStatus(p).text);
    expect(writeStatus('running').phase).toBe('running');
  });
});

describe('the view state of the grid', () => {
  it('selects several entries (the last is current), keeps sort and filters, clears the view and counts focus requests', () => {
    const ui = createUiState();
    ui.selectList('made.list');
    ui.selectEntries([1, 3]);
    expect(ui.state.entry).toBe(3);
    expect(ui.state.selection).toEqual([1, 3]);
    ui.selectEntry(2);
    expect(ui.state.selection).toEqual([2]);
    ui.selectEntry(null);
    expect(ui.state.selection).toEqual([]);
    ui.setSort({ key: 'a', direction: 'desc' });
    ui.setFilters({ a: 'x' });
    ui.setFind('y');
    expect(ui.state.sort).toEqual({ key: 'a', direction: 'desc' });
    ui.clearView();
    expect(ui.state).toMatchObject({ find: '', sort: null, filters: {} });
    ui.focusField('name');
    ui.focusField('name');
    expect(ui.state.focus).toEqual({ field: 'name', n: 2 });
    ui.selectList('other');
    expect(ui.state.focus).toBeNull();
  });

  it('keeps a product view in a name space of its own, and any kit view or list replaces it', () => {
    const ui = createUiState();
    ui.selectView('settings');
    ui.selectProductView('settings');
    expect(ui.state).toMatchObject({ view: 'settings', product: 'settings' });
    ui.selectView('bytes');
    expect(ui.state.product).toBeNull();
    ui.selectProductView('mine');
    ui.selectList('tc.channels');
    expect(ui.state.product).toBeNull();
    ui.selectProductView('mine');
    ui.openSetting('volume');
    expect(ui.state.product).toBeNull();
    ui.selectProductView('mine');
    ui.reset();
    expect(ui.state.product ?? null).toBeNull();
  });
});
