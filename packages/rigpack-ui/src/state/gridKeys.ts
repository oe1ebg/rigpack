// The row keys of the entry grid (SPEC R15): which entries Arrow Up, Arrow Down, Home, End and Shift+Arrow select. Pure; the
// order is the order of the view, and the current entry is the last of the selection.
export const ROW_KEYS = ['arrowup', 'arrowdown', 'home', 'end', 'shift+arrowup', 'shift+arrowdown'] as const;
export type RowKey = (typeof ROW_KEYS)[number];

/** The extended selection that the last Shift+Arrow made: where it started and what it selected. */
export interface RowRange {
  anchor: number;
  selection: string;
}

export interface RowStep {
  /** The positions to select; the current entry is the last. */
  selection: number[];
  cursor: number;
  range: RowRange | null;
}

/**
 * The start of a selection that no Shift+Arrow made, for example by a Shift+click. For one contiguous block of the view it
 * is the end away from the current row (the first row when the current row is inside); else it is the current row.
 */
function startOf(order: readonly number[], selection: readonly number[], at: number): number {
  const held = order.flatMap((p, i) => (selection.includes(p) ? [i] : []));
  const first = held[0] ?? at;
  const end = held[held.length - 1] ?? at;
  const block = held.includes(at) && end - first === held.length - 1;
  return order[block ? (at === first ? end : first) : at] as number;
}

/** The selection after a key, or `null` when the key changes nothing. `order` holds the positions of the visible rows. */
export function rowKey(order: readonly number[], selection: readonly number[], current: number | null, range: RowRange | null, key: RowKey): RowStep | null {
  if (order.length === 0) return null;
  const last = order.length - 1;
  const at = current === null ? -1 : order.indexOf(current);
  const down = key.endsWith('arrowdown');
  let to: number;
  if (key === 'home') to = 0;
  else if (key === 'end') to = last;
  else if (at < 0) to = down ? 0 : last;
  else to = Math.min(last, Math.max(0, at + (down ? 1 : -1)));
  const cursor = order[to] as number;
  if (!key.startsWith('shift+') || at < 0) return { selection: [cursor], cursor, range: null };
  if (to === at) return null;
  // the range goes on while the selection is still the one it made; else it starts where the selection started
  const kept = range !== null && range.selection === selection.join() && order.includes(range.anchor);
  const anchor = kept ? range.anchor : startOf(order, selection, at);
  const from = order.indexOf(anchor);
  const picked = order.slice(Math.min(from, to), Math.max(from, to) + 1);
  if (to < from) picked.reverse();
  return { selection: picked, cursor, range: { anchor, selection: picked.join() } };
}
