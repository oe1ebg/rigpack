// @vitest-environment jsdom
import { cleanup, render, screen, within } from '@testing-library/svelte';
import { afterEach, describe, expect, it } from 'vitest';
import StatusLine from '../../src/shells/StatusLine.svelte';
import { createSession } from '../../src/logic/session.js';
import type { SessionState } from '../../src/logic/session.js';
import { NO_RADIO, radioStatus, writeStatus } from '../../src/state/ui.js';
import { fakeApi, file } from './support.js';

afterEach(cleanup);

const item = (name: string) => within(screen.getByRole('status', { name: 'Status' })).getByText(name, { selector: '.label' }).parentElement as HTMLElement;

describe('StatusLine', () => {
  it('reads No file, No changes, Not checked and No radio before a file is open', () => {
    render(StatusLine, { props: { st: createSession(fakeApi()).state, radio: NO_RADIO } });
    expect(item('File').textContent).toContain('No file');
    expect(item('Changes').textContent).toContain('No changes');
    expect(item('Check').textContent).toContain('Not checked');
    expect(item('Radio').textContent).toContain('No radio');
  });

  it('shows the file, Saved and the number of findings after an open, and Edited after an edit', async () => {
    const session = createSession(fakeApi());
    session.open('made.bin', file('made.bin').bytes);
    const { rerender } = render(StatusLine, { props: { st: session.state, radio: NO_RADIO } });
    expect(item('File').textContent).toContain('made.bin');
    expect(item('Changes').textContent).toContain('Saved');
    expect(item('Check').textContent).toContain('2 findings');
    session.setChannel('madeup.list_a', 0, { label: 'x' });
    await rerender({ st: session.state, radio: NO_RADIO });
    expect(item('Changes').textContent).toContain('Edited');
    expect(item('File').textContent).toContain('made.bin');
  });

  it('shows Edited for a dirty state, No findings for an empty report and the radio text on its own', () => {
    const base = createSession(fakeApi()).state;
    const st: SessionState = { ...base, source: { name: 'a.bin', bytes: new Uint8Array(1), detected: null, kind: 'file' }, report: { format: 'x', findings: [], notes: [], ok: true }, dirty: true };
    render(StatusLine, { props: { st, radio: radioStatus('failed') } });
    expect(item('Changes').textContent).toContain('Edited');
    expect(item('Check').textContent).toContain('No findings');
    expect(item('Radio').textContent).toContain('Read failed');
    expect(item('File').textContent).toContain('a.bin');
  });

  it('shows a write item only while a write run has a phase, with text of its own', () => {
    const st = createSession(fakeApi()).state;
    const { container, rerender } = render(StatusLine, { props: { st, radio: radioStatus('done'), write: writeStatus('idle') } });
    expect(container.querySelector('[data-item="write"]')).toBeNull();
    return rerender({ st, radio: radioStatus('done'), write: writeStatus('running') }).then(() => {
      expect(container.querySelector('[data-item="write"]')?.textContent).toContain('Writing');
      expect(container.querySelector('[data-item="radio"]')?.textContent).toContain('Read done');
    });
  });
});
