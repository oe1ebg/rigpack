// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from '@testing-library/svelte';
import { afterEach, describe, expect, it, vi } from 'vitest';
import FindingsSection from '../../src/components/FindingsSection.svelte';
import { openSession } from './component-support.js';
import { finding } from './support.js';

afterEach(cleanup);

const none = () => ({ format: 'madeup_img', findings: [], notes: [], ok: true });

describe('FindingsSection', () => {
  it('names the file and its verdict when there are no findings, and nothing without a file', () => {
    const { session } = openSession({ check: none });
    const { container } = render(FindingsSection, { props: { st: session.state, canLink: () => true, onlink: () => undefined } });
    expect(container.textContent).toContain('The file made.bin: no findings.');
    cleanup();
    const empty = render(FindingsSection, { props: { st: { ...session.state, source: null }, canLink: () => true, onlink: () => undefined } });
    expect(empty.container.textContent).toBe('');
  });

  it('links a finding of the current document, and after an edit only those of the edited document', async () => {
    let calls = 0;
    const check = () => ({ format: 'madeup_img', findings: [finding({ path: `settings.volume`, code: `code-${++calls}` })], notes: [], ok: false });
    const { session } = openSession({ check });
    const onlink = vi.fn();
    const view = render(FindingsSection, { props: { st: session.state, canLink: () => true, onlink } });
    await fireEvent.click(screen.getByRole('button', { name: /settings\.volume/ }));
    expect(onlink).toHaveBeenCalledWith('settings.volume');
    session.setSetting('volume', 6);
    await view.rerender({ st: session.state, canLink: () => true, onlink });
    expect(screen.getByRole('heading', { name: 'Check of the edited document' })).toBeTruthy();
    expect(screen.getAllByRole('button', { name: /settings\.volume/ })).toHaveLength(1);
  });
});
