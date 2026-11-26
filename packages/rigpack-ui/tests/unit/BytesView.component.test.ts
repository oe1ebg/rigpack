// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from '@testing-library/svelte';
import { afterEach, describe, expect, it } from 'vitest';
import BytesView from '../../src/components/BytesView.svelte';
import { createSession } from '../../src/logic/session.js';
import { openSession } from './component-support.js';
import { fakeApi, textFile } from './support.js';

afterEach(cleanup);

describe('BytesView', () => {
  it('colours each byte by its region kind and marks a byte in no region as unknown', () => {
    const { session } = openSession();
    const { container } = render(BytesView, { props: { st: session.state, session } });
    const kind = (offset: number) => container.querySelector(`[data-offset="${offset}"]`)?.getAttribute('data-kind');
    expect(kind(0)).toBe('structure');
    expect(kind(7)).toBe('structure');
    expect(kind(8)).toBe('decoded');
    expect(kind(12)).toBe('unknown');
    expect(container.querySelector('[data-offset="0"]')?.className).toContain('k-structure-bg');
    expect(screen.getByText(/do not tile the file/)).toBeTruthy();
  });

  it('says that a document has no bytes', () => {
    const session = createSession(fakeApi());
    expect(session.open('d.json', textFile('d.json', '{"radio":"x"}').bytes)).toBe(true);
    render(BytesView, { props: { st: session.state, session } });
    expect(screen.getByText(/has no bytes/)).toBeTruthy();
  });

  it('reports regions that cannot be listed, and jumps by page', async () => {
    const failing = openSession({ regions: () => { throw new Error('no regions'); } });
    const { container } = render(BytesView, { props: { st: failing.session.state, session: failing.session } });
    expect(container.textContent).toContain('no regions');
    cleanup();
    const big = createSession(fakeApi());
    big.open('big.bin', new Uint8Array(9000).fill(1));
    render(BytesView, { props: { st: big.state, session: big } });
    expect(screen.getByText(/page 1 of 3/)).toBeTruthy();
    await fireEvent.click(screen.getByRole('button', { name: 'Next' }));
    expect(screen.getByText(/page 2 of 3/)).toBeTruthy();
    await fireEvent.click(screen.getByRole('button', { name: 'Previous' }));
    expect(screen.getByText(/page 1 of 3/)).toBeTruthy();
  });
});
