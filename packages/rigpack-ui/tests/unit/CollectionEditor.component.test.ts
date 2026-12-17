// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from '@testing-library/svelte';
import { afterEach, describe, expect, it, vi } from 'vitest';
import CollectionEditor from '../../src/components/CollectionEditor.svelte';
import { ref, resolve } from './refs-support.js';

afterEach(cleanup);

describe('CollectionEditor', () => {
  it('swaps a member with its neighbour, announces the place and keeps the focus on the member', async () => {
    const resolved = resolve(ref('aa'));
    const field = { key: 'm', type: 'u8' };
    let value = [0, 1, 3];
    const commit = vi.fn((next: unknown[]) => {
      value = next as number[];
      return null;
    });
    const view = render(CollectionEditor, { props: { field, resolved, value, name: 'Members', id: 'i', commit } });
    await fireEvent.click(screen.getByRole('button', { name: 'Move down 0: One, place 1 in Members' }));
    await view.rerender({ field, resolved, value, name: 'Members', id: 'i', commit });
    expect(commit).toHaveBeenCalledWith([1, 0, 3]);
    expect(screen.getByText('0: One moved to place 2 of 3.')).toBeTruthy();
    await vi.waitFor(() => expect(document.activeElement?.getAttribute('aria-label')).toBe('Move down 0: One, place 2 in Members'));
  });

  it('offers no move for a bitmap', () => {
    render(CollectionEditor, { props: { field: { key: 'm', type: 'bitmap' }, resolved: resolve(ref('aa')), value: [0, 1], name: 'Members', id: 'i', commit: () => null } });
    expect(screen.queryByRole('button', { name: /^Move/ })).toBeNull();
    expect(screen.getByText('The order is not stored.')).toBeTruthy();
  });

  it('sends the tag of the chosen list with the first member, and keeps the list of a fixed or used tag', async () => {
    const resolved = resolve(ref('aa', { tag: { key: 'kind', value: 1 } }), ref('bb', { tag: { key: 'kind', value: 2 } }));
    const field = { key: 'm', type: 'u8' };
    const commit = vi.fn(() => null);
    const props = { field, resolved, name: 'Members', id: 'i', commit, holder: { kind: 1 } };
    const view = render(CollectionEditor, { props: { ...props, value: [] } });
    await fireEvent.change(screen.getByLabelText('Target list of Add to Members'), { target: { value: '1' } });
    await fireEvent.change(screen.getByRole('combobox', { name: 'Add to Members' }), { target: { value: '5' } });
    await fireEvent.click(screen.getByRole('button', { name: 'Add to Members' }));
    expect(commit).toHaveBeenCalledWith([5], { kind: 2 });
    await view.rerender({ ...props, value: [0] });
    expect(screen.queryByLabelText('Target list of Add to Members')).toBeNull();
    await view.rerender({ ...props, value: [], fixedTag: true });
    expect(screen.queryByLabelText('Target list of Add to Members')).toBeNull();
  });
});
