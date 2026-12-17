import { describe, expect, it } from 'vitest';
import {
  isEligible,
  isMember,
  matches,
  choosable,
  membersOf,
  nameNotes,
  pointAt,
  pointedText,
  referenceEffect,
  resolveRefs,
  semanticsOf,
  sessionRefs,
  shapeOf,
  storedOf,
  swapped,
  targetText,
  withMember,
  withoutMember,
  writtenValue,
} from '../../src/logic/refs.js';
import { DATA, LISTS, got, info, meta, ref, resolve } from './refs-support.js';

const first = <T>(a: readonly T[]): T => a[0] as T;

describe('shape and semantics', () => {
  it('tells a collection from a single reference by the data of the core', () => {
    const r = [ref('aa')];
    expect(shapeOf({ key: 'm', type: 'u8' }, [1])).toBeNull();
    expect(shapeOf({ key: 'm', type: 'u8', references: r }, 1)).toBe('single');
    expect(shapeOf({ key: 'm', type: 'u8', references: r }, [1])).toBe('collection');
    expect(shapeOf({ key: 'm', type: 'bitmap', references: r })).toBe('collection');
    expect(shapeOf({ key: 'm', type: 'u8', references: r, limits: { capacity: 2 } })).toBe('collection');
  });

  it('names a limit that the core does not give as not declared', () => {
    expect(semanticsOf({ key: 'm', type: 'bitmap' }, resolve(ref('aa')), 1)).toEqual([
      '1 member, capacity not declared, minimum not declared.',
      'The order is not stored.',
      'Members come from aa (addressed by position).',
    ]);
    const ordered = semanticsOf({ key: 'm', type: 'u8', limits: { capacity: 6, minimum: 1 } }, resolve(ref('aa'), ref('bb')), 2);
    expect(ordered[0]).toBe('2 members, capacity 6, minimum 1.');
    expect(ordered[1]).toBe('The order is stored. The dictionary does not declare its effect.');
    expect(ordered[2]).toBe('Members come from aa (addressed by position), bb (addressed by id).');
  });
});

describe('targets and names', () => {
  it('takes the declared name column over an earlier text column, else the first text column', () => {
    const columns = [info('note', 'ascii'), info('title', 'ascii')];
    const data = got('cc', [{ note: 'n', title: 't' }], columns);
    const lists = [meta('cc')];
    const named = first(resolveRefs([ref('cc', { name_key: 'title' })], lists, () => data));
    expect(named.targets[0]?.name).toBe('t');
    const plain = first(resolveRefs([ref('cc')], lists, () => data));
    expect(plain.targets[0]?.name).toBe('n');
    expect(nameNotes([plain])).toEqual(['Names come from the column note of cc.']);
  });

  it('never takes a redacted column as a name and shows addresses without a text column', () => {
    const data = got('cc', [{ code: { redacted: true }, level: 3 }], [info('code', 'ascii'), info('level', 'u8')]);
    for (const reference of [ref('cc'), ref('cc', { name_key: 'code' })]) {
      const r = first(resolveRefs([reference], [meta('cc')], () => data));
      expect(r.targets[0]?.name).toBeNull();
      expect(targetText(r, first(r.targets))).toBe('cc position 0');
      expect(nameNotes([r])).toEqual(['cc: entries are shown by their address.']);
    }
  });

  it('keeps equal names apart by the address, and shows an empty name as the address', () => {
    const r = first(resolve(ref('aa')));
    expect(r.targets.map((t) => targetText(r, t))).toEqual(['0: One', '1: Two', 'aa position 2', '3: Two']);
    expect(matches(r, r.targets[1]!, ' two ')).toBe(true);
    expect(matches(r, r.targets[1]!, '1:')).toBe(true);
    expect(matches(r, r.targets[1]!, 'one')).toBe(false);
    expect(first(resolveRefs([ref('zz')], LISTS, () => null)).targets).toEqual([]);
  });

  it('writes the address plus the base, for lists addressed by slot, position and id', () => {
    for (const address of ['slot', 'position', 'id'] as const) {
      for (const base of [0, 1]) {
        const data = got('cc', [address === 'position' ? { name: 'a' } : { [address]: 4, name: 'a' }]);
        const r = first(resolveRefs([ref('cc', { base })], [meta('cc', address)], () => data));
        const target = first(r.targets);
        const want = (address === 'position' ? 0 : 4) + base;
        expect(writtenValue(r, target)).toBe(want);
        expect(pointAt(r, want, want)).toMatchObject({ kind: 'target', target });
      }
    }
  });

  it('shows none, keep, missing and unknown values', () => {
    const r = first(resolve(ref('aa', { none: [255, 254], keep: [200] })));
    expect(pointedText(pointAt(r, 254, 254))).toBe('none');
    expect(pointedText(pointAt(r, 200, 200))).toBe('special value 200');
    expect(pointedText(pointAt(r, 9, 9))).toBe('9 (the entry does not exist)');
    expect(pointedText(pointAt(null, 9, { kind: 9 }))).toBe('{"kind":9}');
    expect(pointedText(pointAt(null, null, 'x'))).toBe('x');
    expect(writtenValue(r, null)).toBe(255);
  });

  it('reads and writes the {index, name} form of a reference with a name key', () => {
    const r = first(resolve(ref('aa', { name_key: 'name', none: [255] })));
    expect(storedOf({ index: 1, name: 'Two' })).toBe(1);
    expect(storedOf('a')).toBeNull();
    expect(writtenValue(r, r.targets[1]!)).toEqual({ index: 1, name: 'Two' });
    expect(writtenValue(r, null)).toEqual({ index: 255, name: null });
  });

  it('follows the four eligibility operators', () => {
    const cases: [object, boolean[]][] = [
      [{ op: 'eq', value: 'x' }, [true, false]],
      [{ op: 'ne', value: 'x' }, [false, true]],
      [{ op: 'in', values: ['y'] }, [false, true]],
      [{ op: 'not_in', values: ['y'] }, [true, false]],
    ];
    for (const [condition, want] of cases) {
      const r = first(resolve(ref('bb', { eligible: [{ field: 'mode', ...condition } as never] })));
      expect(r.targets.map((t) => isEligible(r, t))).toEqual(want);
    }
  });
});

describe('collections', () => {
  const tagged = resolve(
    ref('aa', { target_key: 'target', tag: { key: 'kind', value: 0 } }),
    ref('bb', { target_key: 'target', tag: { key: 'kind', value: 1 } }),
  );

  it('adds with the tag of the list, keeps unknown tags and repeats', () => {
    const field = { key: 'crew', type: 'record' };
    const value = [{ kind: 9, target: 1 }, { kind: 0, target: 1 }, { kind: 0, target: 1 }];
    const members = membersOf(tagged, value);
    expect(members.map((m) => pointedText(m.pointed))).toEqual(['{"kind":9,"target":1}', '1: Two', '1: Two']);
    const next = withMember(field, value, tagged[1]!, tagged[1]!.targets[0]!);
    expect(next).toEqual([...value, { kind: 1, target: 5 }]);
    expect(isMember(members, tagged[0]!, tagged[0]!.targets[1]!)).toBe(true);
    expect(isMember(members, tagged[0]!, tagged[0]!.targets[0]!)).toBe(false);
  });

  it('appends to a stored order, sorts a bitmap, removes one element and swaps neighbours', () => {
    const r = first(resolve(ref('aa')));
    expect(withMember({ key: 'm', type: 'u8' }, [3, 1], r, r.targets[0]!)).toEqual([3, 1, 0]);
    expect(withMember({ key: 'm', type: 'bitmap' }, [3, 1], r, r.targets[0]!)).toEqual([0, 1, 3]);
    expect(withoutMember([3, 1, 3], 2)).toEqual([3, 1]);
    expect(swapped([1, 2, 3], 0, 1)).toEqual([2, 1, 3]);
    expect(swapped([1], 0, 1)).toEqual([1]);
    expect(membersOf([r], undefined)).toEqual([]);
  });

  it('reads one tag for a whole list from the holder and offers only its list where the tag stays', () => {
    const beside = resolve(ref('aa', { tag: { key: 'kind', value: 1 } }), ref('bb', { tag: { key: 'kind', value: 2 } }));
    expect(membersOf(beside, [5, 7], { kind: 2 }).map((m) => pointedText(m.pointed))).toEqual(['5: Five', '7: Seven']);
    expect(membersOf(beside, [5], { kind: 9 }).map((m) => pointedText(m.pointed))).toEqual(['5']);
    expect(choosable(beside, { kind: 2 }, true).map((r) => r.ref.list)).toEqual(['bb']);
    expect(choosable(beside, { kind: 9 }, true)).toEqual([]);
    expect(choosable(beside, { kind: 9 }, false)).toHaveLength(2);
  });

  it('reads the references of a session', () => {
    const session = { lists: () => LISTS, channels: (l: string) => (DATA[l] ? { ok: true as const, value: DATA[l] } : { ok: false as const }) };
    expect(sessionRefs(session, [ref('aa')])[0]?.targets).toHaveLength(4);
    expect(sessionRefs(session, undefined)).toEqual([]);
  });
});

describe('the effect of a delete', () => {
  const after = got('aa', [{ name: 'Two' }, { name: '' }, { name: 'Two' }]);
  const was = resolve(ref('aa', { none: [255] }));
  const now = resolveRefs([ref('aa', { none: [255] })], LISTS, () => after);
  const effect = (value: unknown, then: unknown, type = 'u8') =>
    referenceEffect('here', { key: 'm', type, references: [ref('aa')] }, { resolved: was, value, holder: {} }, { resolved: now, value: then, holder: {} }, 'aa', [0]);

  it('lists a dropped member and counts the renumbered ones', () => {
    expect(effect([0, 1, 3], [0, 2])).toEqual({ lines: ['here: 0: One → removed from the collection'], renumbered: 2, explained: true });
  });

  it('lists a fallback member, none and a new target', () => {
    expect(effect([0], [1]).lines).toEqual(['here: 0: One → removed from the collection, which then holds aa position 1']);
    expect(effect(0, 255).lines).toEqual(['here: 0: One → none']);
    expect(effect(0, 0).lines).toEqual(['here: 0: One → 0: Two']);
    expect(effect([0, 1], [255, 0], 'u8').lines).toEqual(['here: 0: One → none']);
  });

  it('counts a plain renumbering and leaves other differences to the plain list', () => {
    expect(effect(3, 2)).toEqual({ lines: [], renumbered: 1, explained: true });
    expect(effect(3, 0).explained).toBe(false);
  });
});
