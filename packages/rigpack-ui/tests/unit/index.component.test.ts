// @vitest-environment jsdom
import { cleanup, screen } from '@testing-library/svelte';
import { afterEach, describe, expect, it } from 'vitest';
import { createSession, mount } from '../../src/index.js';
import { fakeApi, fakePlatform } from './support.js';

afterEach(() => {
  cleanup();
  document.body.innerHTML = '';
});

describe('mount', () => {
  it('starts the App in an element with the API object and the Platform, and returns its session', () => {
    const target = document.createElement('div');
    document.body.append(target);
    const api = fakeApi();
    const session = mount({ target, api, platform: fakePlatform() });
    expect(session.state.source).toBeNull();
    expect(screen.getByRole('heading', { name: 'Open a codeplug file' })).toBeTruthy();
  });

  it('uses the session it is given', () => {
    const target = document.createElement('div');
    document.body.append(target);
    const api = fakeApi();
    const given = createSession(api);
    expect(mount({ target, api, platform: fakePlatform(), session: given })).toBe(given);
  });
});
