// The manifests of the package and of the workspace root, pinned: private, one export, no runtime dependency, no peer,
// no keywords, and exactly the eight pinned dev tools. Data-free.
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

  it('has no runtime dependency, no peer dependency and no keywords', () => {
    for (const key of ['dependencies', 'peerDependencies', 'optionalDependencies', 'keywords']) {
      expect(pkg[key], key).toBeUndefined();
    }
  });

  it('pins exactly the eight dev tools, each to an exact version', () => {
    const dev = pkg.devDependencies as Record<string, string>;
    expect(Object.keys(dev).sort()).toEqual([
      '@eslint/js',
      '@types/node',
      '@vitest/coverage-v8',
      'eslint',
      'json-schema-to-typescript',
      'typescript',
      'typescript-eslint',
      'vitest',
    ]);
    for (const [name, version] of Object.entries(dev)) {
      expect(version, name).toMatch(/^\d+\.\d+\.\d+$/);
    }
  });

  it('requires Node 26 or newer', () => {
    expect((pkg.engines as Record<string, string>).node).toBe('>=26.0.0');
  });
});

describe('workspace root package.json', () => {
  it('is private, names the pinned pnpm and holds only vite, the peer vitest requires', () => {
    expect(root.private).toBe(true);
    expect(root.packageManager).toMatch(/^pnpm@\d+\.\d+\.\d+$/);
    expect((root.engines as Record<string, string>).node).toBe('>=26.0.0');
    expect(Object.keys(root.devDependencies as object)).toEqual(['vite']);
    expect(root.dependencies).toBeUndefined();
  });
});
