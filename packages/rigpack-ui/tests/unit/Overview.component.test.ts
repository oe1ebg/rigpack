// @vitest-environment jsdom
import { cleanup, render, screen } from '@testing-library/svelte';
import { afterEach, describe, expect, it } from 'vitest';
import Overview from '../../src/components/Overview.svelte';
import { openSession } from './component-support.js';

afterEach(cleanup);

describe('Overview', () => {
  it('shows the fields the fake info returns and no radio name the fake did not supply', () => {
    const { session } = openSession({ info: () => ({ format: 'made_fmt', widget_count: 3 }) });
    const { container } = render(Overview, { props: { st: session.state } });
    expect(screen.getByText('widget_count')).toBeTruthy();
    expect(screen.getByText('made_fmt')).toBeTruthy();
    expect(container.textContent).toContain('Made Up 1');
    expect(container.textContent).not.toMatch(/FT|IC-|TH-|Yaesu|Icom|Kenwood/);
  });

  it('lists the edits once the document is edited', () => {
    const { session } = openSession();
    session.setSetting('volume', 6);
    render(Overview, { props: { st: session.state } });
    expect(screen.getByText(/setting volume/)).toBeTruthy();
  });
});
