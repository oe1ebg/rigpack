import { describe, expect, it } from 'vitest';
import { createRecentList, readShellPreference, recordingPlatform, recordOpens, storeShellPreference } from '../../src/logic/host.js';
import type { HostStorage, RecentEntry } from '../../src/logic/host.js';
import type { OpenedFile } from '../../src/logic/platform.js';
import { writable } from '../../src/logic/store.js';
import { fakePlatform, file } from './support.js';

const memoryHost = (): HostStorage & { entries: RecentEntry[]; recorded: string[] } => {
  const host = {
    entries: [] as RecentEntry[],
    recorded: [] as string[],
    listRecent: async () => host.entries,
    openRecent: async (e: RecentEntry) => (e.ref === 'gone' ? null : file(e.name)),
    recordRecent: async (f: OpenedFile) => {
      host.recorded.push(f.name);
      host.entries = [{ name: f.name, ref: f.name }, ...host.entries];
    },
    clearRecent: async () => {
      host.entries = [];
    },
  };
  return host;
};

describe('the stored shell', () => {
  it('is one of the two shells, and nothing otherwise', async () => {
    expect(await readShellPreference(undefined)).toBeNull();
    expect(await readShellPreference({})).toBeNull();
    expect(await readShellPreference({ getPreference: async () => 'simplified' })).toBe('simplified');
    expect(await readShellPreference({ getPreference: async () => 'advanced' })).toBe('advanced');
    expect(await readShellPreference({ getPreference: async () => 7 })).toBeNull();
    expect(await readShellPreference({ getPreference: async () => Promise.reject(new Error('no')) })).toBeNull();
  });

  it('is stored, and a store that fails is ignored', async () => {
    const stored: unknown[] = [];
    await storeShellPreference({ setPreference: async (k, v) => void stored.push(k, v) }, 'advanced');
    expect(stored).toEqual(['shell', 'advanced']);
    await expect(storeShellPreference({ setPreference: async () => Promise.reject(new Error('no')) }, 'advanced')).resolves.toBeUndefined();
  });
});

describe('the recent files', () => {
  it('records, lists, reopens and clears', async () => {
    const host = memoryHost();
    const recent = createRecentList(host);
    let seen: readonly RecentEntry[] | null = null;
    recent.subscribe((v) => (seen = v));
    await recent.refresh();
    expect(seen).toEqual([]);
    await recent.record(file('a.bin'));
    expect(seen).toEqual([{ name: 'a.bin', ref: 'a.bin' }]);
    expect((await recent.open({ name: 'a.bin', ref: 'a' }))?.name).toBe('a.bin');
    expect(await recent.open({ name: 'a.bin', ref: 'gone' })).toBeNull();
    expect(recent.canClear).toBe(true);
    await recent.clear();
    expect(seen).toEqual([]);
  });

  it('has no list without a host or without the members, and survives a failing host', async () => {
    for (const host of [undefined, {}, { listRecent: async () => Promise.reject(new Error('no')), openRecent: async () => null }]) {
      const recent = createRecentList(host);
      let seen: unknown = 'unset';
      recent.subscribe((v) => (seen = v));
      await recent.refresh();
      await recent.record(file('a.bin'));
      await recent.clear();
      expect(seen).toBeNull();
      expect(recent.canClear).toBe(false);
      expect(await recent.open({ name: 'a', ref: 1 })).toBeNull();
    }
  });
});

describe('recording', () => {
  it('records each successful save once, bytes or text, and none that was refused', async () => {
    const platform = fakePlatform({ backup: { dir: 'backups' } });
    platform.requestBackup = async () => null;
    const recorded: OpenedFile[] = [];
    const wrapped = recordingPlatform(platform, (f) => recorded.push(f));
    await wrapped.saveFile({ data: new Uint8Array([1]), suggestedName: 'a.bin' });
    await wrapped.saveFile({ data: 'x', suggestedName: 'a.json' });
    expect(recorded.map((f) => [f.name, f.bytes.length])).toEqual([['a.bin', 1], ['a.json', 1]]);
    expect(await wrapped.openFile()).toBeNull();
    await wrapped.requestTransport({ id: 'x' } as never);
    expect(platform.requested).toHaveLength(1);
    expect(wrapped.backup).toEqual({ dir: 'backups' });
    expect(await wrapped.requestBackup!()).toBeNull();
    const refusing = recordingPlatform({ ...platform, saveFile: async () => Promise.reject(new Error('no')) }, (f) => recorded.push(f));
    await expect(refusing.saveFile({ data: 'x', suggestedName: 'b' })).rejects.toThrow('no');
    expect(recorded).toHaveLength(2);
  });

  it('records each file the session opens from then on, once', () => {
    const state = writable<{ source: { name: string; bytes: Uint8Array } | null }>({ source: file('before.bin') });
    const names: string[] = [];
    const stop = recordOpens(state, (f) => names.push(f.name));
    const source = file('a.bin');
    state.set({ source });
    state.set({ source });
    state.set({ source: null });
    state.set({ source: file('b.bin') });
    stop();
    expect(names).toEqual(['a.bin', 'b.bin']);
  });

  it('leaves out a source that was not opened from a file', () => {
    const state = writable<{ source: { name: string; bytes: Uint8Array } | null }>({ source: null });
    const marked = { subscribe: state.subscribe.bind(state), sourceFromFile: true };
    const names: string[] = [];
    const stop = recordOpens(marked, (f) => names.push(f.name));
    marked.sourceFromFile = false;
    state.set({ source: file('radio.img') });
    state.set({ source: file('import.bin') });
    marked.sourceFromFile = true;
    state.set({ source: file('opened.bin') });
    stop();
    expect(names).toEqual(['opened.bin']);
  });
});
