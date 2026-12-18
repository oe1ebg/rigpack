// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from '@testing-library/svelte';
import { afterEach, describe, expect, it } from 'vitest';
import ProductViewFrame from '../../src/shells/ProductViewFrame.svelte';
import { openSession, seen } from './component-support.js';
import Probe from './ProductViewProbe.svelte';
import { fakePlatform } from './support.js';

afterEach(() => {
  cleanup();
  seen.length = 0;
});

describe('ProductViewFrame', () => {
  it('renders the view in a labelled section and hands it the session, the API object and the platform', () => {
    const { api, session } = openSession();
    const platform = fakePlatform();
    const view = { id: 'probe', label: 'Probe label', component: Probe, needsDocument: true };
    render(ProductViewFrame, { props: { view, session, api, platform } });
    const section = screen.getByRole('region', { name: 'Probe label' });
    expect(section.getAttribute('data-rp-product-view')).toBe('probe');
    expect(screen.getByTestId('probe')).toBeTruthy();
    expect(seen.length).toBeGreaterThan(0);
    expect(seen[0]?.session).toBe(session);
    expect(seen[0]?.api).toBe(api);
    expect(seen[0]?.platform).toBe(platform);
  });

  it('lets the view edit through the session', async () => {
    const { api, session } = openSession();
    const view = { id: 'probe', label: 'Probe label', component: Probe, needsDocument: true };
    render(ProductViewFrame, { props: { view, session, api, platform: fakePlatform() } });
    await fireEvent.click(screen.getByRole('button', { name: 'Probe edit' }));
    expect(session.state.dirty).toBe(true);
  });
});
