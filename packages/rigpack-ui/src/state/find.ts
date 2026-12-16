// The find function of the shared UI state (SPEC R15): which entries of a channel list match the find text. Pure; no Svelte.
import type { Column } from '../logic/channels.js';
import { cellText } from '../logic/channels.js';
import type { Rec } from '../logic/doc.js';

export interface Match {
  /** The position of the entry in the list. */
  index: number;
  entry: Rec;
}

/** The entries with a displayed value that contains `text`, ignoring case. An empty text matches every entry. */
export function findEntries(entries: readonly Rec[], columns: readonly Column[], text: string, shown: (entry: Rec, column: Column) => string = cellText): Match[] {
  const needle = text.trim().toLowerCase();
  const all = entries.map((entry, index) => ({ index, entry }));
  if (needle === '') return all;
  return all.filter(({ entry }) => columns.some((c) => shown(entry, c).toLowerCase().includes(needle)));
}
