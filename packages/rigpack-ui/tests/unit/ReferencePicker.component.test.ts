// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from '@testing-library/svelte';
import { afterEach, describe, expect, it, vi } from 'vitest';
import ReferencePicker from '../../src/components/ReferencePicker.svelte';
import { ref, resolve } from './refs-support.js';

afterEach(cleanup);

const select = (name = 'Lead') => screen.getByRole('combobox', { name }) as HTMLSelectElement;

describe('ReferencePicker', () => {
  it('offers none only with none values, writes the first and shows any of them as none', async () => {
    const commit = vi.fn(() => null);
    render(ReferencePicker, { props: { resolved: resolve(ref('aa', { none: [255, 254] })), name: 'Lead', id: 'i', value: 254, commit } });
    expect(select().value).toBe('none');
    await fireEvent.change(select(), { target: { value: '1' } });
    await fireEvent.change(select(), { target: { value: 'none' } });
    expect(commit.mock.calls).toEqual([
      [1, {}],
      [255, {}],
    ]);
    cleanup();
    render(ReferencePicker, { props: { resolved: resolve(ref('aa')), name: 'Lead', id: 'i', value: 0, commit } });
    expect(screen.queryByRole('option', { name: 'None' })).toBeNull();
  });

  it('keeps a missing or special value until another one is picked, and shows a refusal', async () => {
    const commit = vi.fn(() => 'the core refused it');
    render(ReferencePicker, { props: { resolved: resolve(ref('aa', { keep: [200] })), name: 'Lead', id: 'i', value: 9, commit } });
    expect(select().value).toBe('now');
    expect(screen.getByText(/The entry does not exist/)).toBeTruthy();
    expect(commit).not.toHaveBeenCalled();
    await fireEvent.change(select(), { target: { value: '1' } });
    expect((await screen.findByRole('alert')).textContent).toBe('the core refused it');
    expect(select().value).toBe('now');
  });

  it('takes the target list first for a tagged reference and sends the tag with the target', async () => {
    const commit = vi.fn(() => null);
    const resolved = resolve(ref('aa', { tag: { key: 'kind', value: 0 } }), ref('bb', { tag: { key: 'kind', value: 1 } }));
    render(ReferencePicker, { props: { resolved, name: 'Lead', id: 'i', value: 1, holder: { kind: 0 }, commit } });
    await fireEvent.change(screen.getByRole('combobox', { name: 'Target list of Lead' }), { target: { value: '1' } });
    expect(commit).not.toHaveBeenCalled();
    await fireEvent.change(select(), { target: { value: '7' } });
    expect(commit).toHaveBeenCalledWith(7, { kind: 1 });
  });

  it('writes {index, name} for a reference with a name key', async () => {
    const commit = vi.fn(() => null);
    render(ReferencePicker, { props: { resolved: resolve(ref('aa', { name_key: 'name', none: [255] })), name: 'Lead', id: 'i', value: { index: 0, name: 'One' }, commit } });
    expect(select().value).toBe('0');
    await fireEvent.change(select(), { target: { value: '1' } });
    expect(commit).toHaveBeenCalledWith({ index: 1, name: 'Two' }, {});
  });
});
