// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from '@testing-library/svelte';
import { afterEach, describe, expect, it, vi } from 'vitest';
import TargetChoices from '../../src/components/TargetChoices.svelte';
import { ref, resolve } from './refs-support.js';

afterEach(cleanup);

describe('TargetChoices', () => {
  it('searches without regard to case, shows the ineligible count and disables those entries', async () => {
    const onpick = vi.fn();
    const resolved = resolve(ref('bb', { eligible: [{ field: 'mode', op: 'ne', value: 'x' } as never] }));
    render(TargetChoices, { props: { resolved, name: 'Lead', id: 'i', list: 0, onlist: vi.fn(), selected: '', blank: 'Pick', none: true, now: null, onpick } });
    expect(screen.getByText('1 entry is not eligible.')).toBeTruthy();
    expect((screen.getByRole('option', { name: '5: Five (not eligible)' }) as HTMLOptionElement).disabled).toBe(true);
    await fireEvent.input(screen.getByRole('searchbox', { name: 'Search targets of Lead' }), { target: { value: 'SEV' } });
    expect(screen.queryByRole('option', { name: /Five/ })).toBeNull();
    await fireEvent.change(screen.getByRole('combobox', { name: 'Lead' }), { target: { value: '7' } });
    expect(onpick).toHaveBeenCalledWith('7');
  });
});
