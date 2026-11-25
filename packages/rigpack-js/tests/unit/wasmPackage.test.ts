// The generated glue (scripts/build-wasm.mjs): it exposes the eleven functions and wasm-bindgen's init plumbing, nothing
// else: no class, no machine, no transport. Data-free: it reads the glue. It fails, it does not skip, when the package is
// not built (`pnpm build` first).
import { existsSync, readFileSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { describe, expect, it } from 'vitest';
import { functionsWith } from '../support/contract.js';

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '../..');
const dts = path.join(root, 'wasm-pkg', 'rigpack_wasm.d.ts');

describe('wasm-pkg/', () => {
  it('is built', () => {
    for (const f of ['rigpack_wasm.js', 'rigpack_wasm.d.ts', 'rigpack_wasm_bg.wasm', 'rigpack_wasm_bg.wasm.d.ts']) {
      expect(existsSync(path.join(root, 'wasm-pkg', f)), `wasm-pkg/${f} (run pnpm build)`).toBe(true);
    }
    expect(existsSync(path.join(root, 'wasm-pkg', '.gitignore'))).toBe(false);
  });

  it('exports the eleven functions and the init plumbing only, and declares no class', () => {
    const text = readFileSync(dts, 'utf-8');
    const functions = [...text.matchAll(/^export function (\w+)/gm)].map((m) => m[1]).sort();
    expect(functions).toEqual([...functionsWith('available'), 'initSync'].sort());
    expect(text).toMatch(/^export default function __wbg_init/m);
    expect(text).not.toMatch(/\bclass\b/);
  });
});
