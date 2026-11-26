// Where a read's backup goes (SPEC R10, G3; ADR 0022, ADR 0028). The pump asks the target, it decides nothing: a folder
// that is not usable is answered `usable: false` and the core ends with `backup-dir-missing` before it opens anything.
//
// Node: the folder is `backup.dir`, or the default folder the shared wasm resolver computes. The pump creates a missing
// folder (mode 0700) and proves it accepts a file before it answers the folder step. A store creates the file new and
// flushes it, keeps an equal existing file and never overwrites a different one.
//
// Browser: the only usable target is a `FileSystemDirectoryHandle` with readwrite permission granted that is not inside the
// origin-private file system; a stored file must be a direct child of the folder. Anything else is refused.
import type * as NodeFs from 'node:fs/promises';

/** How a store ended. */
export type StoreResult = { kind: 'stored' } | { kind: 'different' | 'io'; message: string };

/** The target of the folder and store steps. */
export interface BackupTarget {
  folder(path: string): Promise<boolean>;
  store(path: string, bytes: Uint8Array): Promise<StoreResult>;
}

/** A target that is refused: no folder is usable and nothing is stored. */
export const refusedTarget: BackupTarget = {
  folder: () => Promise.resolve(false),
  store: () => Promise.resolve({ kind: 'io', message: 'no backup target' }),
};

type Fs = typeof NodeFs;

async function nodeFs(): Promise<Fs> {
  // a variable specifier keeps bundlers for browsers from trying to resolve the Node module
  const name = 'node:fs/promises';
  return (await import(/* @vite-ignore */ /* webpackIgnore: true */ name)) as Fs;
}

const message = (e: unknown): string => (e instanceof Error ? e.message : String(e));

function sameBytes(a: Uint8Array, b: Uint8Array): boolean {
  return a.length === b.length && a.every((v, i) => v === b[i]);
}

/** The Node target. */
export function nodeTarget(fsOverride?: Fs, create = true): BackupTarget {
  const fs = (): Promise<Fs> => (fsOverride ? Promise.resolve(fsOverride) : nodeFs());
  return {
    async folder(path) {
      try {
        const f = await fs();
        // a dry run (`create` false) creates nothing: a missing folder is a folder that is not usable
        if (create) await f.mkdir(path, { recursive: true, mode: 0o700 });
        else if (!(await f.stat(path)).isDirectory()) return false;
        const probe = `${path}/.rigpack-probe-${String(process.pid)}`;
        await f.writeFile(probe, new Uint8Array(0));
        await f.rm(probe);
        return true;
      } catch {
        return false;
      }
    },
    async store(path, bytes) {
      const f = await fs();
      try {
        const handle = await f.open(path, 'wx', 0o600);
        try {
          await handle.writeFile(bytes);
          await handle.sync();
        } finally {
          await handle.close();
        }
        return { kind: 'stored' };
      } catch (e) {
        if ((e as { code?: unknown }).code === 'EEXIST') {
          try {
            const existing = new Uint8Array(await f.readFile(path));
            if (sameBytes(existing, bytes)) return { kind: 'stored' };
            return { kind: 'different', message: `${path} exists with other content` };
          } catch (r) {
            return { kind: 'io', message: message(r) };
          }
        }
        return { kind: 'io', message: message(e) };
      }
    },
  };
}

/** What of a `FileSystemDirectoryHandle` the browser target uses. */
export interface DirectoryHandleLike {
  readonly kind: 'directory';
  readonly name: string;
  queryPermission?(descriptor: { mode: 'readwrite' }): Promise<string>;
  getFileHandle(
    name: string,
    options?: { create?: boolean },
  ): Promise<{
    getFile(): Promise<{ arrayBuffer(): Promise<ArrayBuffer> }>;
    createWritable(options?: { keepExistingData?: boolean }): Promise<{
      write(data: Uint8Array): Promise<void>;
      close(): Promise<void>;
    }>;
  }>;
  removeEntry(name: string): Promise<void>;
}

/** The root of the origin-private file system, when the browser has one. */
async function opfsRoot(): Promise<{ resolve(possibleDescendant: unknown): Promise<string[] | null> } | null> {
  const storage = (
    globalThis as {
      navigator?: { storage?: { getDirectory?(): Promise<{ resolve(d: unknown): Promise<string[] | null> }> } };
    }
  ).navigator?.storage;
  if (storage?.getDirectory === undefined) return null;
  try {
    return await storage.getDirectory();
  } catch {
    return null;
  }
}

/** Whether the handle is a native `FileSystemHandle` (a structural stand-in is not). */
function isNativeHandle(handle: unknown): boolean {
  const native = (globalThis as { FileSystemHandle?: abstract new () => unknown }).FileSystemHandle;
  return typeof native === 'function' && handle instanceof native;
}

/**
 * Whether the handle is outside the origin-private file system. Guarded on its own: when the OPFS root's `resolve`
 * rejects, a handle that is not a native `FileSystemHandle` cannot be an OPFS entry; a native one is refused.
 */
async function outsideOpfs(handle: DirectoryHandleLike): Promise<boolean> {
  const root = await opfsRoot();
  if (root === null) return true;
  try {
    return (await root.resolve(handle)) === null;
  } catch {
    return !isNativeHandle(handle);
  }
}

/** The browser target over a directory the user granted. */
export function handleTarget(handle: DirectoryHandleLike): BackupTarget {
  return {
    async folder() {
      try {
        if (handle.kind !== 'directory' || handle.queryPermission === undefined) return false;
        if ((await handle.queryPermission({ mode: 'readwrite' })) !== 'granted') return false;
        if (!(await outsideOpfs(handle))) return false;
        const probe = await handle.getFileHandle('.rigpack-probe', { create: true });
        const w = await probe.createWritable();
        await w.write(new Uint8Array(0));
        await w.close();
        await handle.removeEntry('.rigpack-probe');
        return true;
      } catch {
        return false;
      }
    },
    async store(path, bytes) {
      // a file is a direct child of the granted folder: `<folder>/<name>` with a plain name
      const cut = Math.max(path.lastIndexOf('/'), path.lastIndexOf('\\'));
      const name = path.slice(cut + 1);
      const folder = path.slice(0, Math.max(cut, 0));
      if (name === '' || name === '.' || name === '..' || folder !== handle.name) {
        return { kind: 'io', message: `${path} is not a direct child of the granted folder` };
      }
      try {
        let existing: ArrayBuffer | null = null;
        try {
          existing = await (await (await handle.getFileHandle(name)).getFile()).arrayBuffer();
        } catch {
          existing = null;
        }
        if (existing !== null) {
          return sameBytes(new Uint8Array(existing), bytes)
            ? { kind: 'stored' }
            : { kind: 'different', message: `${name} exists with other content` };
        }
        const w = await (await handle.getFileHandle(name, { create: true })).createWritable();
        await w.write(bytes);
        await w.close();
        return { kind: 'stored' };
      } catch (e) {
        return { kind: 'io', message: message(e) };
      }
    },
  };
}
