// Integration tier: the port cases of the corpus (`<pack>/ports/<case>.json`, ADR 0031 step 2) through the built package:
// the same calls and expected results or error kinds that the Rust runner replays through the link module.
import { describe, expect, it } from 'vitest';
import * as rigpack from 'rigpack-js';
import { RigpackError } from 'rigpack-js';
import { PACKS, portCases, portCasesInDirectory, readJson } from '../support/conformance.js';

const CASES = portCases();

interface Case {
  kit: string[];
  call: { fn: string; args: unknown[] };
  expect: { kind: 'result'; result: unknown } | { kind: 'error'; error: string };
  covers: string[];
}

function run(c: Case): unknown {
  const [arg] = c.call.args;
  switch (c.call.fn) {
    case 'classify_ports':
      return rigpack.classifyPorts(arg as never);
    case 'link_settings':
      return rigpack.linkSettings(arg as string);
    default:
      throw new Error(`unknown function ${c.call.fn}`);
  }
}

describe('port cases', () => {
  it('are the cases of the directories, in both packs, and cover both functions', () => {
    expect(CASES).toEqual(portCasesInDirectory());
    const all = CASES.map((c) => readJson<Case>(c.pack, 'ports', `${c.name}.json`));
    for (const pack of Object.keys(PACKS)) expect(CASES.some((c) => c.pack === pack), pack).toBe(true);
    for (const fn of ['classify_ports', 'link_settings']) expect(all.some((c) => c.call.fn === fn), fn).toBe(true);
    const covers = new Set(all.flatMap((c) => c.covers));
    for (const tag of ['class-programming', 'class-excluded', 'offered', 'first-pack-wins', 'unclassified', 'request-error', 'link-settings', 'unsupported', 'unknown-pack']) {
      expect(covers.has(tag), tag).toBe(true);
    }
  });

  it.each(CASES.map((c) => [`${c.pack}/${c.name}`, c] as const))('%s gives the recorded outcome', (_, c) => {
    const spec = readJson<Case>(c.pack, 'ports', `${c.name}.json`);
    expect(spec.kit.every((id) => id in PACKS)).toBe(true);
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
