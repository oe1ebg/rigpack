// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/svelte';
import { afterEach, describe, expect, it } from 'vitest';
import DiffView from '../../src/components/DiffView.svelte';
import { openSession } from './component-support.js';
import { fakePlatform, file } from './support.js';

afterEach(cleanup);

describe('DiffView', () => {
  it('lists exactly the entries of the fake diff, with old and new values, after an edit', async () => {
    const { api, session } = openSession();
    session.setSetting('volume', 6);
    const platform = fakePlatform();
    const view = render(DiffView, { props: { st: session.state, session, platform } });
    await fireEvent.click(screen.getByRole('button', { name: /Compare with the file built from my edits/ }));
    await view.rerender({ st: session.state, session, platform });
    expect(api.calls['diff']).toHaveLength(1);
    const rows = Array.from(document.querySelectorAll('tbody tr'));
    expect(rows).toHaveLength(2);
    expect(rows[0]?.textContent).toContain('a.b');
    expect(rows[0]?.textContent).toContain('1');
    expect(rows[0]?.textContent).toContain('2');
    expect(rows[1]?.textContent).toContain('other_region');
  });

  it('compares with a second file opened through the Platform', async () => {
    const { session } = openSession();
    const platform = fakePlatform({ files: [file('second.bin')] });
    const view = render(DiffView, { props: { st: session.state, session, platform } });
    await fireEvent.click(screen.getByRole('button', { name: /Compare with another file/ }));
    await waitFor(() => expect(session.state.diff).not.toBeNull());
    await view.rerender({ st: session.state, session, platform });
    expect(screen.getByText(/made.bin ↔ second.bin/)).toBeTruthy();
  });

  it('disables the comparison with the built file after the edited file was saved', async () => {
    const { session } = openSession();
    const platform = fakePlatform();
    session.setSetting('volume', 6);
    const view = render(DiffView, { props: { st: session.state, session, platform } });
    const compare = () => screen.getByRole('button', { name: /Compare with the file built from my edits/ }) as HTMLButtonElement;
    expect(compare().disabled).toBe(false);
    await session.saveEdited(platform);
    await view.rerender({ st: session.state, session, platform });
    expect(compare().disabled).toBe(true);
  });
});
