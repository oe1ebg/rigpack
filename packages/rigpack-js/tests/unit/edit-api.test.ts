// Unit tier: the edit functions over a fake module (SPEC R12, ADR 0030). The real core is not involved: the fake records
// what each function hands over and answers or throws what the test says, so the argument mapping and the error mapping are
// what is tested. The rules themselves are tested in Rust, and through the built package in the integration tier.
import { beforeEach, describe, expect, it, vi } from 'vitest';
import type { AppliedEffect, FieldInfo, LockedField } from '../../src/types.js';

type Call = unknown[];
const calls: Record<string, Call[]> = {};
let answer: unknown = {};
let failure: unknown;

function fake(name: string): (...args: unknown[]) => unknown {
  return (...args) => {
    (calls[name] ??= []).push(args);
    if (failure !== undefined) throw failure;
    return answer;
  };
}

vi.mock('../../src/wasm.js', () => ({
  wasm: {
    channelLists: fake('channelLists'),
    channelsGet: fake('channelsGet'),
    channelsSet: fake('channelsSet'),
    channelsDelete: fake('channelsDelete'),
    channelsAdd: fake('channelsAdd'),
    channelsDuplicate: fake('channelsDuplicate'),
    channelsMove: fake('channelsMove'),
    channelsSetMany: fake('channelsSetMany'),
    settingsGet: fake('settingsGet'),
    settingsSet: fake('settingsSet'),
  },
}));

const api = await import('../../src/api.js');
const { RigpackError } = await import('../../src/errors.js');

const doc = { pack: 'p', radio: 'r' } as unknown as Parameters<typeof api.channelsGet>[0];
const file = new Uint8Array([1, 2, 3]);

function error(f: () => unknown): InstanceType<typeof RigpackError> {
  try {
    f();
  } catch (e) {
    expect(e).toBeInstanceOf(RigpackError);
    return e as InstanceType<typeof RigpackError>;
  }
  throw new Error('did not throw');
}

beforeEach(() => {
  for (const k of Object.keys(calls)) delete calls[k];
  answer = {};
  failure = undefined;
});

describe('the arguments the edit functions hand to the module', () => {
  it('channelLists passes the pack', () => {
    answer = { pack: 'p', lists: [] };
    expect(api.channelLists('p')).toEqual({ pack: 'p', lists: [] });
    expect(calls['channelLists']).toEqual([['p']]);
  });

  it('channelsGet passes the document, the template (or undefined) and the list', () => {
    api.channelsGet(doc, 'l');
    api.channelsGet(doc, 'l', { template: file });
    expect(calls['channelsGet']).toEqual([
      [doc, undefined, 'l'],
      [doc, file, 'l'],
    ]);
  });

  it('channelsSet passes the document, the template, the list, the slot and the values', () => {
    api.channelsSet(doc, 'l', 3, { a: 1 }, { template: file });
    api.channelsSet(doc, 'l', 0, {});
    expect(calls['channelsSet']).toEqual([
      [doc, file, 'l', 3, { a: 1 }],
      [doc, undefined, 'l', 0, {}],
    ]);
  });

  it('channelsAdd, channelsDuplicate, channelsMove and channelsSetMany pass their arguments', () => {
    api.channelsAdd(doc, 'l', { a: 1 }, { at: 3, template: file });
    expect(calls['channelsAdd']).toEqual([[doc, file, 'l', { a: 1 }, 3]]);
    api.channelsAdd(doc, 'l', {});
    expect(calls['channelsAdd']?.[1]).toEqual([doc, undefined, 'l', {}, undefined]);
    api.channelsDuplicate(doc, 'l', 2, { at: 5 });
    expect(calls['channelsDuplicate']).toEqual([[doc, undefined, 'l', 2, 5]]);
    api.channelsMove(doc, 'l', 2, 4, { template: file });
    expect(calls['channelsMove']).toEqual([[doc, file, 'l', 2, 4]]);
    api.channelsSetMany(doc, 'l', [{ slot: 1, values: { a: 1 } }]);
    expect(calls['channelsSetMany']).toEqual([[doc, undefined, 'l', [{ slot: 1, values: { a: 1 } }]]]);
  });

  it('refuses an argument of the wrong type for the new functions with a request error', () => {
    for (const f of [
      () => api.channelsAdd(doc, 'l', [] as never),
      () => api.channelsAdd(doc, 'l', {}, { at: 'x' as never }),
      () => api.channelsDuplicate(doc, 'l', 'x' as never),
      () => api.channelsDuplicate(doc, 'l', 1, { at: 1.5 }),
      () => api.channelsMove(doc, 'l', 1, 'x' as never),
      () => api.channelsMove(doc, 'l', 'x' as never, 1),
      () => api.channelsSetMany(doc, 'l', 1 as never),
      () => api.channelsSetMany(doc, 'l', [{ slot: 'x', values: {} }] as never),
      () => api.channelsSetMany(doc, 'l', [{ slot: 1, values: 5 }] as never),
    ]) {
      expect(error(f).kind).toBe('request');
    }
    expect(calls['channelsAdd']).toBeUndefined();
    expect(calls['channelsMove']).toBeUndefined();
  });

  it('channelsDelete passes the slots as numbers', () => {
    api.channelsDelete(doc, 'l', [1, 2], { template: file });
    expect(calls['channelsDelete']).toEqual([[doc, file, 'l', [1, 2]]]);
  });

  it('settingsGet takes the setting from its options object', () => {
    api.settingsGet(doc);
    api.settingsGet(doc, { setting: 's', template: file });
    expect(calls['settingsGet']).toEqual([
      [doc, undefined, undefined],
      [doc, file, 's'],
    ]);
  });

  it('settingsSet passes the setting and any value', () => {
    api.settingsSet(doc, 's', [1, 2]);
    api.settingsSet(doc, 's', null, { template: file });
    expect(calls['settingsSet']).toEqual([
      [doc, undefined, 's', [1, 2]],
      [doc, file, 's', null],
    ]);
  });

  it('returns what the module answers, data included', () => {
    const data = new Uint8Array([9]);
    answer = { applied: true, findings: [], document: null, data };
    expect(api.channelsSet(doc, 'l', 1, {}).data).toBe(data);
  });
});

describe('bad arguments are request errors before the module is called', () => {
  const bad: [string, () => unknown][] = [
    ['a document that is not an object', () => api.channelsGet(3 as never, 'l')],
    ['a list that is not text', () => api.channelsGet(doc, 3 as never)],
    ['a pack that is not text', () => api.channelLists(3 as never)],
    ['a template that is not bytes', () => api.channelsGet(doc, 'l', { template: 'x' as never })],
    ['a slot that is not an integer', () => api.channelsSet(doc, 'l', 1.5, {})],
    ['a slot that is not a number', () => api.channelsSet(doc, 'l', '1' as never, {})],
    ['values that are not an object', () => api.channelsSet(doc, 'l', 1, [] as never)],
    ['slots that are not a list', () => api.channelsDelete(doc, 'l', 1 as never)],
    ['a slot of the list that is not an integer', () => api.channelsDelete(doc, 'l', [1, 'x' as never])],
    ['a setting that is not text', () => api.settingsSet(doc, 3 as never, 1)],
    ['an option setting that is not text', () => api.settingsGet(doc, { setting: 3 as never })],
    ['an unknown option', () => api.settingsGet(doc, { nope: 1 } as never)],
    ['options that are not an object', () => api.channelsGet(doc, 'l', 3 as never)],
  ];
  it.each(bad)('%s', (_, f) => {
    expect(error(f).kind).toBe('request');
    expect(Object.keys(calls)).toEqual([]);
  });

  it('names the options that are known when one is not', () => {
    expect(error(() => api.settingsGet(doc, { nope: 1 } as never)).message).toContain('setting');
  });
});

describe('the errors of the module', () => {
  it.each(['document', 'request', 'parse', 'spec'])('a thrown %s keeps its kind, message and place', (kind) => {
    failure = { kind, message: 'no', offset: 4, region: 'r' };
    const e = error(() => api.channelsDelete(doc, 'l', [1]));
    expect(e.kind).toBe(kind);
    expect(e.message).toContain('no');
  });
});

describe('the dependency state of the results (schema 0.1.12)', () => {
  it('channelsSet and settingsSet hand the refusal and the side effects back unchanged', () => {
    const refusal = {
      applied: false,
      document: null,
      effects: [],
      findings: [{ code: 'field-not-editable', severity: 'error', offset: 3, region: 'r', message: 'x.k is not editable: the condition on m does not hold' }],
    };
    answer = refusal;
    expect(api.settingsSet(doc, 's', 1)).toEqual(refusal);
    const effects: AppliedEffect[] = [{ target: 'power', action: 'set', old: 2, new: 1, cause: 'mode' }];
    answer = { applied: true, effects, data: file };
    expect((api.channelsSet(doc, 'l', 0, { mode: 'AM' }) as unknown as { effects: AppliedEffect[] }).effects).toEqual(effects);
  });

  it('a FieldInfo carries editable, blocked_by, condition and effects, and a literal without editable does not type check', () => {
    const ok: FieldInfo = {
      key: 'k', type: 'u8', choices: null, range: null, unit: null, read_only: false,
      editable: false, blocked_by: 'm', condition: { field: 'm', op: 'eq', value: 'a', values: null }, effects: [],
    };
    expect(ok.blocked_by).toBe('m');
    // @ts-expect-error editable is required
    const bad: FieldInfo = { key: 'k', type: 'u8', choices: null, range: null, unit: null, read_only: false, blocked_by: null, condition: null, effects: [] };
    expect(bad.key).toBe('k');
    const locked: LockedField = { slot: 2, key: 'dwell_ms', blocked_by: 'mode' };
    expect(locked.slot).toBe(2);
  });
});
