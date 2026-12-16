// The grid states of the kit over made-up rows (state/gridAria.ts).
// @vitest-environment jsdom
import { describe, expect, it } from 'vitest';
import { gridAria } from '../../src/state/gridAria.js';

describe('state/gridAria', () => {
  it('marks every data row and counts the view with the header row, again after a change', async () => {
    const node = document.createElement('div');
    node.innerHTML = '<div role="grid" aria-rowcount="1"><div role="row"></div><div role="row" data-id="7" aria-rowindex="0"></div></div>';
    const action = gridAria(node, { rows: [3, 7], selected: [7] });
    const [header, row] = [...node.querySelectorAll('[role="row"]')];
    const grid = node.firstElementChild!;
    expect([grid.getAttribute('aria-rowcount'), header!.getAttribute('aria-rowindex'), row!.getAttribute('aria-rowindex'), row!.getAttribute('aria-selected')]).toEqual(['3', '1', '3', 'true']);
    expect(header!.hasAttribute('aria-selected')).toBe(false);
    row!.setAttribute('aria-rowindex', '0');
    await Promise.resolve();
    expect(row!.getAttribute('aria-rowindex')).toBe('3');
    action.update({ rows: [7], selected: [] });
    expect([grid.getAttribute('aria-rowcount'), row!.getAttribute('aria-rowindex'), row!.getAttribute('aria-selected')]).toEqual(['2', '2', 'false']);
    action.destroy();
  });
});
