import { readFileSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { describe, expect, it } from 'vitest';
import * as rigpack from '../../src/index.js';
import { FUNCTION_OPTIONS } from '../../src/generated/contract.js';
import { wasm } from '../../src/wasm.js';
import { availableFor, camel, contract, functionsWith, jsName } from '../support/contract.js';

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
  it('are the available functions of the js shell, in camelCase, and the radio functions, and nothing else', () => {
    expect(exportedFunctions()).toEqual([...availableFor('js'), ...RADIO_FUNCTIONS].sort());
    expect(exportedFunctions()).toHaveLength(23 + RADIO_FUNCTIONS.length);
  });

  it('are exported by the built wasm module too (every available function of the wasm shell)', () => {
    const module = wasm as unknown as Record<string, unknown>;
    for (const name of availableFor('wasm')) expect(typeof module[name], name).toBe('function');
  });

  it('name no shell that the contract does not know, and the edit functions only the wasm and js shells', () => {
    const known = new Set(['py', 'wasm', 'js', 'cli', 'mcp']);
    for (const f of Object.values(contract.functions)) for (const s of f.shells ?? []) expect(known.has(s), s).toBe(true);
    const edit = ['channel_lists', 'channels_get', 'channels_set', 'channels_delete', 'settings_get', 'settings_set'];
    for (const n of edit) expect(contract.functions[n]?.shells).toEqual(['wasm', 'js']);
    expect(functionsWith('available')).toHaveLength(23);
    expect(functionsWith('planned')).toEqual([]);
    expect(contract.functions['classify_ports']?.shells).toBeUndefined();
    expect(contract.functions['link_settings']?.shells).toBeUndefined();
  });

  it('include no planned function and no machine member', () => {
    const names = new Set(Object.keys(rigpack));
    for (const planned of functionsWith('planned')) expect(names.has(planned), planned).toBe(false);
    for (const m of ['start', 'step', 'feed', 'tick', 'disconnected', ...contract.machines.members.map((x) => x.name)]) {
      expect(names.has(m), m).toBe(false);
    }
  });

  it('list in `machines` exactly the methods of the exported session object (ADR 0028)', () => {
    const session = (wasm as unknown as { Session: { prototype: Record<string, unknown> } }).Session;
    const members = contract.machines.members.map((m) => m.name);
    expect(members).toEqual(['start', 'step']);
    for (const m of members) expect(typeof session.prototype[m], m).toBe('function');
    const methods = Object.getOwnPropertyNames(session.prototype).filter((n) => n !== 'constructor' && n !== 'free' && !n.startsWith('__') && typeof session.prototype[n] === 'function');
    expect(methods.sort()).toEqual([...members].sort());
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

  it('holds the setting option of settingsGet and the template option of the edit functions', () => {
    expect(FUNCTION_OPTIONS['settingsGet']).toContain('setting');
    for (const fn of ['channelsGet', 'channelsSet', 'channelsDelete', 'settingsGet', 'settingsSet']) {
      expect(FUNCTION_OPTIONS[fn], fn).toContain('template');
    }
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
