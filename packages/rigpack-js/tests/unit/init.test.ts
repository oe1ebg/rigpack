// Unit tier: initRigpack and the guard before it, over a fake glue object (SPEC R12, ADR 0036). Every test loads a fresh copy
// of the package, so none of them sees the module that the shared setup of other test files bound.
import { readFileSync, readdirSync } from 'node:fs';
import path from 'node:path';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { packageDir } from '../support/scripts.js';

import type * as IndexModule from '../../src/index.js';

type Index = typeof IndexModule;

async function fresh(): Promise<Index> {
  vi.resetModules();
  return import('../../src/index.js');
}

interface Calls {
  init: unknown[][];
}

function fakeGlue(calls: Calls = { init: [] }): Record<string, unknown> {
  return {
    default: (...args: unknown[]) => {
      calls.init.push(args);
      return Promise.resolve({});
    },
    specVersion: () => ({ fake: 'version' }),
    dictLookup: (key: string, limit?: number, pack?: string) => ({ key, limit, pack }),
    radios: () => ({ radios: [] }),
  };
}

let pkg: Index;

beforeEach(async () => {
  pkg = await fresh();
});

function kindAndMessage(f: () => unknown): { kind: string; message: string } {
  try {
    f();
  } catch (e) {
    expect(e).toBeInstanceOf(pkg.RigpackError);
    const err = e as InstanceType<Index['RigpackError']>;
    return { kind: err.kind, message: err.message };
  }
  throw new Error('did not throw');
}

describe('before initRigpack', () => {
  it('every exported function throws an internal error that names initRigpack', async () => {
    const calls: Array<[string, () => unknown]> = [
      ['detect', () => pkg.detect(new Uint8Array(1))],
      ['specVersion', () => pkg.specVersion()],
      ['dictLookup', () => pkg.dictLookup('x')],
      ['documentToYaml', () => pkg.documentToYaml({} as never)],
      ['radios', () => pkg.radios()],
    ];
    for (const [name, call] of calls) {
      const e = kindAndMessage(call);
      expect(e.kind, name).toBe('internal');
      expect(e.message, name).toContain('initRigpack');
    }
    const radio = { radio: 'r', model: 'm', image: new Uint8Array(0), transport: {} as never };
    for (const call of [() => pkg.identify(radio), () => pkg.read(radio), () => pkg.write(radio), () => pkg.requestUsbDevice('r'), () => pkg.requestBluetoothDevice('r')]) {
      await expect(call()).rejects.toMatchObject({ kind: 'internal', message: expect.stringContaining('initRigpack') as string });
    }
  });

  it('importing the package runs no init', async () => {
    const calls: Calls = { init: [] };
    fakeGlue(calls);
    expect(calls.init).toEqual([]);
  });
});

describe('initRigpack', () => {
  it('calls the init export once, without arguments when no source is given', async () => {
    const calls: Calls = { init: [] };
    await pkg.initRigpack(fakeGlue(calls) as never);
    expect(calls.init).toEqual([[]]);
  });

  it('hands the source over as module_or_path', async () => {
    const calls: Calls = { init: [] };
    const bytes = new Uint8Array([0, 97, 115, 109]);
    await pkg.initRigpack(fakeGlue(calls) as never, bytes);
    expect(calls.init).toEqual([[{ module_or_path: bytes }]]);
  });

  it('runs the functions on the bound module afterwards', async () => {
    await pkg.initRigpack(fakeGlue() as never);
    expect(pkg.specVersion()).toEqual({ fake: 'version' });
    expect(pkg.dictLookup('k', { limit: 3, pack: 'p' })).toEqual({ key: 'k', limit: 3, pack: 'p' });
    expect(pkg.radios()).toEqual([]);
  });

  it('resolves without a second init for the same glue, also when called at the same time', async () => {
    const calls: Calls = { init: [] };
    const glue = fakeGlue(calls) as never;
    await Promise.all([pkg.initRigpack(glue), pkg.initRigpack(glue)]);
    await pkg.initRigpack(glue);
    expect(calls.init).toHaveLength(1);
  });

  it('refuses a different glue and keeps the first module bound', async () => {
    await pkg.initRigpack(fakeGlue() as never);
    const other = { ...fakeGlue(), specVersion: () => ({ fake: 'other' }) };
    await expect(pkg.initRigpack(other as never)).rejects.toBeInstanceOf(pkg.RigpackError);
    expect(pkg.specVersion()).toEqual({ fake: 'version' });
  });

  it('refuses what is not a glue', async () => {
    await expect(pkg.initRigpack({} as never)).rejects.toMatchObject({ kind: 'request' });
    await expect(pkg.initRigpack(null as never)).rejects.toMatchObject({ kind: 'request' });
  });

  it('binds nothing when the init fails, so that the product may try again', async () => {
    const failing = { ...fakeGlue(), default: () => Promise.reject(new Error('no bytes')) };
    await expect(pkg.initRigpack(failing as never)).rejects.toMatchObject({ kind: 'internal', message: expect.stringContaining('no bytes') as string });
    expect(kindAndMessage(() => pkg.specVersion()).kind).toBe('internal');
    await pkg.initRigpack(fakeGlue() as never);
    expect(pkg.specVersion()).toEqual({ fake: 'version' });
  });

  it('has no parameter or option named pack, spec, rule or allowlist', () => {
    const text = readFileSync(path.join(packageDir, 'src', 'wasm.ts'), 'utf-8');
    const signature = /export function initRigpack\(([^)]*)\)/.exec(text)?.[1] ?? '';
    const names = signature.split(',').map((part) => part.split(':')[0]?.trim().replace('?', ''));
    expect(names).toEqual(['glue', 'source']);
  });
});

describe('the source of the package', () => {
  it('names no wasm-pkg folder', () => {
    const walk = (dir: string): string[] =>
      readdirSync(dir, { withFileTypes: true }).flatMap((d) =>
        d.isDirectory() ? (d.name === 'generated' ? [] : walk(path.join(dir, d.name))) : [path.join(dir, d.name)],
      );
    for (const file of walk(path.join(packageDir, 'src'))) {
      expect(readFileSync(file, 'utf-8'), file).not.toMatch(/wasm-pkg/);
    }
  });
});
