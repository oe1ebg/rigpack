import { describe, expect, it } from 'vitest';
import '../support/init.js';
import * as rigpack from '../../src/index.js';
import { ERROR_KINDS, RigpackError, guard, toRigpackError } from '../../src/errors.js';
import { contract } from '../support/contract.js';
import { blankImage } from '../support/synthetic.js';

describe('error kinds', () => {
  it('are the error_kinds of the dictionary, in order', () => {
    expect([...ERROR_KINDS]).toEqual(contract.error_kinds.map((k) => k.name));
  });
});

describe('toRigpackError', () => {
  it('keeps a known kind, with offset and region', () => {
    const e = toRigpackError({ kind: 'parse', message: 'bad', offset: 98, region: 'r' });
    expect(e).toBeInstanceOf(RigpackError);
    expect([e.kind, e.message, e.offset, e.region]).toEqual(['parse', 'bad', 98, 'r']);
    expect(e.name).toBe('RigpackError');
  });

  it('leaves offset and region out when they are not a number and a string', () => {
    const e = toRigpackError({ kind: 'request', message: 'm', offset: 'x', region: 5 });
    expect([e.kind, e.offset, e.region]).toEqual(['request', undefined, undefined]);
  });

  it('maps an unknown kind, a plain Error and anything else to internal', () => {
    expect(toRigpackError({ kind: 'nope', message: 'm' }).kind).toBe('internal');
    expect(toRigpackError({ kind: 'parse' }).kind).toBe('internal');
    const plain = toRigpackError(new Error('trap'));
    expect([plain.kind, plain.message]).toEqual(['internal', 'trap']);
    for (const odd of ['text', 5, null, undefined]) expect(toRigpackError(odd).kind).toBe('internal');
  });

  it('keeps the exit code of a driver error and has none otherwise', () => {
    const e = new RigpackError('driver', 'read-back differs', { code: 'readback-mismatch', exitCode: 3 });
    expect([e.code, e.exitCode]).toEqual(['readback-mismatch', 3]);
    expect(new RigpackError('driver', 'm', { code: 'io' }).exitCode).toBeUndefined();
    expect(toRigpackError({ kind: 'request', message: 'm' }).exitCode).toBeUndefined();
  });

  it('returns a RigpackError as it is', () => {
    const e = new RigpackError('refused', 'no');
    expect(toRigpackError(e)).toBe(e);
  });

  it('guard rethrows as RigpackError', () => {
    expect(guard(() => 3)).toBe(3);
    expect(() =>
      guard(() => {
        throw new TypeError('x');
      }),
    ).toThrow(RigpackError);
  });
});

describe('the errors of the core', () => {
  it('detect of an empty array is unknown_format', () => {
    expect(() => rigpack.detect(new Uint8Array(0))).toThrowError(expect.objectContaining({ kind: 'unknown_format' }));
  });

  it('export of bytes that are not a file is unknown_format or parse, never internal', () => {
    try {
      rigpack.exportDocument(new Uint8Array([1, 2, 3, 4]));
      throw new Error('did not throw');
    } catch (e) {
      expect(['unknown_format', 'parse']).toContain((e as RigpackError).kind);
    }
  });

  it('a parse error carries offset and region', () => {
    const image = blankImage();
    image.set([0xff, 0xff, 0xff, 0xff], 98);
    try {
      rigpack.exportDocument(image);
      throw new Error('did not throw');
    } catch (e) {
      expect(e).toBeInstanceOf(RigpackError);
      const err = e as RigpackError;
      expect([err.kind, err.offset, err.region]).toEqual(['parse', 98, 'tc_image.channels']);
    }
  });
});
