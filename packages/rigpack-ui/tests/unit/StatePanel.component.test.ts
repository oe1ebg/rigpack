// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from '@testing-library/svelte';
import { afterEach, describe, expect, it, vi } from 'vitest';
import StatePanel from '../../src/components/StatePanel.svelte';

afterEach(cleanup);

describe('StatePanel', () => {
  it('gives a loading text the role status, an error text the role alert and an empty text no role', () => {
    render(StatePanel, { props: { kind: 'loading', text: 'made-up wait' } });
    expect(screen.getByRole('status').textContent).toBe('made-up wait');
    cleanup();
    render(StatePanel, { props: { kind: 'error', text: 'made-up failure' } });
    expect(screen.getByRole('alert').textContent).toBe('made-up failure');
    cleanup();
    render(StatePanel, { props: { kind: 'empty', text: 'made-up nothing' } });
    expect(screen.queryByRole('alert')).toBeNull();
    expect(screen.queryByRole('status')).toBeNull();
    expect(screen.queryByRole('button')).toBeNull();
  });

  it('runs an action', async () => {
    const run = vi.fn();
    render(StatePanel, { props: { kind: 'empty', text: 'x', actions: [{ label: 'Recover', run }] } });
    await fireEvent.click(screen.getByRole('button', { name: 'Recover' }));
    expect(run).toHaveBeenCalledOnce();
  });
});
