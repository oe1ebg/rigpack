// Helpers of the component tests (unit tier): sessions over the fake API object, no file is read.
import { expect } from 'vitest';
import { createSession } from '../../src/logic/session.js';
import type { Platform, RigpackApi } from '../../src/logic/platform.js';
import type { Session } from '../../src/logic/session.js';
import { fakeApi, file } from './support.js';
import type { FakeApi } from './support.js';

/** A session over a fake API object with a file already open. */
export function openSession(over: Parameters<typeof fakeApi>[0] = {}): { api: FakeApi; session: Session } {
  const api = fakeApi(over);
  const session = createSession(api);
  expect(session.open('made.bin', file('made.bin').bytes)).toBe(true);
  return { api, session };
}

/** A RegExp that matches `text` literally. */
export const literal = (text: string): RegExp => new RegExp(text.replace(/[.*+?^${}()|[\]\\]/g, '\\$&'));

/** What the product view probe received: the props of each render, for the tests to compare with what mount was given. */
export const seen: Array<{ session: Session; api: RigpackApi; platform: Platform }> = [];
