import { describe, expect, it } from 'vitest';
import { attempt, attemptAsync, describeError, driverCode, isRigpackError } from '../../src/logic/errors.js';

class FakeRigpackError extends Error {
  override name = 'RigpackError';
  constructor(
    message: string,
    readonly kind: string,
    readonly offset?: number,
    readonly region?: string,
  ) {
    super(message);
  }
}

describe('errors', () => {
  it('recognises a RigpackError by name and says where a parse error is', () => {
    const e = new FakeRigpackError('bad', 'parse', 12, 'made_up_region');
    expect(isRigpackError(e)).toBe(true);
    expect(isRigpackError(new Error('x'))).toBe(false);
    expect(describeError(e)).toBe('bad (at offset 12, made_up_region)');
    expect(describeError(new FakeRigpackError('bad', 'parse', 3))).toBe('bad (at offset 3)');
    expect(describeError(new Error('plain'))).toBe('plain');
    expect(describeError('text')).toBe('text');
  });

  it('turns a throw into an outcome', async () => {
    expect(attempt(() => 5)).toEqual({ ok: true, value: 5 });
    expect(
      attempt(() => {
        throw new FakeRigpackError('no', 'request');
      }),
    ).toEqual({ ok: false, error: 'no', kind: 'request' });
    expect(
      attempt(() => {
        throw new Error('plain');
      }),
    ).toEqual({ ok: false, error: 'plain' });
    expect(await attemptAsync(async () => 1)).toEqual({ ok: true, value: 1 });
    expect(
      await attemptAsync(async () => {
        throw new FakeRigpackError('late', 'driver');
      }),
    ).toEqual({ ok: false, error: 'late', kind: 'driver' });
    expect(
      await attemptAsync(async () => {
        throw new Error('late plain');
      }),
    ).toEqual({ ok: false, error: 'late plain' });
  });
});

describe('driverCode', () => {
  it('is the code of a driver error, and nothing for any other throw', () => {
    const e = Object.assign(new Error('made-up'), { name: 'RigpackError', kind: 'driver', code: 'made-up-code' });
    expect(driverCode(e)).toBe('made-up-code');
    expect(driverCode(Object.assign(new Error('made-up'), { name: 'RigpackError', code: '' }))).toBeUndefined();
    expect(driverCode(Object.assign(new Error('made-up'), { name: 'RigpackError' }))).toBeUndefined();
    expect(driverCode(new Error('made-up'))).toBeUndefined();
    expect(driverCode('made-up')).toBeUndefined();
  });
});
