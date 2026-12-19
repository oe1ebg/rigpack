import { describe, expect, it } from 'vitest';
import { createSession, documentBytes, effectText, loadSource, refusal } from '../../src/logic/session.js';
import { DOC, EDITED, EFFECTS, SETTINGS, fakeApi, fakePlatform, file, finding, textFile } from './support.js';

const opened = (over: Parameters<typeof fakeApi>[0] = {}) => {
  const api = fakeApi(over);
  const session = createSession(api);
  expect(session.open('made.bin', file('made.bin').bytes)).toBe(true);
  return { api, session };
};

describe('session: open', () => {
  it('opens a file by content, with its check, info and lossless document', () => {
    const { api, session } = opened();
    const st = session.state;
    expect(st.source?.kind).toBe('file');
    expect(st.document).toBe(DOC);
    expect(st.inputReport?.findings).toHaveLength(2);
    expect(st.info).toMatchObject({ widget_count: 3 });
    expect(api.calls['exportDocument']?.[0]?.[1]).toEqual({ lossless: true });
  });

  it('opens a document text when the content is no known file', () => {
    const api = fakeApi();
    const session = createSession(api);
    expect(session.open('doc.json', textFile('doc.json', '{"radio":"x"}').bytes)).toBe(true);
    expect(session.state.source?.kind).toBe('document');
    expect(api.calls['documentFromYaml']).toHaveLength(1);
    expect(session.byteMap()).toMatchObject({ ok: false });
    expect(session.diffWithBuilt()).toBe(false);
  });

  it('refuses text that is no radio document, and a failing check', () => {
    const api = fakeApi({ documentFromYaml: () => ({ nothing: true }) });
    const session = createSession(api);
    expect(session.open('t.txt', textFile('t.txt', '{"a":1}').bytes)).toBe(false);
    expect(session.state.error).toContain('not a radio document');
    const bad = createSession(
      fakeApi({
        check: () => {
          throw new Error('check failed');
        },
      }),
    );
    expect(bad.open('a.bin', file('a.bin').bytes)).toBe(false);
    expect(loadSource(fakeApi(), 'a.bin', new Uint8Array([0, 1, 2]))).toMatchObject({ ok: true });
    expect(loadSource(fakeApi({ detect: () => { throw new Error('unknown'); } }), 'a.bin', new Uint8Array([0, 1]))).toMatchObject({ ok: false });
    expect(loadSource(fakeApi({ exportDocument: () => { throw new Error('export'); } }), 'a.bin', new Uint8Array([1]))).toMatchObject({ ok: false });
  });

  it('keeps the earlier document when an open fails', () => {
    const { session } = opened({
      documentFromYaml: () => {
        throw new Error('bad yaml');
      },
    });
    const before = session.state.document;
    expect(session.open('bad.txt', textFile('bad.txt', '{"a":').bytes)).toBe(false);
    expect(session.state.document).toBe(before);
    expect(session.state.error).toBeTruthy();
    session.clearError();
    expect(session.state.error).toBeNull();
  });

  it('leaves the session unchanged when the dialog is cancelled', async () => {
    const { session } = opened();
    const before = session.state;
    expect(await session.openWith(fakePlatform({ files: [null] }))).toBe(false);
    expect(session.state).toBe(before);
    expect(await session.openWith(fakePlatform({ files: [file('new.bin')] }))).toBe(true);
    expect(session.state.source?.name).toBe('new.bin');
    session.close();
    expect(session.state.source).toBeNull();
  });

  it('survives a failing info', () => {
    const session = createSession(fakeApi({ info: () => { throw new Error('no info'); } }));
    expect(session.open('a.bin', file('a.bin').bytes)).toBe(true);
    expect(session.state.info).toBeNull();
  });
});

describe('session: edits', () => {
  it('lists, reads and edits channels through the API object with the file as template', () => {
    const { api, session } = opened();
    expect(session.lists().map((l) => l.list)).toEqual(['madeup.list_a']);
    expect(api.calls['channelLists']?.[0]).toEqual(['madeup']);
    expect(session.channels('madeup.list_a')).toMatchObject({ ok: true });
    expect(session.setChannel('madeup.list_a', 1, { label: 'New' })).toBe(true);
    const args = api.calls['channelsSet']?.[0] ?? [];
    expect(args.slice(1, 4)).toEqual(['madeup.list_a', 1, { label: 'New' }]);
    expect(args[4]).toMatchObject({ template: expect.any(Uint8Array) });
    expect(session.state.document).toBe(EDITED);
    expect(session.state).toMatchObject({ dirty: true, canUndo: true, canRedo: false });
    expect(session.state.log).toEqual(['madeup.list_a slot 1: label']);
  });

  it('shows a refusal and leaves the document the same object', () => {
    const { session } = opened({
      channelsSet: () => ({ document: null, applied: false, findings: [finding({ code: 'slot-taken', message: 'no' })], changed: [], created: false }),
      channelsDelete: () => ({ document: null, applied: false, findings: [], removed: 0, slots: [] }),
      settingsSet: () => ({ document: null, applied: false, findings: [finding({ code: 'out-of-range', message: 'too big' })], old: 1, new: 2 }),
    });
    const before = session.state.document;
    expect(session.setChannel('madeup.list_a', 1, { label: 'x' })).toBe(false);
    expect(session.state.error).toBe('slot-taken: no');
    expect(session.deleteChannels('madeup.list_a', [1])).toBe(false);
    expect(session.state.error).toBe('the edit was refused');
    expect(session.setSetting('volume', 99)).toBe(false);
    expect(session.state.error).toBe('out-of-range: too big');
    expect(session.state.document).toBe(before);
    expect(session.state.dirty).toBe(false);
  });

  it('shows a RigpackError of an edit and keeps the document', () => {
    const boom = () => {
      throw Object.assign(new Error('unknown list'), { name: 'RigpackError', kind: 'request' });
    };
    const { session } = opened({ channelsSet: boom, channelsDelete: boom, settingsSet: boom });
    const before = session.state.document;
    expect(session.setChannel('x', 1, {})).toBe(false);
    expect(session.deleteChannels('x', [1])).toBe(false);
    expect(session.setSetting('x', 1)).toBe(false);
    expect(session.state.error).toBe('unknown list');
    expect(session.state.document).toBe(before);
  });

  it('does nothing for an edit that changes nothing, and refuses a delete of nothing', () => {
    const { session } = opened({
      channelsSet: () => ({ document: EDITED, applied: true, findings: [], changed: [], created: false }),
      channelsDelete: () => ({ document: EDITED, applied: true, findings: [], removed: 0, slots: [] }),
      settingsSet: () => ({ document: EDITED, applied: true, findings: [], old: 1, new: 1 }),
    });
    expect(session.setChannel('l', 1, {})).toBe(true);
    expect(session.setSetting('volume', 1)).toBe(true);
    expect(session.state.dirty).toBe(false);
    expect(session.deleteChannels('l', [1])).toBe(false);
  });

  it('creates an entry, deletes entries, sets a setting, undoes, redoes and reverts', () => {
    const { session } = opened({ channelsSet: (_d, l, slot) => ({ document: EDITED, list: l, slot, created: true, changed: [], applied: true, findings: [] }) });
    expect(session.setChannel('l', 5, {})).toBe(true);
    expect(session.state.log[0]).toBe('created l slot 5');
    expect(session.deleteChannels('l', [5])).toBe(true);
    expect(session.setSetting('volume', 6)).toBe(true);
    expect(session.state.log[2]).toBe('setting volume: 4 → 6');
    expect(session.undo()).toBe(true);
    expect(session.state.canRedo).toBe(true);
    expect(session.redo()).toBe(true);
    expect(session.undo() && session.undo() && session.undo()).toBe(true);
    expect(session.state.dirty).toBe(false);
    expect(session.undo()).toBe(false);
    expect(session.redo() && session.redo() && session.redo()).toBe(true);
    expect(session.redo()).toBe(false);
    expect(session.revert()).toBe(true);
    expect(session.state).toMatchObject({ dirty: false, document: DOC });
    session.close();
    expect(session.revert()).toBe(false);
  });

  it('keeps the earlier report when the check of an edited document fails', () => {
    let calls = 0;
    const { session } = opened({
      check: () => {
        calls += 1;
        if (calls > 1) throw new Error('check of document failed');
        return { format: 'x', findings: [], notes: [], ok: true };
      },
    });
    const report = session.state.report;
    expect(session.setSetting('volume', 6)).toBe(true);
    expect(session.state.report).toBe(report);
    expect(session.state.error).toBeNull();
  });

  it('shows a companion field that a cleared reference changes in the trial delete, and the refusal of a lock', () => {
    const effects = [{ target: 'level', action: 'reset', old: 4, new: 0, cause: 'label' }];
    const { session } = opened({
      channelsDelete: (_d, list) => ({ document: EDITED, list, removed: 1, slots: [0], applied: true, findings: [], effects, data: new Uint8Array(18) }) as never,
    });
    const got = session.previewDelete('madeup.list_a', [0]);
    expect(got.ok && got.value.effects).toEqual(['level: 4 → 0 (reset because label is cleared)']);
    const none = opened().session.previewDelete('madeup.list_a', [0]);
    expect(none.ok && none.value.effects).toEqual([]);
    const lock = { code: 'field-not-editable', message: 'index.home is not editable: the condition on channel_total does not hold' };
    const locked = opened({ channelsDelete: () => ({ document: null, applied: false, findings: [lock], removed: 0, slots: [], effects: [] }) as never }).session.previewDelete('madeup.list_a', [0]);
    expect(locked.ok && locked.value.document).toBeNull();
    expect(locked.ok && locked.value.findings).toEqual([lock]);
    expect(locked.ok && locked.value.effects).toEqual([]);
  });

  it('shows the effects of a committed delete in the status', () => {
    const effects = [{ target: 'level', action: 'reset', old: 4, new: 0, cause: 'label' }];
    const { session } = opened({
      channelsDelete: (_d, list) => ({ document: EDITED, list, removed: 1, slots: [0], applied: true, findings: [], effects, data: new Uint8Array(18) }) as never,
    });
    expect(session.deleteChannels('madeup.list_a', [0])).toBe(true);
    expect(session.state.effects).toEqual(['reset level: 4 → 0, caused by label']);
  });

  it('has no lists for a document without a pack, and reads settings', () => {
    const { session } = opened({ exportDocument: () => ({ radio: 'x' }) });
    expect(session.lists()).toEqual([]);
    expect(session.settings()).toMatchObject({ ok: true });
    session.close();
    expect(session.settings()).toMatchObject({ ok: false });
    expect(session.channels('x')).toMatchObject({ ok: false });
    const fails = opened({ channelLists: () => { throw new Error('x'); } }).session;
    expect(fails.lists()).toEqual([]);
  });
});

describe('session: export, import, build, diff, bytes', () => {
  it('exports the document as JSON and as YAML through the Platform', async () => {
    const { session } = opened();
    const platform = fakePlatform();
    expect(await session.saveDocument(platform, 'json')).toBe(true);
    expect(await session.saveDocument(platform, 'yaml')).toBe(true);
    expect(platform.saved.map((s) => s.suggestedName)).toEqual(['made.json', 'made.yaml']);
    expect(JSON.parse(String(platform.saved[0]?.data))).toEqual(DOC);
    expect(platform.saved[1]?.data).toBe('made: up\n');
    session.close();
    expect(await session.saveDocument(platform, 'json')).toBe(false);
    expect(session.documentText('yaml')).toMatchObject({ ok: false });
  });

  it('imports a document: documentFromYaml, then build, then opens the built bytes', async () => {
    const { api, session } = opened();
    const platform = fakePlatform({ files: [textFile('edited.yaml', 'radio: x\n')] });
    expect(await session.importWith(platform)).toBe(true);
    expect(api.calls['documentFromYaml']?.at(-1)).toEqual(['radio: x\n']);
    expect(api.calls['build']).toHaveLength(1);
    expect(session.state.source?.name).toBe('edited.bin');
    expect(await session.importWith(fakePlatform())).toBe(false);
  });

  it('keeps the open document when an import is refused', () => {
    const { session } = opened({
      documentFromYaml: () => {
        throw new Error('bad yaml');
      },
    });
    const before = session.state.document;
    expect(session.importText('x', 'bad.yaml')).toBe(false);
    expect(session.state.error).toContain('bad yaml');
    expect(session.state.document).toBe(before);
    const refused = opened({ build: () => { throw new Error('refused build'); } }).session;
    expect(refused.importText('x', 'a.yaml')).toBe(false);
    expect(refused.state.error).toContain('refused build');
  });

  it('builds and saves the edited file under a name that is not the original', async () => {
    const { api, session } = opened();
    const platform = fakePlatform();
    expect(await session.saveBuilt(platform)).toBe(false);
    expect(await session.saveEdited(platform)).toBe(true);
    expect(platform.saved[0]).toMatchObject({ suggestedName: 'made.edited.bin' });
    expect(platform.saved[0]?.data).toEqual(new Uint8Array([1, 2, 3]));
    expect(api.calls['build']?.[0]?.[1]).toMatchObject({ template: expect.any(Uint8Array) });
    expect(session.build({ force: true })).toMatchObject({ ok: true });
    expect(api.calls['build']?.[1]?.[1]).toMatchObject({ force: true });
    expect(await session.saveBuilt(platform)).toBe(true);
    session.close();
    expect(session.build()).toMatchObject({ ok: false });
    const bad = opened({ build: () => { throw new Error('refused'); } });
    expect(await bad.session.saveEdited(platform)).toBe(false);
  });

  it('offers a forced save only after a refused save of the current document', async () => {
    const platform = fakePlatform();
    const refuse = (_doc: unknown, o?: { force?: boolean }) => {
      if (!o?.force) throw new Error('error findings');
      return { data: new Uint8Array([9]), findings: [] };
    };
    const { session } = opened({ build: refuse as never });
    expect(await session.saveWithErrors(platform)).toBe(false);
    expect(platform.saved).toHaveLength(0);
    expect(await session.saveEdited(platform)).toBe(false);
    expect(session.state.forceSave).toBe(true);
    expect(platform.saved).toHaveLength(0);
    session.close();
    expect(session.state.forceSave).toBe(false);
    const again = opened({ build: refuse as never }).session;
    await again.saveEdited(platform);
    expect(await again.saveWithErrors(platform)).toBe(true);
    expect(platform.saved).toHaveLength(1);
    expect(again.state.forceSave).toBe(false);
  });

  it('compares with a second file or with the built file', async () => {
    const { api, session } = opened();
    expect(session.setSecond('b.bin', file('b.bin').bytes)).toBe(true);
    expect(session.state.diffLabel).toBe('made.bin ↔ b.bin');
    expect(await session.openSecondWith(fakePlatform({ files: [file('c.bin')] }))).toBe(true);
    expect(await session.openSecondWith(fakePlatform())).toBe(false);
    expect(session.diffWithBuilt()).toBe(true);
    expect(api.calls['diff']).toHaveLength(3);
    expect(session.setSecond('x.json', textFile('x.json', '{"a":1}').bytes)).toBe(false);
    const failing = opened({ diff: () => { throw new Error('no diff'); } }).session;
    expect(failing.setSecond('b.bin', file('b.bin').bytes)).toBe(false);
    expect(failing.diffWithBuilt()).toBe(false);
    const noBuild = opened({ build: () => { throw new Error('refused'); } }).session;
    expect(noBuild.diffWithBuilt()).toBe(false);
  });

  it('maps the bytes of the file once', () => {
    const { api, session } = opened();
    const first = session.byteMap();
    expect(first.ok && first.value.segments.length).toBeGreaterThan(0);
    session.byteMap();
    expect(api.calls['regions']).toHaveLength(1);
    const bad = opened({ regions: () => { throw new Error('no regions'); } }).session;
    expect(bad.byteMap()).toMatchObject({ ok: false });
    session.close();
    expect(session.byteMap()).toMatchObject({ ok: false });
  });

  it('opens an image read from a radio like a file, and encodes a document', () => {
    const { session } = opened();
    expect(session.openImage('r.bin', new Uint8Array([9, 9]))).toBe(true);
    expect(session.state.source?.name).toBe('r.bin');
    expect(new TextDecoder().decode(documentBytes(DOC))).toContain('"radio"');
    expect(refusal([])).toBe('the edit was refused');
  });
});

describe('session: the saved mark', () => {
  /** An API whose settings edits answer a new document each time, as the real edit functions do. */
  const fresh = () => {
    let n = 0;
    return {
      settingsSet: (_d: unknown, setting: unknown, value: unknown) => {
        n += 1;
        return { document: { ...EDITED, n } as unknown, setting, old: 4, new: value, applied: true, findings: [], data: new Uint8Array(18).fill(5) };
      },
    };
  };

  it('clears the edited mark when saveFile resolves, for saveEdited and for saveBuilt', async () => {
    const { session } = opened(fresh());
    const platform = fakePlatform();
    expect(session.setSetting('volume', 6)).toBe(true);
    const before = { ...session.state };
    expect(await session.saveEdited(platform)).toBe(true);
    expect(session.state.dirty).toBe(false);
    expect(session.state).toMatchObject({ canUndo: before.canUndo, canRedo: before.canRedo, log: before.log });
    expect(session.state.document).toBe(before.document);
    expect(session.setSetting('volume', 7)).toBe(true);
    expect(session.state.dirty).toBe(true);
    expect(session.build()).toMatchObject({ ok: true });
    expect(await session.saveBuilt(platform)).toBe(true);
    expect(session.state.dirty).toBe(false);
  });

  it('marks the document that was built, not the one at the time the promise resolves', async () => {
    const { session } = opened(fresh());
    let release: () => void = () => undefined;
    const platform = fakePlatform();
    platform.saveFile = () => new Promise<void>((resolve) => { release = resolve; });
    session.setSetting('volume', 6);
    const pending = session.saveEdited(platform);
    session.setSetting('volume', 7);
    release();
    expect(await pending).toBe(true);
    expect(session.state.dirty).toBe(true);
  });

  it('keeps the mark when saveFile rejects or the build fails', async () => {
    const { session } = opened(fresh());
    const platform = fakePlatform();
    platform.saveFile = async () => {
      throw new Error('disk full');
    };
    session.setSetting('volume', 6);
    await expect(session.saveEdited(platform)).rejects.toThrow('disk full');
    expect(session.state.dirty).toBe(true);
    await expect(session.saveBuilt(platform)).rejects.toThrow('disk full');
    expect(session.state.dirty).toBe(true);
    const bad = opened({ ...fresh(), build: () => { throw new Error('refused'); } });
    bad.session.setSetting('volume', 6);
    const ok = fakePlatform();
    expect(await bad.session.saveEdited(ok)).toBe(false);
    expect(ok.saved).toHaveLength(0);
    expect(bad.session.state).toMatchObject({ dirty: true, error: 'refused' });
    const none = opened(fresh());
    expect(await none.session.saveBuilt(ok)).toBe(false);
    expect(none.session.state).toMatchObject({ dirty: false, error: 'build the file first' });
  });

  it('follows the saved document through undo and redo', async () => {
    const { session } = opened(fresh());
    session.setSetting('volume', 6);
    expect(await session.saveEdited(fakePlatform())).toBe(true);
    session.setSetting('volume', 7);
    expect(session.state.dirty).toBe(true);
    session.undo();
    expect(session.state.dirty).toBe(false);
    session.undo();
    expect(session.state.dirty).toBe(true);
    session.redo();
    expect(session.state.dirty).toBe(false);
    session.redo();
    expect(session.state.dirty).toBe(true);
  });

  it('behaves as before without a save, and resets on open, revert and close', async () => {
    const { session } = opened(fresh());
    session.setSetting('volume', 6);
    session.undo();
    expect(session.state.dirty).toBe(false);
    session.setSetting('volume', 6);
    session.setSetting('volume', 7);
    session.undo();
    expect(session.state.dirty).toBe(true);
    await session.saveEdited(fakePlatform());
    expect(session.state.dirty).toBe(false);
    expect(session.revert()).toBe(true);
    expect(session.state.dirty).toBe(false);
    session.setSetting('volume', 8);
    expect(session.state.dirty).toBe(true);
    session.close();
    expect(session.state.dirty).toBe(false);
  });

  it('leaves the mark alone for the document export and ignores a save that finishes after a close', async () => {
    const { session } = opened(fresh());
    session.setSetting('volume', 6);
    await session.saveDocument(fakePlatform(), 'json');
    expect(session.state.dirty).toBe(true);
    let release: () => void = () => undefined;
    const platform = fakePlatform();
    platform.saveFile = () => new Promise<void>((resolve) => { release = resolve; });
    const pending = session.saveEdited(platform);
    session.close();
    release();
    await pending;
    expect(session.state.dirty).toBe(false);
    expect(session.state.document).toBeNull();
  });
});

describe('session: side effects of the dependency rules', () => {
  it('shows the side effects an applied edit reports, in the status and in the log, and clears them on the next edit', () => {
    const { session } = opened({
      settingsSet: (_d: unknown, setting: unknown, value: unknown) => ({ document: EDITED, setting, old: 'light', new: value, effects: EFFECTS, applied: true, findings: [], data: new Uint8Array(18) }),
    });
    expect(session.state.effects).toEqual([]);
    expect(session.setSetting('theme', 'dark')).toBe(true);
    expect(session.state.effects).toEqual(['set volume: 4 → 8, caused by theme']);
    expect(session.state.log.at(-1)).toContain('set volume: 4 → 8, caused by theme');
    expect(session.undo()).toBe(true);
    expect(session.state.effects).toEqual([]);
  });

  const SECRET = { key: 'lock_code', type: 'bcd_be', choices: null, range: null, unit: null, read_only: false, value: { redacted: true } };
  const withSecret = (over: Record<string, unknown> = {}) =>
    opened({ settingsGet: () => ({ pack: 'madeup', setting: null, settings: [...SETTINGS, SECRET] }), ...over } as never);
  const MARKER = JSON.stringify({ redacted: true });

  it('a secret setting edit names the key and shows the placeholder, never a value or the marker', () => {
    for (const [oldV, newV] of [[{ redacted: true }, 'hunter2'], ['hunter1', 'hunter2']]) {
      const { session } = withSecret({
        settingsSet: (_d: unknown, setting: unknown) => ({ document: EDITED, setting, old: oldV, new: newV, effects: [], applied: true, findings: [], data: new Uint8Array(18) }),
      });
      expect(session.setSetting('lock_code', 'hunter2')).toBe(true);
      const line = session.state.log.at(-1) ?? '';
      expect(line).toContain('lock_code');
      expect(line).toContain('redacted → redacted');
      for (const bad of ['hunter1', 'hunter2', MARKER]) expect(line).not.toContain(bad);
    }
  });

  it('an ordinary setting edit keeps its history text', () => {
    const { session } = withSecret({
      settingsSet: (_d: unknown, setting: unknown, value: unknown) => ({ document: EDITED, setting, old: 4, new: value, effects: [], applied: true, findings: [], data: new Uint8Array(18) }),
    });
    expect(session.setSetting('volume', 6)).toBe(true);
    expect(session.state.log.at(-1)).toBe('setting volume: 4 → 6');
  });

  it('effects: a secret target shows placeholders, a secret cause is named only, ordinary effects are unchanged', () => {
    const secrets = new Set(['lock_code']);
    const onSecret = effectText({ target: 'lock_code', action: 'set', old: { redacted: true }, new: 'hunter2', cause: 'theme' } as never, secrets);
    expect(onSecret).toBe('set lock_code: redacted → redacted, caused by theme');
    const fromSecret = effectText({ target: 'volume', action: 'set', old: 4, new: 8, cause: 'lock_code' } as never, secrets);
    expect(fromSecret).toBe('set volume: 4 → 8, caused by lock_code');
    expect(effectText(EFFECTS[0] as never)).toBe('set volume: 4 → 8, caused by theme');
    const { session } = withSecret({
      settingsSet: (_d: unknown, setting: unknown, value: unknown) => ({
        document: EDITED,
        setting,
        old: 'light',
        new: value,
        effects: [{ target: 'lock_code', action: 'set', old: 'hunter1', new: 'hunter2', cause: 'theme' }],
        applied: true,
        findings: [],
        data: new Uint8Array(18),
      }),
    });
    expect(session.setSetting('theme', 'dark')).toBe(true);
    for (const text of [...session.state.effects, ...session.state.log]) {
      expect(text).not.toContain('hunter');
      expect(text).not.toContain(MARKER);
    }
    expect(session.state.effects).toEqual(['set lock_code: redacted → redacted, caused by theme']);
  });

  it('a refused edit of a secret setting names the key and no value', () => {
    for (const settingsSet of [
      () => {
        throw new Error('value hunter2 is out of range');
      },
      () => ({ document: null, setting: 'lock_code', old: null, new: null, effects: [], applied: false, findings: [finding({ message: 'hunter2 is wrong' })], data: null }),
    ]) {
      const { session } = withSecret({ settingsSet });
      expect(session.setSetting('lock_code', 'hunter2')).toBe(false);
      expect(session.state.error).toContain('lock_code');
      expect(session.state.error).not.toContain('hunter2');
      expect(session.state.document).toBe(DOC);
    }
  });

  const CODE = { key: 'code', type: 'bcd_be', choices: null, range: null, unit: null, read_only: false };
  const withSecretColumn = (over: Record<string, unknown> = {}) =>
    opened({
      channelsGet: (_d: unknown, list: unknown) => ({
        pack: 'madeup',
        list,
        count: 1,
        columns: [CODE, { key: 'label', type: 'string', choices: null, range: null, unit: null, read_only: false }],
        entries: [{ slot: 0, label: 'One', code: { redacted: true } }],
      }),
      ...over,
    } as never);

  it('a refused channel edit of a secret column names the key and no value, from an error or from findings', () => {
    for (const channelsSet of [
      () => {
        throw new Error('value hunter2 is out of range');
      },
      () => ({ document: null, applied: false, findings: [finding({ message: 'hunter2 is wrong' })], changed: [], created: false }),
    ]) {
      const { session } = withSecretColumn({ channelsSet });
      expect(session.setChannel('madeup.list_a', 0, { code: 'hunter2' })).toBe(false);
      expect(session.state.error).toBe('code is secret and redacted, it is not edited');
      expect(session.state.document).toBe(DOC);
    }
    // an ordinary column of the same list keeps the core's refusal text
    const { session } = withSecretColumn({
      channelsSet: () => ({ document: null, applied: false, findings: [finding({ code: 'slot-taken', message: 'no' })], changed: [], created: false }),
    });
    expect(session.setChannel('madeup.list_a', 0, { label: 'x' })).toBe(false);
    expect(session.state.error).toBe('slot-taken: no');
  });

  it('a channel edit passes the secret columns to the effect texts', () => {
    const { session } = withSecretColumn({
      channelsSet: (_d: unknown, list: unknown, slot: unknown) => ({
        document: EDITED,
        list,
        slot,
        created: false,
        changed: ['label'],
        effects: [{ target: 'code', action: 'set', old: 'hunter1', new: 'hunter2', cause: 'label' }],
        applied: true,
        findings: [],
        data: new Uint8Array(18),
      }),
    });
    expect(session.setChannel('madeup.list_a', 0, { label: 'x' })).toBe(true);
    for (const text of [...session.state.effects, ...session.state.log]) expect(text).not.toContain('hunter');
    expect(session.state.effects).toEqual(['set code: redacted → redacted, caused by label']);
  });

  it('an edit without side effects (or a core that reports none) shows none', () => {
    const { session } = opened();
    expect(session.setSetting('volume', 6)).toBe(true);
    expect(session.state.effects).toEqual([]);
  });
});

describe('imageForWrite', () => {
  it('builds the image of the working document again on each call and changes no state', () => {
    let built = 0;
    const api = fakeApi({ build: () => ({ bytes: 1, sha256: 'x', notes: [], errors: 0, warnings: 0, data: new Uint8Array([++built]) }) });
    const session = createSession(api);
    expect(session.imageForWrite()).toEqual({ ok: false, error: 'no file is open' });
    session.open('made.bin', file('made.bin').bytes);
    const before = session.state;
    expect(session.imageForWrite()).toEqual({ ok: true, value: new Uint8Array([1]) });
    expect(session.imageForWrite()).toEqual({ ok: true, value: new Uint8Array([2]) });
    expect(session.state).toBe(before);
  });

  it('answers a refusal of the core as data, with no banner', () => {
    const api = fakeApi({ build: () => { throw new Error('made-up build refusal'); } });
    const session = createSession(api);
    session.open('made.bin', file('made.bin').bytes);
    expect(session.imageForWrite()).toEqual({ ok: false, error: 'made-up build refusal' });
    expect(session.state.error).toBeNull();
  });
});
