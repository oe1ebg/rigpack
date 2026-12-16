// The view of a channel list in the grid (SPEC R15): which entries are visible and in which order after the find, the column
// filters and the sort. Pure; no Svelte, no SVAR. The view never changes the document: the grid shows what this module says, so
// it holds no second copy of the document that could differ from the session.
import type { ChannelList } from 'rigpack-js';
import type { Column } from '../logic/channels.js';
import { shownText } from '../logic/channels.js';
import type { Rec } from '../logic/doc.js';
import { findEntries } from './find.js';
import type { Match } from './find.js';

export type SortDirection = 'asc' | 'desc';

export interface SortState {
  key: string;
  direction: SortDirection;
}

/** The filter text of each column that has one; an empty text is no filter. */
export type ColumnFilters = Readonly<Record<string, string>>;

export interface ViewOptions {
  find: string;
  sort: SortState | null;
  filters: ColumnFilters;
}

export interface GridRows {
  rows: Match[];
  /** The number of entries of the list. */
  total: number;
  /** The text for the user: "3 of 10 entries". */
  count: string;
}

/** The next sort of a column header: ascending, then descending, then the stored order. */
export function nextSort(current: SortState | null, key: string): SortState | null {
  if (current?.key !== key) return { key, direction: 'asc' };
  return current.direction === 'asc' ? { key, direction: 'desc' } : null;
}

/** The `aria-sort` value of a column header. */
export function ariaSort(current: SortState | null, key: string): 'ascending' | 'descending' | 'none' {
  if (current?.key !== key) return 'none';
  return current.direction === 'asc' ? 'ascending' : 'descending';
}

function compare(a: unknown, b: unknown, text: (v: unknown) => string): number {
  if (typeof a === 'number' && typeof b === 'number') return a - b;
  if (typeof a === 'boolean' && typeof b === 'boolean') return Number(a) - Number(b);
  return text(a).localeCompare(text(b), undefined, { numeric: true, sensitivity: 'base' });
}

/**
 * The visible entries in display order. A number sorts by its document value, not by its display text. Equal values keep their
 * stored order, in both directions. A search and a filter combine; both only hide entries.
 */
export function gridRows(entries: readonly Rec[], columns: readonly Column[], options: ViewOptions): GridRows {
  const byKey = new Map(columns.map((c) => [c.key, c] as const));
  let rows = findEntries(entries, columns, options.find, shownText);
  for (const [key, text] of Object.entries(options.filters)) {
    const needle = text.trim().toLowerCase();
    const column = byKey.get(key);
    if (needle === '' || !column) continue;
    rows = rows.filter(({ entry }) => shownText(entry, column).toLowerCase().includes(needle));
  }
  const sort = options.sort;
  const column = sort ? byKey.get(sort.key) : undefined;
  if (sort && column) {
    const sign = sort.direction === 'asc' ? 1 : -1;
    const text = (v: unknown): string => shownText({ [column.key]: v }, column);
    rows = rows
      .map((row, order) => ({ row, order }))
      .sort((x, y) => sign * compare(x.row.entry[column.key], y.row.entry[column.key], text) || x.order - y.order)
      .map((e) => e.row);
  }
  const total = entries.length;
  return { rows, total, count: `${rows.length} of ${total} ${total === 1 ? 'entry' : 'entries'}` };
}

/** Whether the user has narrowed or reordered the view: the stored order is not shown as it is. */
export function viewIsChanged(options: ViewOptions): boolean {
  return options.sort !== null || options.find.trim() !== '' || Object.values(options.filters).some((t) => t.trim() !== '');
}

/** Whether an entry is among the visible rows. */
export function isVisible(rows: readonly Match[], index: number): boolean {
  return rows.some((r) => r.index === index);
}

export interface MoveRule {
  /** Move by one place up or down: lists addressed by position, in the stored order. */
  step: boolean;
  /** Move to a given place (a position, or a free slot). */
  to: boolean;
  /** Why an action is not available; empty when all that the list allows are. */
  reason: string;
}

/**
 * Which move controls a list offers. A list addressed by id has no move. Moving up or down needs the stored order in view: it is
 * not offered while the user sorts or filters. The core decides every other refusal (a sort rule, a secret field).
 */
export function moveRule(list: ChannelList, options: ViewOptions): MoveRule {
  if (list.address === 'id') return { step: false, to: false, reason: 'The entries of this list are addressed by id: their place is not changed.' };
  if (list.address === 'slot') return { step: false, to: true, reason: 'Entries of this list move to a free slot.' };
  if (viewIsChanged(options)) return { step: false, to: true, reason: 'Clear the search, filter and sort to move an entry up or down.' };
  return { step: true, to: true, reason: '' };
}
