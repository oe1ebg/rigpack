import { chmodSync, existsSync, mkdirSync, readFileSync, readdirSync, statSync, writeFileSync } from 'node:fs';
import type * as FsPromises from 'node:fs/promises';
import path from 'node:path';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { handleTarget, nodeTarget, refusedTarget } from '../../src/radio/backup.js';
import type { DirectoryHandleLike } from '../../src/radio/backup.js';
import { tempDir } from '../support/radio.js';

afterEach(() => {
  vi.unstubAllGlobals();
});

describe('the Node backup target', () => {
  it('creates a missing folder with mode 0700 and proves it accepts a file, leaving none behind', async () => {
    const dir = path.join(tempDir(), 'one', 'two');
    expect(await nodeTarget().folder(dir)).toBe(true);
    expect(readdirSync(dir)).toEqual([]);
    if (process.platform !== 'win32') expect(statSync(dir).mode & 0o777).toBe(0o700);
  });

  it('refuses a folder that is a file or does not accept files', async () => {
    const root = tempDir();
    const file = path.join(root, 'plain');
    writeFileSync(file, 'x');
    expect(await nodeTarget().folder(file)).toBe(false);
    expect(await nodeTarget().folder(path.join(file, 'sub'))).toBe(false);
    if (process.platform !== 'win32' && process.getuid?.() !== 0) {
      const locked = path.join(root, 'locked');
      mkdirSync(locked);
      chmodSync(locked, 0o500);
      expect(await nodeTarget().folder(locked)).toBe(false);
      chmodSync(locked, 0o700);
    }
  });

  it('stores a file new, keeps an equal one and never overwrites a different one', async () => {
    const dir = tempDir();
    const target = nodeTarget();
    const file = path.join(dir, 'backup.img');
    expect(await target.store(file, new Uint8Array([1, 2]))).toEqual({ kind: 'stored' });
    expect(await target.store(file, new Uint8Array([1, 2]))).toEqual({ kind: 'stored' });
    const different = await target.store(file, new Uint8Array([9]));
    expect(different.kind).toBe('different');
    expect([...readFileSync(file)]).toEqual([1, 2]);
  });

  it('reports a write error as io', async () => {
    const dir = tempDir();
    const missing = path.join(dir, 'nope', 'backup.img');
    const r = await nodeTarget().store(missing, new Uint8Array(1));
    expect(r.kind).toBe('io');
    expect(existsSync(missing)).toBe(false);
    // an existing path that cannot be read as a file is io too
    const sub = path.join(dir, 'sub');
    mkdirSync(sub);
    expect((await nodeTarget().store(sub, new Uint8Array(1))).kind).toBe('io');
  });

  it('uses an injected file system module', async () => {
    const calls: string[] = [];
    const fs = {
      mkdir: () => Promise.reject(new Error('no')),
    } as unknown as typeof FsPromises;
    expect(await nodeTarget(fs).folder('rel')).toBe(false);
    expect(calls).toEqual([]);
  });
});

describe('the refused target', () => {
  it('has no usable folder and stores nothing', async () => {
    expect(await refusedTarget.folder('anything')).toBe(false);
    expect((await refusedTarget.store('x', new Uint8Array(0))).kind).toBe('io');
  });
});

/** A structural granted directory: files in a map. */
function directory(name: string, permission = 'granted'): DirectoryHandleLike & { files: Map<string, Uint8Array>; writes: string[] } {
  const files = new Map<string, Uint8Array>();
  const writes: string[] = [];
  return {
    kind: 'directory',
    name,
    files,
    writes,
    queryPermission: () => Promise.resolve(permission),
    getFileHandle: (n, o) => {
      if (!files.has(n) && o?.create !== true) return Promise.reject(new Error('not found'));
      if (!files.has(n)) files.set(n, new Uint8Array(0));
      return Promise.resolve({
        getFile: () => Promise.resolve({ arrayBuffer: () => Promise.resolve((files.get(n) ?? new Uint8Array(0)).slice().buffer) }),
        createWritable: () =>
          Promise.resolve({
            write: (d: Uint8Array) => {
              writes.push(n);
              files.set(n, Uint8Array.from(d));
              return Promise.resolve();
            },
            close: () => Promise.resolve(),
          }),
      });
    },
    removeEntry: (n) => {
      files.delete(n);
      return Promise.resolve();
    },
  };
}

describe('the browser backup target', () => {
  it('is usable for a granted directory and leaves no probe file', async () => {
    const d = directory('granted-folder');
    expect(await handleTarget(d).folder('granted-folder')).toBe(true);
    expect(d.files.size).toBe(0);
  });

  it('is not usable without readwrite permission, without a permission query, or when it is not a directory', async () => {
    expect(await handleTarget(directory('x', 'prompt')).folder('x')).toBe(false);
    const noQuery = directory('x');
    delete (noQuery as { queryPermission?: unknown }).queryPermission;
    expect(await handleTarget(noQuery).folder('x')).toBe(false);
    expect(await handleTarget({ ...directory('x'), kind: 'file' } as unknown as DirectoryHandleLike).folder('x')).toBe(false);
    const readOnly = directory('x');
    readOnly.getFileHandle = () => Promise.reject(new Error('read only'));
    expect(await handleTarget(readOnly).folder('x')).toBe(false);
  });

  it('is not usable inside the origin-private file system', async () => {
    const d = directory('inside');
    vi.stubGlobal('navigator', { storage: { getDirectory: () => Promise.resolve({ resolve: (h: unknown) => Promise.resolve(h === d ? ['inside'] : null) }) } });
    expect(await handleTarget(d).folder('inside')).toBe(false);
    expect(await handleTarget(directory('outside')).folder('outside')).toBe(true);
    vi.stubGlobal('navigator', { storage: { getDirectory: () => Promise.reject(new Error('no opfs')) } });
    expect(await handleTarget(directory('x')).folder('x')).toBe(true);
  });

  it('treats a structural handle as outside OPFS when resolve rejects, and refuses a native one', async () => {
    const rejecting = { getDirectory: () => Promise.resolve({ resolve: () => Promise.reject(new TypeError('not a handle')) }) };
    vi.stubGlobal('navigator', { storage: rejecting });
    const d = directory('granted-folder');
    expect(await handleTarget(d).folder('granted-folder')).toBe(true);
    expect(d.files.size).toBe(0);
    class NativeLike {}
    vi.stubGlobal('FileSystemHandle', NativeLike);
    const native = Object.assign(new NativeLike(), directory('native')) as unknown as DirectoryHandleLike;
    expect(await handleTarget(native).folder('native')).toBe(false);
    expect(await handleTarget(directory('structural')).folder('structural')).toBe(true);
  });

  it('is not usable when the probe write or close fails', async () => {
    const d = directory('x');
    const fh = d.getFileHandle.bind(d);
    d.getFileHandle = async (n, o) => {
      const h = await fh(n, o);
      return { ...h, createWritable: () => Promise.reject(new Error('no write')) };
    };
    expect(await handleTarget(d).folder('x')).toBe(false);
    const e = directory('x');
    const eh = e.getFileHandle.bind(e);
    e.getFileHandle = async (n, o) => {
      const h = await eh(n, o);
      return { ...h, createWritable: () => Promise.resolve({ write: () => Promise.resolve(), close: () => Promise.reject(new Error('close')) }) };
    };
    expect(await handleTarget(e).folder('x')).toBe(false);
  });

  it('stores a direct child, keeps an equal file and never overwrites a different one', async () => {
    const d = directory('granted-folder');
    const t = handleTarget(d);
    expect(await t.store('granted-folder/a.img', new Uint8Array([1]))).toEqual({ kind: 'stored' });
    expect(await t.store('granted-folder/a.img', new Uint8Array([1]))).toEqual({ kind: 'stored' });
    expect((await t.store('granted-folder/a.img', new Uint8Array([2]))).kind).toBe('different');
    expect(d.writes).toEqual(['a.img']);
  });

  it('never writes a path outside the granted folder', async () => {
    const d = directory('granted-folder');
    const t = handleTarget(d);
    for (const bad of ['other/a.img', 'granted-folder/sub/a.img', 'granted-folder/..', '../granted-folder/a.img', 'a.img', 'granted-folder/']) {
      expect((await t.store(bad, new Uint8Array(1))).kind, bad).toBe('io');
    }
    expect(d.writes).toEqual([]);
    expect(d.files.size).toBe(0);
  });

  it('reports a write error as io', async () => {
    const d = directory('f');
    d.getFileHandle = (n, o) => (o?.create === true ? Promise.reject(new Error('quota')) : Promise.reject(new Error('missing')));
    expect((await handleTarget(d).store('f/a', new Uint8Array(1))).kind).toBe('io');
  });
});
