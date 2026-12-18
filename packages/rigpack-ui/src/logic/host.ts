// The optional host interface for recent files and stored preferences (ADR 0043 decision 12 point 6), handed to `mount`
// beside the Platform. A recent entry is an opaque value of the host: the kit stores no path and no handle. Every member is
// optional, and a member that throws or rejects never stops the UI. No Svelte, no DOM.
import type { OpenedFile, Platform } from './platform.js';
import { writable } from './store.js';
import type { Readable } from './store.js';

/** One entry of the host's recent files. `ref` is the host's own value; the kit only hands the entry back. */
export interface RecentEntry {
  name: string;
  ref: unknown;
}

/** The preferences the kit stores. */
export type PreferenceKey = 'shell';
export type PreferenceValue = string | number | boolean;
/** The shells that the switch control moves between. */
export type ShellChoice = 'advanced' | 'simplified';

export interface HostStorage {
  /** The recent files, newest first. */
  listRecent?(): Promise<readonly RecentEntry[]>;
  /** The file of an entry; nothing when the host refuses it or cannot find it. */
  openRecent?(entry: RecentEntry): Promise<OpenedFile | null | undefined>;
  /** Called once after each successful open and each successful save. The host knows where the file is. */
  recordRecent?(file: OpenedFile): Promise<void>;
  clearRecent?(): Promise<void>;
  getPreference?(key: PreferenceKey): Promise<unknown>;
  setPreference?(key: PreferenceKey, value: PreferenceValue): Promise<void>;
}

/** The stored shell; `null` without a host, without a value, or when the read fails or gives something else. */
export async function readShellPreference(host: HostStorage | undefined): Promise<ShellChoice | null> {
  try {
    const value = await host?.getPreference?.('shell');
    return value === 'advanced' || value === 'simplified' ? value : null;
  } catch {
    return null;
  }
}

export async function storeShellPreference(host: HostStorage | undefined, shell: ShellChoice): Promise<void> {
  try {
    await host?.setPreference?.('shell', shell);
  } catch {
    // a preference that cannot be stored is not an error of the user's work
  }
}

/** The recent files as state: `null` when there is no list to show. */
export interface RecentList extends Readable<readonly RecentEntry[] | null> {
  refresh(): Promise<void>;
  record(file: OpenedFile): Promise<void>;
  clear(): Promise<void>;
  /** Whether the list can be emptied and an entry reopened. */
  readonly canClear: boolean;
  open(entry: RecentEntry): Promise<OpenedFile | null>;
}

export function createRecentList(host: HostStorage | undefined): RecentList {
  const store = writable<readonly RecentEntry[] | null>(null);
  // one change after the other, so that a list never overtakes the record before it
  let queue: Promise<void> = Promise.resolve();
  const then = (step: () => Promise<void>): Promise<void> => (queue = queue.then(step).catch(() => undefined));
  const load = async (): Promise<void> => {
    if (!host?.listRecent || !host.openRecent) return;
    const list: unknown = await host.listRecent();
    store.set(Array.isArray(list) ? (list as RecentEntry[]).filter((e) => typeof e?.name === 'string') : null);
  };
  return {
    subscribe: store.subscribe.bind(store),
    canClear: typeof host?.clearRecent === 'function',
    refresh: () => then(load),
    record: (file) =>
      then(async () => {
        await host?.recordRecent?.(file);
        await load();
      }),
    clear: () =>
      then(async () => {
        await host?.clearRecent?.();
        await load();
      }),
    open: async (entry) => (await host?.openRecent?.(entry)) ?? null,
  };
}

/** The Platform with each successful save recorded. The Platform itself is not changed. */
export function recordingPlatform(platform: Platform, record: (file: OpenedFile) => void): Platform {
  const wrapped: Platform = {
    openFile: () => platform.openFile(),
    saveFile: async (request) => {
      await platform.saveFile(request);
      const bytes = typeof request.data === 'string' ? new Uint8Array(new TextEncoder().encode(request.data)) : request.data;
      record({ name: request.suggestedName, bytes });
    },
    requestTransport: (radio, way) => platform.requestTransport(radio, way),
  };
  if (platform.backup !== undefined) wrapped.backup = platform.backup;
  if (platform.requestBackup) wrapped.requestBackup = () => platform.requestBackup!();
  return wrapped;
}

/** Record every file that the session opens from now on. A source that is no file (radio read, import, revert) is left out. */
export function recordOpens(
  session: Readable<{ source: { name: string; bytes: Uint8Array } | null }> & { readonly sourceFromFile?: boolean },
  record: (file: OpenedFile) => void,
): () => void {
  let first = true;
  let last: unknown = null;
  return session.subscribe(({ source }) => {
    if (!first && source && source !== last && session.sourceFromFile !== false) record({ name: source.name, bytes: source.bytes });
    first = false;
    last = source;
  });
}
