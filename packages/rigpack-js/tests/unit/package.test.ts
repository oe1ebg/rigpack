// The manifests of the package and of the workspace root, pinned: private, one export, no runtime dependency, no peer,
// no keywords, and exactly the nine pinned dev tools. Data-free.
import { readFileSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { describe, expect, it } from 'vitest';

const packageDir = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '../..');

function readJson(file: string): Record<string, unknown> {
  return JSON.parse(readFileSync(file, 'utf-8')) as Record<string, unknown>;
}

const pkg = readJson(path.join(packageDir, 'package.json'));
const root = readJson(path.join(packageDir, '..', '..', 'package.json'));

describe('package.json', () => {
  it('is a private ESM package with one export', () => {
    expect(pkg.name).toBe('rigpack-js');
    expect(pkg.private).toBe(true);
    expect(pkg.type).toBe('module');
    expect(Object.keys(pkg.exports as object)).toEqual(['.']);
  });

  it('has no runtime dependency and no keywords, and one optional peer: serialport', () => {
    for (const key of ['dependencies', 'optionalDependencies', 'keywords']) {
      expect(pkg[key], key).toBeUndefined();
    }
    expect(pkg.peerDependencies).toEqual({ serialport: '>=12' });
    expect(pkg.peerDependenciesMeta).toEqual({ serialport: { optional: true } });
  });

  it('keeps the test module with the fake radios out of the package files', () => {
    const files = pkg.files as string[];
    expect(files.filter((f) => f.includes('wasm-pkg-test'))).toEqual([]);
    expect(files.length).toBeGreaterThan(0);
  });

  it('lists in files the build output, the kit schema copy, the scripts of the two bins and the wasm-pkg entries (ADR 0036)', () => {
    expect(pkg.files).toEqual([
      'dist',
      'kit',
      'scripts/build-wasm.mjs',
      'scripts/build-wasm-args.mjs',
      'scripts/gen-types.mjs',
      'scripts/gen-types-config.mjs',
      'scripts/contract-ts.mjs',
      'scripts/types.config.json',
      'wasm-pkg/rigpack_wasm.js',
      'wasm-pkg/rigpack_wasm.d.ts',
      'wasm-pkg/rigpack_wasm_bg.wasm',
      'wasm-pkg/rigpack_wasm_bg.wasm.d.ts',
    ]);
  });

  it('has the two bins, each script starting with a node shebang', () => {
    expect(pkg.bin).toEqual({
      'rigpack-build-wasm': './scripts/build-wasm.mjs',
      'rigpack-gen-types': './scripts/gen-types.mjs',
    });
    for (const file of Object.values(pkg.bin as Record<string, string>)) {
      expect(readFileSync(path.join(packageDir, file), 'utf-8').startsWith('#!/usr/bin/env node\n'), file).toBe(true);
    }
  });

  it('builds runnable JS on install with a prepare script that runs no wasm-pack and no Rust build', () => {
    const scripts = pkg.scripts as Record<string, string>;
    const prepare = scripts.prepare ?? '';
    expect(prepare).toContain('copy-kit.mjs');
    expect(prepare).toContain('gen-types.mjs');
    expect(prepare).toContain('tsc -p tsconfig.build.json');
    expect(prepare).not.toMatch(/wasm-pack|cargo|build-wasm/);
    expect(scripts['gen:wasm']).toContain('--out-dir wasm-pkg --test-out-dir wasm-pkg-test');
  });

  it('ignores the kit schema copy in git', () => {
    const ignore = readFileSync(path.join(packageDir, '..', '..', '.gitignore'), 'utf-8');
    expect(ignore).toContain('packages/rigpack-js/kit/');
  });

  it('pins exactly the eleven dev tools (vite is the peer vitest requires), each to an exact version', () => {
    const dev = pkg.devDependencies as Record<string, string>;
    expect(dev).toEqual({
      '@eslint/js': '10.0.1',
      '@types/node': '26.6.11',
      '@vitest/browser-playwright': '5.1.2',
      '@vitest/coverage-v8': '5.1.2',
      eslint: '10.16.0',
      'json-schema-to-typescript': '16.0.0',
      playwright: '1.65.1',
      typescript: '6.0.3',
      'typescript-eslint': '8.74.0',
      vite: '8.4.0',
      vitest: '5.1.2',
    });
  });

  it('requires Node 26 or newer', () => {
    expect((pkg.engines as Record<string, string>).node).toBe('>=26.0.0');
  });
});

describe('workspace root package.json', () => {
  it('is private, names the pinned pnpm and holds no dependency of its own', () => {
    expect(root.private).toBe(true);
    expect(root.packageManager).toMatch(/^pnpm@\d+\.\d+\.\d+$/);
    expect((root.engines as Record<string, string>).node).toBe('>=26.0.0');
    expect(root.devDependencies).toBeUndefined();
    expect(root.dependencies).toBeUndefined();
  });
});
