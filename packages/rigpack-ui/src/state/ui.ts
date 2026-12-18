// The shared UI state (SPEC R15, ADR 0043): what the shells show of the session, not the session itself. It holds the current
// view or list, the selected entry, the current setting, the find text and the radio status. It keeps no document and no edit
// rule: every change of the document goes through the session's edit functions. No Svelte import.
import { writable } from '../logic/store.js';
import type { ColumnFilters, SortState } from './gridView.js';
import type { ActiveTask } from './tasks.js';
import type { Readable } from '../logic/store.js';

export type RadioPhase = 'none' | 'reading' | 'done' | 'failed' | 'cancelled';

export interface RadioStatus {
  phase: RadioPhase;
  /** The text of the status item. */
  text: string;
}

export type ViewId = 'findings' | 'overview' | 'list' | 'settings' | 'bytes' | 'diff' | 'export' | 'radio' | 'write';

export interface UiState {
  view: ViewId;
  /** The channel list of the `list` view; `null` when none is chosen. */
  list: string | null;
  /** The position of the selected entry in the list; `null` when none is selected. */
  entry: number | null;
  /** The key of the current setting; `null` when none is. */
  setting: string | null;
  find: string;
  /** The positions of all selected entries of the list (the selected entry is among them); empty when none is selected. */
  selection: readonly number[];
  /** The sort of the grid; `null` shows the stored order. A view setting only: it never changes the document. */
  sort: SortState | null;
  /** The column filters of the grid, a text per column key. A view setting only. */
  filters: ColumnFilters;
  /** A request to put the focus on a field of the inspector; `n` counts the requests so the same field can be asked again. */
  focus: { field: string; n: number } | null;
  /** The search text of the Settings view; a view setting only. */
  settingsFind: string;
  /** A request to put the focus on a setting of the form; the form takes it once. */
  settingFocus: { key: string } | null;
  radio: RadioStatus;
  /** The task of the simplified shell that is open, with its step; `null` shows the landing page. */
  task?: ActiveTask | null;
  /**
   * The id of the selected product view of the advanced shell; `null` when a kit view is shown. Product views live in a
   * namespace of their own, so an id never collides with a `ViewId`.
   */
  product?: string | null;
}

export const NO_RADIO: RadioStatus = { phase: 'none', text: 'No radio' };

export const radioStatus = (phase: RadioPhase): RadioStatus => {
  switch (phase) {
    case 'none':
      return NO_RADIO;
    case 'reading':
      return { phase, text: 'Reading' };
    case 'done':
      return { phase, text: 'Read done' };
    case 'failed':
      return { phase, text: 'Read failed' };
    case 'cancelled':
      return { phase, text: 'Read cancelled' };
  }
};

export type WriteStatusPhase = 'none' | 'planning' | 'planned' | 'running' | 'done' | 'failed';

export interface WriteStatus {
  phase: WriteStatusPhase;
  /** The text of the status item: its own texts, apart from the read texts. */
  text: string;
}

export const NO_WRITE: WriteStatus = { phase: 'none', text: 'No write' };

/** The status of a write run, from the phase of the write controller (`idle` is no status). */
export const writeStatus = (phase: 'idle' | 'planning' | 'planned' | 'running' | 'done' | 'failed'): WriteStatus => {
  switch (phase) {
    case 'idle':
      return NO_WRITE;
    case 'planning':
      return { phase, text: 'Planning a write' };
    case 'planned':
      return { phase, text: 'Write planned' };
    case 'running':
      return { phase, text: 'Writing' };
    case 'done':
      return { phase, text: 'Write done' };
    case 'failed':
      return { phase, text: 'Write failed' };
  }
};

const INITIAL: UiState = {
  view: 'overview',
  list: null,
  entry: null,
  setting: null,
  find: '',
  selection: [],
  sort: null,
  filters: {},
  focus: null,
  settingsFind: '',
  settingFocus: null,
  radio: NO_RADIO,
};

export class UiStore implements Readable<UiState> {
  private readonly store = writable<UiState>(INITIAL);
  subscribe = this.store.subscribe.bind(this.store);

  get state(): UiState {
    return this.store.get();
  }

  private patch(p: Partial<UiState>): void {
    this.store.set({ ...this.state, ...p });
  }

  /** Show a view; a view other than a list keeps the list and entry for the way back. */
  selectView(view: ViewId): void {
    this.patch({ view, product: null });
  }

  /** Show a product view of the host (a name space of its own, apart from the kit views). */
  selectProductView(id: string): void {
    this.patch({ product: id });
  }

  /** Show a channel list; the entry selection starts again. */
  selectList(list: string): void {
    this.patch({ view: 'list', list, product: null, entry: null, selection: [], sort: null, filters: {}, focus: null });
  }

  selectEntry(entry: number | null): void {
    this.patch({ entry, selection: entry === null ? [] : [entry] });
  }

  /** Select several entries; the last one is the current entry. */
  selectEntries(positions: readonly number[]): void {
    const last = positions[positions.length - 1];
    this.patch({ entry: last ?? null, selection: [...positions] });
  }

  setSort(sort: SortState | null): void {
    this.patch({ sort });
  }

  setFilters(filters: ColumnFilters): void {
    this.patch({ filters });
  }

  /** Ask the inspector to focus a field. */
  focusField(field: string): void {
    this.patch({ focus: { field, n: (this.state.focus?.n ?? 0) + 1 } });
  }

  /** Show every entry again: the search, the filters and the sort are cleared. The document is not touched. */
  clearView(): void {
    this.patch({ find: '', sort: null, filters: {} });
  }

  setSettingsFind(settingsFind: string): void {
    this.patch({ settingsFind });
  }

  /** Show the Settings view with `key` as the current setting and ask for the focus on it. */
  openSetting(key: string): void {
    this.patch({ view: 'settings', product: null, setting: key, settingFocus: { key } });
  }

  /** The focus request was served. */
  settingFocused(): void {
    this.patch({ settingFocus: null });
  }

  selectSetting(setting: string | null): void {
    this.patch({ setting });
  }

  setFind(find: string): void {
    this.patch({ find });
  }

  setRadio(radio: RadioStatus): void {
    this.patch({ radio });
  }

  setTask(task: ActiveTask | null): void {
    this.patch({ task });
  }

  /** Forget the selection (a file was closed or replaced). */
  reset(): void {
    this.store.set({ ...INITIAL, radio: this.state.radio });
  }
}

export function createUiState(): UiStore {
  return new UiStore();
}
