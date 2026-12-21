// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from '@testing-library/svelte';
import { afterEach, describe, expect, it, vi } from 'vitest';
import MembershipEditor from '../../src/components/MembershipEditor.svelte';
import { membersOf } from '../../src/logic/refs.js';
import { ref, resolve, resolveSub } from './refs-support.js';

afterEach(cleanup);

const props = (value: number[], over: object = {}) => {
  const resolved = resolve(ref('aa'));
  return { field: { key: 'm', type: 'u8', limits: { capacity: 2, minimum: 1 } }, resolved, value, members: membersOf(resolved, value), name: 'Members', id: 'i', editable: true, commit: vi.fn(() => null as string | null), ...over };
};

describe('MembershipEditor', () => {
  it('disables add at the capacity with the reason, and keeps remove at the minimum', () => {
    render(MembershipEditor, { props: props([0, 1]) });
    expect((screen.getByRole('button', { name: 'Add to Members' }) as HTMLButtonElement).disabled).toBe(true);
    expect(screen.getByText('No member can be added: the capacity of 2 is reached.')).toBeTruthy();
    cleanup();
    render(MembershipEditor, { props: props([0]) });
    expect((screen.getByRole('button', { name: /^Remove 0: One/ }) as HTMLButtonElement).disabled).toBe(false);
  });

  it('adds a chosen target that is no member, removes one element and shows a refusal', async () => {
    const commit = vi.fn(() => 'refused by the core' as string | null);
    render(MembershipEditor, { props: props([0], { commit }) });
    const add = screen.getByRole('combobox', { name: 'Add to Members' });
    expect((screen.getByRole('option', { name: '0: One (already a member)' }) as HTMLOptionElement).disabled).toBe(true);
    await fireEvent.change(add, { target: { value: '1' } });
    await fireEvent.click(screen.getByRole('button', { name: 'Add to Members' }));
    expect(commit).toHaveBeenLastCalledWith([0, 1]);
    expect(screen.getByRole('alert').textContent).toBe('refused by the core');
    await fireEvent.click(screen.getByRole('button', { name: /^Remove/ }));
    expect(commit).toHaveBeenLastCalledWith([]);
  });

  it('shows the members of a locked field without controls, with the reason', () => {
    render(MembershipEditor, { props: props([0], { editable: false, reason: 'locked by x' }) });
    expect(screen.queryByRole('button')).toBeNull();
    expect(screen.getByText('locked by x')).toBeTruthy();
    expect(screen.getByText('0: One')).toBeTruthy();
  });

  it('puts the focus on the previous member after the last one is removed, else on the add control', async () => {
    const first = props([0, 1]);
    const view = render(MembershipEditor, { props: first });
    // the owner of the value renders the collection again with what was stored
    first.commit.mockImplementation(() => {
      const left = first.commit.mock.calls.length === 1 ? [0] : [];
      void view.rerender({ ...first, value: left, members: membersOf(first.resolved, left) });
      return null;
    });
    await fireEvent.click(screen.getByRole('button', { name: /^Remove 1: .*, place 2/ }));
    await vi.waitFor(() => expect(document.activeElement).toBe(screen.getByRole('button', { name: /^Remove 0: One/ })));
    await fireEvent.click(screen.getByRole('button', { name: /^Remove 0: One/ }));
    await vi.waitFor(() => expect(document.activeElement).toBe(screen.getByRole('combobox', { name: 'Add to Members' })));
  });

  it('shows the marked substitute of an empty name in the member, its controls and the choices', async () => {
    const resolved = resolveSub(ref('ss', { name_key: 'name', substitute_key: 'freq' }));
    const commit = vi.fn(() => null as string | null);
    const value = [1];
    render(MembershipEditor, { props: { field: { key: 'm', type: 'u8' }, resolved, value, members: membersOf(resolved, value), name: 'Members', id: 'i', editable: true, commit } });
    expect(screen.getByText('1: 433.000 MHz (substitute)')).toBeTruthy();
    // the mark is part of the accessible name of the member's control
    expect(screen.getByRole('button', { name: 'Remove 1: 433.000 MHz (substitute), place 1, from Members' })).toBeTruthy();
    expect(screen.getByRole('option', { name: '1: 433.000 MHz (substitute) (already a member)' })).toBeTruthy();
    await fireEvent.change(screen.getByRole('combobox', { name: 'Add to Members' }), { target: { value: '2' } });
    await fireEvent.click(screen.getByRole('button', { name: 'Add to Members' }));
    expect(commit).toHaveBeenLastCalledWith([1, 2]);
  });
});
