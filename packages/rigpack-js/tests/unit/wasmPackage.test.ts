// The generated glue (scripts/build-wasm.mjs): the eleven file functions, the radio functions of the session core (ADR 0028),
// wasm-bindgen's init plumbing and the class Session, nothing else: no fake, no live set, no function that takes bytes to
// send (the write takes an image). Data-free: it reads the glue. It fails, it does not skip, when the package is not built
// (`pnpm build` first).
import { existsSync, readFileSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { describe, expect, it } from 'vitest';
import { functionsWith } from '../support/contract.js';

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '../..');
const dts = path.join(root, 'wasm-pkg', 'rigpack_wasm.d.ts');

// a parameter or an object-type member named pack, spec, rule or allowlist (optional ones included)
const FORBIDDEN_NAME = /[(,{;]\s*(pack|spec|rule|allowlist)\w*\??\s*:/i;

describe('wasm-pkg/', () => {
  it('is built', () => {
    for (const f of ['rigpack_wasm.js', 'rigpack_wasm.d.ts', 'rigpack_wasm_bg.wasm', 'rigpack_wasm_bg.wasm.d.ts']) {
      expect(existsSync(path.join(root, 'wasm-pkg', f)), `wasm-pkg/${f} (run pnpm build)`).toBe(true);
    }
    expect(existsSync(path.join(root, 'wasm-pkg', '.gitignore'))).toBe(false);
  });

  // the full export list of the normal build's declaration: an explicit list, so a new export is a decision
  const EXPECTED_FUNCTIONS = [
    ...functionsWith('available'),
    'defaultBackupDir',
    'identify',
    'initSync',
    'radios',
    'read',
    'write',
  ].sort();

  it('exports exactly the expected functions, the init plumbing and the class Session', () => {
    const text = readFileSync(dts, 'utf-8');
    const functions = [...text.matchAll(/^export function (\w+)/gm)].map((m) => m[1]).sort();
    expect(functions).toEqual(EXPECTED_FUNCTIONS);
    expect(text).toMatch(/^export default function __wbg_init/m);
    expect([...text.matchAll(/^export class (\w+)/gm)].map((m) => m[1])).toEqual(['Session']);
    expect(text).not.toMatch(/\bFakeRadio\b/);
  });

  it('gives Session only start, step and free', () => {
    const text = readFileSync(dts, 'utf-8');
    const body = /export class Session \{([\s\S]*?)^\}/m.exec(text)?.[1] ?? '';
    const methods = [...body.matchAll(/^ {2,4}(?:\[(Symbol\.dispose)\]|(\w+))\(/gm)].map((m) => m[1] ?? m[2]);
    expect(methods.filter((m) => m !== 'Symbol.dispose').sort()).toEqual(['free', 'start', 'step']);
    expect(body).not.toMatch(/^\s*constructor/m);
  });

  it('exports one write session over an image, and no function that sets live values, searches a rate, takes a pack, a spec or a rule', () => {
    const text = readFileSync(dts, 'utf-8');
    // the one write: the image is the core's input file, the options are {live, backupDir, allBlocks}; no bytes to send
    expect(text).toMatch(/^export function write\(radio: string, image: Uint8Array, options: any\): Session;$/m);
    // (the declaration of the write with its doc comment is taken out; nothing else may name a write or a live function)
    // (the raw wasm export `readonly write:` of the InitOutput interface is the same function)
    const rest = text
      .replace(/(\/\*\*(?:(?!\*\/)[\s\S])*\*\/\s*)?^export function write\(.*$/m, '')
      .replace(/^\s*readonly write: .*$/m, '');
    expect(rest).not.toMatch(
      /\b(write|write_packets|live_get|live_set|search_rate|writePackets|liveGet|liveSet|searchRate)\b/,
    );
    expect(text).not.toMatch(FORBIDDEN_NAME);
  });

  it('is the normal module: the test module with the fakes is a separate folder', () => {
    expect(readFileSync(dts, 'utf-8')).not.toMatch(/FakeRadio/);
    const testDts = path.join(root, 'wasm-pkg-test', 'rigpack_wasm.d.ts');
    expect(existsSync(testDts), 'wasm-pkg-test/ (run pnpm build)').toBe(true);
    expect(readFileSync(testDts, 'utf-8')).toMatch(/export class FakeRadio/);
  });

  it('matches the forbidden parameter and member names, and nothing else', () => {
    expect('f(pack: string)').toMatch(FORBIDDEN_NAME);
    expect('f(x, pack?: string)').toMatch(FORBIDDEN_NAME);
    expect('f(o: { spec: any })').toMatch(FORBIDDEN_NAME);
    expect('f(o: {a: 1; rules?: x})').toMatch(FORBIDDEN_NAME);
    expect('readonly specVersion: () => [number, number, number];').not.toMatch(FORBIDDEN_NAME);
    expect('f(id: string)').not.toMatch(FORBIDDEN_NAME);
  });
});
