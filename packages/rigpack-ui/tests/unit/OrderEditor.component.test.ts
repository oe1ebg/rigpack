// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from '@testing-library/svelte';
import { afterEach, describe, expect, it, vi } from 'vitest';
import OrderEditor from '../../src/components/OrderEditor.svelte';

afterEach(cleanup);

const button = (name: RegExp) => screen.getByRole('button', { name }) as HTMLButtonElement;

describe('OrderEditor', () => {
  it('moves to the neighbouring place and disables the moves past the ends', async () => {
    const onmove = vi.fn();
    render(OrderEditor, { props: { index: 0, count: 2, member: 'A', name: 'Members', onmove } });
    expect(button(/^Move up A in Members/).disabled).toBe(true);
    await fireEvent.click(button(/^Move down/));
    expect(onmove).toHaveBeenCalledWith(0, 1);
    cleanup();
    render(OrderEditor, { props: { index: 1, count: 2, member: 'B', name: 'Members', onmove } });
    expect(button(/^Move down/).disabled).toBe(true);
  });
});
