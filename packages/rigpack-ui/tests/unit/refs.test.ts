import { describe, expect, it } from 'vitest';
import {
  isEmptyName,
  isEligible,
  namedCell,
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
import { DATA, LISTS, got, info, meta, ref, resolve, resolveSub } from './refs-support.js';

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

  it('reads the {index, name} form and writes the form that the document stores', () => {
    const r = first(resolve(ref('aa', { name_key: 'name', none: [255] })));
    expect(storedOf({ index: 1, name: 'Two' })).toBe(1);
    expect(storedOf('a')).toBeNull();
    // a stored {index, name} stays one; a bare number, an unknown or a differing value is written as a bare number
    expect(writtenValue(r, r.targets[1]!, { index: 0, name: 'One' })).toEqual({ index: 1, name: 'Two' });
    expect(writtenValue(r, null, { index: 0, name: 'One' })).toEqual({ index: 255, name: null });
    for (const current of [2, undefined, null]) {
      expect(writtenValue(r, r.targets[1]!, current)).toBe(1);
      expect(writtenValue(r, null, current)).toBe(255);
    }
  });

  it('does not let name_key alone choose the written form, also when a member is added', () => {
    const r = first(resolve(ref('aa', { name_key: 'name', substitute_key: 'name' })));
    expect(withMember({ key: 'm', type: 'u8' }, [3], r, r.targets[0]!)).toEqual([3, 0]);
    expect(withMember({ key: 'm', type: 'record' }, [], { ...r, ref: { ...r.ref, target_key: 'target' } }, r.targets[1]!)).toEqual([{ target: 1 }]);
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

describe('the substitute of an empty name', () => {
  const named = { name_key: 'name', substitute_key: 'freq' };
  const texts = (r: ReturnType<typeof resolveSub>[number]) => r.targets.map((t) => targetText(r, t));

  it('judges an empty name in one place: missing, empty or only whitespace', () => {
    expect([undefined, null, '', '  ', '\t\n', 3].map(isEmptyName)).toEqual([true, true, true, true, true, true]);
    expect(['a', ' a '].map(isEmptyName)).toEqual([false, false]);
  });

  it('shows a marked substitute for every kind of empty name, in the display format with the unit, and 0 as a value', () => {
    const r = first(resolveSub(ref('ss', named)));
    expect(texts(r)).toEqual([
      '0: Alpha',
      '1: 433.000 MHz (substitute)',
      '2: 0.000 MHz (substitute)',
      '3: 1.000 MHz (substitute)',
      '4: 0.007 MHz (substitute)',
    ]);
    expect(r.targets[1]!.name).toBeNull();
    expect(nameNotes([r])).toEqual(['Names come from the column name of ss. An empty name shows the column freq, marked as a substitute.']);
  });

  it('shows the document unit only for a number without a display format', () => {
    const shown = (over: Parameters<typeof info>[2]) => {
      const data = got('cc', [{ name: '', freq: 433500 }], [info('name', 'ascii'), info('freq', 'u32', { unit: 'kHz', ...over })]);
      const r = first(resolveRefs([ref('cc', named)], [meta('cc')], () => data));
      return targetText(r, r.targets[0]!);
    };
    const display_format = { divisor: 1000, decimals: 3 };
    expect(shown({ display_format })).toBe('0: 433.500 (substitute)');
    expect(shown({ display_format, display_unit: 'MHz' })).toBe('0: 433.500 MHz (substitute)');
    expect(shown({})).toBe('0: 433500 kHz (substitute)');
  });

  it('shows text as a substitute, and looks as today when the substitute is empty, missing or not declared', () => {
    const text = first(resolveSub(ref('ss', { name_key: 'name', substitute_key: 'code' })));
    expect(texts(text)).toEqual(['0: Alpha', '1: b2 (substitute)', 'ss position 2', 'ss position 3', '4: c3 (substitute)']);
    const none = first(resolveSub(ref('ss', { name_key: 'name' })));
    expect(texts(none)).toEqual(['0: Alpha', 'ss position 1', 'ss position 2', 'ss position 3', 'ss position 4']);
    expect(nameNotes([none])).toEqual(['Names come from the column name of ss.']);
    const absent = first(resolveSub(ref('ss', { name_key: 'name', substitute_key: 'nope' })));
    expect(texts(absent)).toEqual(texts(none));
  });

  it('searches the substitute text and the address, and never shows a substitute without a name_key', () => {
    const r = first(resolveSub(ref('ss', named)));
    expect(matches(r, r.targets[1]!, '433')).toBe(true);
    expect(matches(r, r.targets[1]!, 'SUBSTITUTE')).toBe(true);
    expect(matches(r, r.targets[1]!, '1:')).toBe(true);
    expect(matches(r, r.targets[1]!, 'alpha')).toBe(false);
    const plain = first(resolveSub(ref('ss', { substitute_key: 'freq' })));
    expect(plain.targets.every((t) => t.substitute === null)).toBe(true);
    expect(plain.substituteLabel).toBeNull();
  });

  it('never takes a redacted column as a substitute', () => {
    const data = got('cc', [{ name: '', secret: { redacted: true } }], [info('name', 'ascii'), info('secret', 'ascii')]);
    const r = first(resolveRefs([ref('cc', { name_key: 'name', substitute_key: 'secret' })], [meta('cc')], () => data));
    expect(r.targets[0]!.substitute).toBeNull();
    expect(targetText(r, r.targets[0]!)).toBe('cc position 0');
  });

  it('puts the marked substitute into the cell, with the stored number in place of the address', () => {
    const r = resolveSub(ref('ss', { ...named, base: 1 }));
    const field = { key: 'link', type: 'u8', references: [r[0]!.ref] };
    expect(namedCell(field, r, { link: 2 })).toBe('2: 433.000 MHz (substitute)');
    expect(namedCell(field, r, { link: 1 })).toBe('1: Alpha');
    expect(namedCell(field, r, { link: 6 })).toBeNull();
    const collection = { ...field, limits: { capacity: 4 } };
    expect(namedCell(collection, r, { link: [1, 2, 9] })).toBe('1: Alpha, 2: 433.000 MHz (substitute), 9');
  });
});
