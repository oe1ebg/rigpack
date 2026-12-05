// Unit tier: the command line of rigpack-build-wasm (a pure function).
import path from 'node:path';
import { describe, expect, it } from 'vitest';
import { loadScript } from '../support/scripts.js';

interface Parsed {
  crate?: string;
  outDir?: string;
  testOutDir?: string;
  error?: string;
}
const { parseBuildArguments, USAGE } = await loadScript<{
  parseBuildArguments(argv: string[], cwd: string): Parsed;
  USAGE: string;
}>('build-wasm-args.mjs');

const cwd = path.resolve(path.sep, 'work', 'product');

describe('parseBuildArguments', () => {
  it('takes the crate alone and leaves both directories to the defaults', () => {
    expect(parseBuildArguments(['crate'], cwd)).toEqual({ crate: path.join(cwd, 'crate'), outDir: undefined, testOutDir: undefined });
  });

  it('resolves relative paths against the current directory and keeps absolute ones', () => {
    const abs = path.resolve(path.sep, 'elsewhere', 'out');
    const got = parseBuildArguments(['../crate', '--out-dir', 'pkg', '--test-out-dir', abs], cwd);
    expect(got).toEqual({ crate: path.resolve(cwd, '../crate'), outDir: path.join(cwd, 'pkg'), testOutDir: abs });
  });

  it('accepts the options before the crate', () => {
    expect(parseBuildArguments(['--out-dir', 'o', 'c'], cwd)).toMatchObject({ crate: path.join(cwd, 'c'), outDir: path.join(cwd, 'o') });
  });

  it('asks for the test module only with --test-out-dir', () => {
    expect(parseBuildArguments(['c', '--out-dir', 'o'], cwd).testOutDir).toBeUndefined();
    expect(parseBuildArguments(['c', '--test-out-dir', 't'], cwd).testOutDir).toBe(path.join(cwd, 't'));
  });

  it('refuses a missing crate', () => {
    expect(parseBuildArguments([], cwd).error).toMatch(/crate/);
    expect(parseBuildArguments(['--out-dir', 'o'], cwd).error).toMatch(/crate/);
  });

  it('refuses an option without a value', () => {
    expect(parseBuildArguments(['c', '--out-dir'], cwd).error).toMatch(/--out-dir/);
    expect(parseBuildArguments(['c', '--test-out-dir'], cwd).error).toMatch(/--test-out-dir/);
    expect(parseBuildArguments(['c', '--out-dir', '--test-out-dir', 't'], cwd).error).toMatch(/--out-dir/);
  });

  it('refuses an unknown option and a second crate', () => {
    expect(parseBuildArguments(['c', '--features'], cwd).error).toMatch(/unknown option/);
    expect(parseBuildArguments(['c', 'd'], cwd).error).toMatch(/unexpected/);
  });

  it('has a usage that names the bin and both options', () => {
    expect(USAGE).toContain('rigpack-build-wasm');
    expect(USAGE).toContain('--out-dir');
    expect(USAGE).toContain('--test-out-dir');
  });
});
