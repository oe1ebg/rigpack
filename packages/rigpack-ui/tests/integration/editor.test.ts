// Integration tier: the editor flows of the session over the real rigpack-js and both synthetic packs (SPEC R15, R16, ADR 0045):
// the new-entry request, one undo step per add, the explicit save of a file with error findings, and a lossless open-to-save.
import { describe, expect, it } from 'vitest';
import { createSession } from '../../src/logic/session.js';
import { api, hex, memoryPlatform, readBytes } from './support.js';

const packs = [
  {
    pack: 'toyclone',
    list: 'tc.channels',
    base: ['files', 'image_a_basic.tcimg'],
    broken: ['check', 'enum_out_of_range.tcimg'],
    needsValues: false,
    values: {},
  },
  {
    pack: 'toypacket',
    list: 'tp.channels',
    base: ['files', 'image_d_lists.tpimg'],
    broken: ['check', 'enum_out_of_range.tpimg'],
    needsValues: true,
    values: { dwell_ms: 400, freq_khz: 433125, mode: 'NFM', name: 'New', power: 2 },
  },
] as const;

describe.each(packs)('$pack: editor flows over rigpack-js', (p) => {
  const base = (): Uint8Array => readBytes(p.pack, ...p.base);

  it('an add without values is answered at once or with a request error, and the values then add one entry in one undo step', () => {
    const session = createSession(api);
    session.open('base', base());
    const before = session.state.document;
    const count = (): number => {
      const got = session.channels(p.list);
      return got.ok ? got.value.count : -1;
    };
    const first = count();
    const slot = session.addChannel(p.list, {});
    if (!p.needsValues) {
      expect(slot).not.toBeNull();
      expect(count()).toBe(first + 1);
      expect(session.undo()).toBe(true);
    } else {
      expect(slot).toBeNull();
      expect(session.lastAddKind).toBe('request');
      expect(session.state.canUndo).toBe(false);
      expect(session.state.document).toBe(before);
      session.clearError();
      expect(session.addChannel(p.list, p.values)).not.toBeNull();
      expect(count()).toBe(first + 1);
      expect(session.undo()).toBe(true);
    }
    expect(count()).toBe(first);
    expect(session.state.canUndo).toBe(false);
    expect(session.state.document).toBe(before);
  });

  it('a file that is opened and saved without an edit is byte-identical, and so is one that is edited and fully undone', async () => {
    const session = createSession(api);
    const bytes = base();
    session.open('base', bytes);
    session.addChannel(p.list, p.values);
    expect(session.undo()).toBe(true);
    const platform = memoryPlatform();
    expect(await session.saveEdited(platform)).toBe(true);
    expect(hex(platform.saved[0]?.data as Uint8Array)).toBe(hex(bytes));
  });

  it('a file with an error finding is refused by Save edited file, and Save with errors gives the file of the edit function', async () => {
    const broken = readBytes(p.pack, ...p.broken);
    const session = createSession(api);
    session.open('broken', broken);
    expect(session.setChannel(p.list, 1, { name: 'Ed1' })).toBe(true);
    const platform = memoryPlatform();
    expect(await session.saveEdited(platform)).toBe(false);
    expect(platform.saved).toHaveLength(0);
    expect(session.state.forceSave).toBe(true);
    // an edit withdraws the offer
    expect(session.setChannel(p.list, 1, { name: 'Ed2' })).toBe(true);
    expect(session.state.forceSave).toBe(false);
    expect(await session.saveEdited(platform)).toBe(false);
    expect(session.state.forceSave).toBe(true);
    expect(await session.saveWithErrors(platform)).toBe(true);
    expect(platform.saved).toHaveLength(1);
    expect(session.state.forceSave).toBe(false);
    expect(session.state.dirty).toBe(false);
    const doc = api.exportDocument(broken, { lossless: true });
    const edited = api.channelsSet(doc, p.list, 1, { name: 'Ed2' }, { template: broken });
    expect(hex(platform.saved[0]?.data as Uint8Array)).toBe(hex(Uint8Array.from(edited.data ?? [])));
  });

  it('a file without error findings is saved in one step and never offers Save with errors', async () => {
    const session = createSession(api);
    session.open('base', base());
    expect(session.setChannel(p.list, 1, { name: 'Ed1' })).toBe(true);
    const platform = memoryPlatform();
    expect(await session.saveEdited(platform)).toBe(true);
    expect(session.state.forceSave).toBe(false);
  });
});
