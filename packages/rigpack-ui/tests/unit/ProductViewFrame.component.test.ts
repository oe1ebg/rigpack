// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from '@testing-library/svelte';
import { afterEach, describe, expect, it } from 'vitest';
import { createSession } from '../../src/logic/session.js';
import ProductViewFrame from '../../src/shells/ProductViewFrame.svelte';
import type { ProductView } from '../../src/state/navigation.js';
import { seen } from './component-support.js';
import Probe from './ProductViewProbe.svelte';
import { fakeApi, fakePlatform, file } from './support.js';

afterEach(cleanup);

describe('ProductViewFrame', () => {
  it('renders the component of the view with the session, the API object and the platform', async () => {
    const api = fakeApi();
    const platform = fakePlatform();
    const session = createSession(api);
    session.open('made.bin', file('made.bin').bytes);
    const view: ProductView = { id: 'probe', label: 'Probe', component: Probe, needsDocument: true };
    seen.length = 0;
    render(ProductViewFrame, { props: { view, session, api, platform } });
    expect(screen.getByRole('region', { name: 'Probe' })).toBeTruthy();
    expect(seen.at(-1)).toMatchObject({ session, api, platform });
    await fireEvent.click(screen.getByRole('button', { name: 'Probe edit' }));
    expect(session.state.canUndo).toBe(true);
  });
});
