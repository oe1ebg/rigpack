import { readFileSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { describe, expect, it } from 'vitest';
import * as rigpack from '../../src/index.js';
import { FUNCTION_OPTIONS } from '../../src/generated/contract.js';
import { camel, contract, functionsWith, jsName } from '../support/contract.js';

const src = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '../../src');
const read = (file: string): string => readFileSync(path.join(src, file), 'utf-8');

/** The functions of the package: exported functions that are not classes. */
function exportedFunctions(): string[] {
  return Object.entries(rigpack)
    .filter(([, v]) => typeof v === 'function' && !/^class\s/.test(Function.prototype.toString.call(v)))
    .map(([n]) => n)
    .sort();
}

// the radio functions of ADR 0028 step 2 (identify, read and the transport factories); they are not in the dictionary
const RADIO_FUNCTIONS = ['identify', 'nodeSerial', 'radios', 'read', 'requestPort', 'requestUsbDevice', 'webSerial', 'webUsb', 'write'];

describe('the functions of the package and the dictionary', () => {
  it('are the available functions, in camelCase, and the radio functions, and nothing else', () => {
    expect(exportedFunctions()).toEqual([...functionsWith('available'), ...RADIO_FUNCTIONS].sort());
    expect(exportedFunctions()).toHaveLength(11 + RADIO_FUNCTIONS.length);
  });

  it('include no planned function and no machine member', () => {
    const names = new Set(Object.keys(rigpack));
    for (const planned of functionsWith('planned')) expect(names.has(planned), planned).toBe(false);
    for (const m of ['start', 'feed', 'tick', 'disconnected', ...contract.machines.members.map((x) => x.name)]) {
      expect(names.has(m), m).toBe(false);
    }
  });

  it('name export exportDocument', () => {
    expect(jsName('export')).toBe('exportDocument');
    expect(typeof rigpack.exportDocument).toBe('function');
  });
});

describe('the option-name table', () => {
  it('holds exactly the available functions with optional arguments, with the dictionary names in camelCase', () => {
    const want: Record<string, string[]> = {};
    for (const [name, f] of Object.entries(contract.functions)) {
      if (f.status !== 'available') continue;
      const optional = f.args.filter((a) => a.optional === true).map((a) => camel(a.name));
      if (optional.length > 0) want[jsName(name)] = optional;
    }
    expect(Object.keys(want).length).toBeGreaterThan(0);
    expect(FUNCTION_OPTIONS).toEqual(want);
  });
});

describe('the types are generated', () => {
  it('src/types.ts declares nothing', () => {
    const text = read('types.ts');
    expect(/^\s*(export\s+)?(interface|class|enum)\s/m.test(text)).toBe(false);
    expect(/^\s*(export\s+)?type\s+\w+\s*=/m.test(text)).toBe(false);
  });

  it('src/api.ts declares only the options that the dictionary does not list (ADR 0024)', () => {
    const text = read('api.ts');
    const declared = [...text.matchAll(/^export (?:interface|type) (\w+)/gm)].map((m) => m[1]);
    expect(declared.sort()).toEqual(['BuildOptions', 'ConvertOptions']);
    const shapeKeys = new Set(Object.keys(contract.functions));
    for (const key of ['template', 'to', 'model', 'params', 'force']) expect(shapeKeys.has(key), key).toBe(false);
  });
});
