// The states of the rendered grid rows that the SVAR grid does not give (ADR 0045): it sets `aria-selected` only in tree mode,
// and it counts only the rows it has rendered. A Svelte action over the grid box: it writes `aria-selected`, `aria-rowindex`
// and `aria-rowcount` from the kit's view and selection, again after each change of the grid's elements.

export interface GridAria {
  /** The row ids of the view, in its order. */
  rows: readonly number[];
  /** The row ids of the selected entries. */
  selected: readonly number[];
}

export function gridAria(node: HTMLElement, value: GridAria): { update: (next: GridAria) => void; destroy: () => void } {
  let index = new Map<number, number>();
  let selected = new Set<number>();
  let count = 0;
  const set = (el: Element, name: string, text: string): void => {
    if (el.getAttribute(name) !== text) el.setAttribute(name, text);
  };
  const mark = (): void => {
    const grid = node.querySelector('[role="grid"], [role="treegrid"]');
    if (!grid) return;
    // the header row is row 1
    set(grid, 'aria-rowcount', String(count + 1));
    grid.querySelectorAll('[role="row"]').forEach((row) => {
      const id = row.getAttribute('data-id');
      if (id === null) return set(row, 'aria-rowindex', '1');
      const at = index.get(Number(id));
      if (at !== undefined) set(row, 'aria-rowindex', String(at + 2));
      set(row, 'aria-selected', String(selected.has(Number(id))));
    });
  };
  const update = (next: GridAria): void => {
    index = new Map(next.rows.map((id, i) => [id, i] as const));
    selected = new Set(next.selected);
    count = next.rows.length;
    mark();
  };
  const watch = new MutationObserver(mark);
  watch.observe(node, { subtree: true, childList: true, attributes: true, attributeFilter: ['aria-rowcount', 'aria-rowindex', 'aria-selected', 'data-id'] });
  update(value);
  return { update, destroy: () => watch.disconnect() };
}
