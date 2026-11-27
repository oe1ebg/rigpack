// Integration tier: the lookup cases of the corpus (`<pack>/lookup/<case>.json`, ADR 0031) through the built package: the
// same calls and expected results or error kinds that the Rust runner replays through the lookup module.
import { describe, expect, it } from 'vitest';
import * as rigpack from 'rigpack-js';
import { RigpackError } from 'rigpack-js';
import { PACKS, lookupCases, lookupCasesInDirectory, readJson } from '../support/conformance.js';

const CASES = lookupCases();

interface Case {
  pack: string;
  call: { fn: string; args: string[]; options: { limit?: number; pack?: string } };
  expect: { kind: 'result'; result: Record<string, unknown> } | { kind: 'error'; error: string };
  covers: string[];
}

function run(c: Case): unknown {
  const [a = '', b = ''] = c.call.args;
  const o = c.call.options;
  switch (c.call.fn) {
    case 'dict_lookup':
      return rigpack.dictLookup(a, o);
    case 'dict_search':
      return rigpack.dictSearch(a, o);
    case 'spec_version': {
      const v = rigpack.specVersion();
      // the list of packs is reduced to the pack of the case
      return { ...v, packs: v.packs.filter((p) => p.id === c.pack) };
    }
    case 'command_describe':
      return rigpack.commandDescribe(a, b);
    default:
      throw new Error(`unknown function ${c.call.fn}`);
  }
}

describe('lookup cases', () => {
  it('are the cases of the directories, in both packs, and cover every function and every kind of frame', () => {
    expect(CASES).toEqual(lookupCasesInDirectory());
    const all = CASES.map((c) => readJson<Case>(c.pack, 'lookup', `${c.name}.json`));
    for (const pack of Object.keys(PACKS)) expect(CASES.some((c) => c.pack === pack), pack).toBe(true);
    for (const fn of ['dict_lookup', 'dict_search', 'spec_version', 'command_describe']) {
      expect(all.some((c) => c.call.fn === fn), fn).toBe(true);
    }
    const covers = new Set(all.flatMap((c) => c.covers));
    for (const tag of ['lookup-hit', 'lookup-miss', 'search-words', 'limit-clamp', 'pack-filter', 'unknown-pack', 'spec-version', 'describe-key', 'unknown-key']) {
      expect(covers.has(tag), tag).toBe(true);
    }
  });

  it.each(CASES.map((c) => [`${c.pack}/${c.name}`, c] as const))('%s gives the recorded outcome', (_, c) => {
    const spec = readJson<Case>(c.pack, 'lookup', `${c.name}.json`);
    if (spec.expect.kind === 'error') {
      let thrown: unknown;
      try {
        run(spec);
      } catch (e) {
        thrown = e;
      }
      expect(thrown).toBeInstanceOf(RigpackError);
      expect((thrown as RigpackError).kind).toBe(spec.expect.error);
    } else {
      expect(run(spec)).toEqual(spec.expect.result);
    }
  });
});
