// Integration tier: the session logic over the real rigpack-js and every edit case of both packs (no components).
import path from 'node:path';
import { describe, expect, it } from 'vitest';
import { describeDiff } from '../../src/logic/diffView.js';
import { REDACTED_TEXT } from '../../src/logic/format.js';
import { createSession } from '../../src/logic/session.js';
import { secretKeys } from '../../src/logic/settingsForm.js';
import { CALLS_WITHOUT_SESSION, PACKS, api, baseOf, editCase, expectedOf, hex, memoryPlatform, readBytes, readJson } from './support.js';
import type { ApiEditCase } from './support.js';

const names = (pack: string): string[] =>
  Object.keys(readJson<{ files: Record<string, unknown> }>('MANIFEST.json').files)
    .map((k) => k.split('/'))
    .filter((p) => p[0] === pack && p[1] === 'api_edits' && p[2]?.endsWith('.json'))
    .map((p) => (p[2] ?? '').slice(0, -'.json'.length));

describe.each(PACKS)('%s: the session over rigpack-js', (pack) => {
  const all = names(pack).map((n) => editCase(pack, n));
  const left = (c: ApiEditCase): boolean => (CALLS_WITHOUT_SESSION as readonly string[]).includes(c.call.fn);
  const cases = all.filter((c): c is ApiEditCase => c.outcome.kind === 'bytes' && !left(c));

  it('leaves out, by name, the calls that the session does not have, and nothing else', () => {
    const skipped = new Set(all.filter(left).map((c) => c.call.fn));
    expect([...skipped].sort()).toEqual([...CALLS_WITHOUT_SESSION].sort());
    for (const c of cases) expect(['channels_set', 'channels_delete', 'settings_set']).toContain(c.call.fn);
  });

  it('has byte cases to run', () => {
    expect(cases.length).toBeGreaterThan(0);
  });

  it.each(cases.map((c) => [c.name, c] as const))('%s: the edited file built from the session equals the expected image', async (_, c) => {
    const session = createSession(api);
    expect(session.open(path.basename(c.base), baseOf(c))).toBe(true);
    expect(session.state.inputReport?.ok).toBeDefined();
    const call = c.call;
    if (call.fn !== 'channels_set' && call.fn !== 'channels_delete' && call.fn !== 'settings_set') throw new Error(call.fn);
    const ok =
      call.fn === 'channels_set'
        ? session.setChannel(call.list, call.slot, call.values)
        : call.fn === 'channels_delete'
          ? session.deleteChannels(call.list, call.slots)
          : session.setSetting(call.setting, call.value);
    expect(ok, session.state.error ?? '').toBe(true);
    // the side effects the case expects are shown in the status
    expect(session.state.effects).toEqual((c.outcome.kind === 'bytes' ? (c.outcome.effects ?? []) : []).map((e) => `${e.action} ${e.target}: ${JSON.stringify(e.old)} → ${JSON.stringify(e.new)}, caused by ${e.cause}`));
    const platform = memoryPlatform();
    expect(await session.saveEdited(platform)).toBe(true);
    expect(hex(platform.saved[0]?.data as Uint8Array)).toBe(hex(expectedOf(c)));
    expect(session.state.document).not.toBeNull();
    // the saved file is the working document: the edited mark is clear
    expect(session.state.dirty).toBe(false);
    // the check of the edited document stays shown: the file still differs from the opened one
    expect(session.state.changed).toBe(true);
  });

  it('lists the lists of the pack, the settings and the byte map of an opened file', () => {
    const c = editCase(pack, 'set_in_place');
    const session = createSession(api);
    session.open(path.basename(c.base), baseOf(c));
    expect(session.lists().length).toBeGreaterThan(0);
    expect(session.settings()).toMatchObject({ ok: true });
    const map = session.byteMap();
    expect(map.ok && map.value.coverage.total).toBe(baseOf(c).length);
    // the packet pack's records have no fixed regions: the byte map reports the body after the header as one gap
    expect(map.ok && map.value.issues).toEqual(pack === 'toyclone' ? [] : [{ kind: 'gap', offset: 32, size: baseOf(c).length - 32 }]);
  });
});

describe('no secret value in history, effect or error texts', () => {
  const MARKER = JSON.stringify({ redacted: true });
  const clean = (texts: string[], secrets: Record<string, unknown>): void => {
    for (const t of texts) {
      expect(t).not.toContain(MARKER);
      for (const v of Object.values(secrets)) expect(t).not.toContain(String(v));
    }
  };

  it('toyclone: an ordinary edit, a refused secret edit, undo and redo leave no secret in the texts', () => {
    const secrets = readJson<{ secrets: Record<string, unknown> }>('toyclone', 'files', 'image_a_basic.secrets.json').secrets;
    const c = editCase('toyclone', 'setting_range');
    const session = createSession(api);
    const bytes = readBytes('toyclone', 'files', 'image_a_basic.tcimg');
    expect(session.open('image_a_basic.tcimg', bytes)).toBe(true);
    const call = c.call as Extract<ApiEditCase['call'], { fn: 'settings_set' }>;
    const texts: string[] = [];
    expect(session.setSetting(call.setting, call.value)).toBe(true);
    texts.push(...session.state.log, ...session.state.effects);
    expect(session.state.log.at(-1)).toContain(call.setting);
    expect(session.setSetting('lock_code', 4321)).toBe(false);
    expect(session.state.error).toContain('lock_code');
    expect(session.state.error).not.toContain('4321');
    texts.push(session.state.error ?? '');
    expect(session.undo()).toBe(true);
    texts.push(...session.state.log, ...session.state.effects);
    expect(session.redo()).toBe(true);
    texts.push(...session.state.log, ...session.state.effects);
    clean(texts, secrets);
  });

  it('toyclone: a channel edit over the real core keeps the secrets out of its texts, and a refused channel edit shows the core text', () => {
    // the toy packs declare no secret channel column: the secret refusal of the grid is covered with a fake core in the unit tier
    const secrets = readJson<{ secrets: Record<string, unknown> }>('toyclone', 'files', 'image_a_basic.secrets.json').secrets;
    const c = editCase('toyclone', 'set_in_place');
    const session = createSession(api);
    expect(session.open(path.basename(c.base), baseOf(c))).toBe(true);
    const call = c.call as Extract<ApiEditCase['call'], { fn: 'channels_set' }>;
    expect(session.setChannel(call.list, call.slot, call.values), session.state.error ?? '').toBe(true);
    const texts = [...session.state.log, ...session.state.effects];
    expect(session.setChannel(call.list, call.slot, { no_such_column: 1 })).toBe(false);
    texts.push(session.state.error ?? '');
    expect(session.state.error).not.toBe('');
    clean(texts, secrets);
  });

  it('toypacket: the effect texts of an ordinary edit name the changed keys', () => {
    const c = editCase('toypacket', 'dep_setting_effect');
    const session = createSession(api);
    expect(session.open(path.basename(c.base), baseOf(c))).toBe(true);
    const call = c.call as Extract<ApiEditCase['call'], { fn: 'settings_set' }>;
    expect(session.setSetting(call.setting, call.value), session.state.error ?? '').toBe(true);
    expect(session.state.log.at(-1)).toContain(call.setting);
    expect(session.state.effects.length).toBeGreaterThan(0);
    for (const t of session.state.effects) expect(t).not.toContain(MARKER);
  });
});

describe('toypacket: the dependency rules through the session', () => {
  const open = (name: string) => {
    const c = editCase('toypacket', name);
    const session = createSession(api);
    expect(session.open(path.basename(c.base), baseOf(c))).toBe(true);
    return { c, session };
  };

  it('a locked setting is reported by the form data and its edit is refused with field-not-editable', () => {
    const { session } = open('dep_setting_refused');
    const got = session.settings();
    expect(got.ok && got.value.settings.find((s) => s.key === 'volume')).toMatchObject({ editable: false, blocked_by: 'language' });
    expect(session.setSetting('volume', 9)).toBe(false);
    expect(session.state.error).toContain('field-not-editable');
  });

  it('channelsGet lists the locked fields of the entries', () => {
    const { session } = open('dep_refused');
    const got = session.channels('tp.channels');
    expect(got.ok && got.value.locked).toEqual([
      { slot: 2, key: 'dwell_ms', blocked_by: 'mode' },
      { slot: 3, key: 'dwell_ms', blocked_by: 'mode' },
    ]);
    expect(session.setChannel('tp.channels', 2, { dwell_ms: 100 })).toBe(false);
  });
});

describe('toyclone: a secret that differs in the compare view', () => {
  const lock = (name: string): string => String(readJson<{ secrets: Record<string, unknown> }>('toyclone', 'files', `${name}.secrets.json`).secrets['settings.lock_code']);
  const open = (name: string, second: string) => {
    const session = createSession(api);
    expect(session.open(`${name}.tcimg`, readBytes('toyclone', 'files', `${name}.tcimg`))).toBe(true);
    expect(session.setSecond(`${second}.tcimg`, readBytes('toyclone', 'files', `${second}.tcimg`))).toBe(true);
    return session;
  };

  it('lists the lock code as changed, with the placeholder and no value or marker', () => {
    const session = open('image_a_basic', 'image_a_full');
    const secrets = secretKeys(session.settings().ok ? (session.settings() as { ok: true; value: Parameters<typeof secretKeys>[0] }).value : null);
    const view = describeDiff(session.state.diff, secrets);
    const row = view.named.find((r) => r.path === 'settings.lock_code');
    expect(row).toEqual({ path: 'settings.lock_code', old: REDACTED_TEXT, new: REDACTED_TEXT, change: 'changed' });
    const text = JSON.stringify({ view, label: session.state.diffLabel });
    for (const v of [lock('image_a_basic'), lock('image_a_full')]) expect(text).not.toContain(v);
    expect(text).not.toContain(JSON.stringify({ redacted: true }));
  });

  it('shows no lock code row for two files with equal lock codes', () => {
    const session = open('image_a_basic', 'image_a_edit');
    const view = describeDiff(session.state.diff);
    expect(view.named.some((r) => r.path === 'settings.lock_code')).toBe(false);
  });
});
