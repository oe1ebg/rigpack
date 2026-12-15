// The shared UI state (SPEC R15, ADR 0043): what the shells show of the session, not the session itself. It holds the current
// view or list, the selected entry, the current setting, the find text and the radio status. It keeps no document and no edit
// rule: every change of the document goes through the session's edit functions. No Svelte import.
import { writable } from '../logic/store.js';
import type { Readable } from '../logic/store.js';

export type RadioPhase = 'none' | 'reading' | 'done' | 'failed' | 'cancelled';

export interface RadioStatus {
  phase: RadioPhase;
  /** The text of the status item. */
  text: string;
}

export type ViewId = 'overview' | 'list' | 'settings' | 'bytes' | 'diff' | 'export' | 'radio' | 'write';

export interface UiState {
  view: ViewId;
  /** The channel list of the `list` view; `null` when none is chosen. */
  list: string | null;
  /** The position of the selected entry in the list; `null` when none is selected. */
  entry: number | null;
  /** The key of the current setting; `null` when none is. */
  setting: string | null;
  find: string;
  radio: RadioStatus;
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

const INITIAL: UiState = { view: 'overview', list: null, entry: null, setting: null, find: '', radio: NO_RADIO };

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
    this.patch({ view });
  }

  /** Show a channel list; the entry selection starts again. */
  selectList(list: string): void {
    this.patch({ view: 'list', list, entry: null });
  }

  selectEntry(entry: number | null): void {
    this.patch({ entry });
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

  /** Forget the selection (a file was closed or replaced). */
  reset(): void {
    this.store.set({ ...INITIAL, radio: this.state.radio });
  }
}

export function createUiState(): UiStore {
  return new UiStore();
}
