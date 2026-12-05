// Unit tier: the config of rigpack-gen-types and the resolution of schema ids (pure functions).
import path from 'node:path';
import { describe, expect, it } from 'vitest';
import { loadScript, packageDir } from '../support/scripts.js';

interface Config {
  schemaDir: string;
  outDir: string;
  schemaIdPrefix: string | undefined;
  schemas: Array<{ file: string; name: string; out: string }>;
  contract: { file: string; out: string } | undefined;
}
const { KIT_ID_PREFIX, kitSchemaDir, loadConfig, parseTypesArguments, resolveSchemaId } = await loadScript<{
  KIT_ID_PREFIX: string;
  kitSchemaDir(root: string): string;
  loadConfig(file: string, read?: (f: string) => string): Config;
  parseTypesArguments(argv: string[], cwd: string): { config?: string; error?: string };
  resolveSchemaId(id: string, config: Pick<Config, 'schemaDir' | 'schemaIdPrefix'>, kitDir: string): string | undefined;
}>('gen-types-config.mjs');

const base = path.resolve(path.sep, 'product', 'types');
const file = path.join(base, 'types.json');
const reader = (text: unknown) => (f: string) => {
  expect(f).toBe(file);
  return typeof text === 'string' ? text : JSON.stringify(text);
};

describe('loadConfig', () => {
  it('reads the default config of the package, with its paths relative to the file', () => {
    const config = loadConfig(path.join(packageDir, 'scripts', 'types.config.json'));
    expect(config.schemaIdPrefix).toBe(KIT_ID_PREFIX);
    expect(config.outDir).toBe(path.join(packageDir, 'src', 'generated'));
    expect(path.relative(packageDir, config.schemaDir)).toBe(path.join('..', '..', 'spec', 'schema'));
    expect(config.contract?.out).toBe('contract.ts');
    expect(config.schemas.length).toBeGreaterThan(0);
  });

  it('reads a product config with the same fields, without a contract', () => {
    const config = loadConfig(
      file,
      reader({ schemaDir: 'schema', outDir: '../out', schemaIdPrefix: 'https://x.invalid/s/', schemas: [{ file: 'a.json', name: 'A', out: 'a.ts' }] }),
    );
    expect(config.schemaDir).toBe(path.join(base, 'schema'));
    expect(config.outDir).toBe(path.resolve(base, '../out'));
    expect(config.schemaIdPrefix).toBe('https://x.invalid/s/');
    expect(config.contract).toBeUndefined();
  });

  it('resolves the contract file relative to the config', () => {
    const config = loadConfig(
      file,
      reader({ schemaDir: 's', outDir: 'o', schemas: [], contract: { file: 'api.json', out: 'contract.ts' } }),
    );
    expect(config.contract).toEqual({ file: path.join(base, 'api.json'), out: 'contract.ts' });
  });

  it('names the file when it is missing, unreadable or not valid', () => {
    expect(() => loadConfig(path.join(base, 'missing.json'))).toThrow(/missing\.json/);
    expect(() => loadConfig(file, reader('{ nope'))).toThrow(file);
    expect(() => loadConfig(file, reader([]))).toThrow(file);
    expect(() => loadConfig(file, reader({ outDir: 'o', schemas: [] }))).toThrow(/schemaDir/);
    expect(() => loadConfig(file, reader({ schemaDir: 's', schemas: [] }))).toThrow(/outDir/);
    expect(() => loadConfig(file, reader({ schemaDir: 's', outDir: 'o' }))).toThrow(/schemas/);
    expect(() => loadConfig(file, reader({ schemaDir: 's', outDir: 'o', schemas: [{ file: 'a' }] }))).toThrow(/name/);
    expect(() => loadConfig(file, reader({ schemaDir: 's', outDir: 'o', schemas: [], contract: { file: 'f' } }))).toThrow(/contract/);
  });
});

describe('resolveSchemaId', () => {
  const kit = path.resolve(path.sep, 'kit', 'schema');
  const config = { schemaDir: path.join(base, 'schema'), schemaIdPrefix: 'https://x.invalid/s/' };

  it('resolves a kit id to the kit schemas', () => {
    expect(resolveSchemaId(`${KIT_ID_PREFIX}common.schema.json`, config, kit)).toBe(path.join(kit, 'common.schema.json'));
  });

  it('resolves a product id to the product schema directory', () => {
    expect(resolveSchemaId('https://x.invalid/s/thing.schema.json', config, kit)).toBe(path.join(config.schemaDir, 'thing.schema.json'));
  });

  it('resolves a kit id also for a product without a prefix', () => {
    expect(resolveSchemaId(`${KIT_ID_PREFIX}a.json`, { schemaDir: base, schemaIdPrefix: undefined }, kit)).toBe(path.join(kit, 'a.json'));
  });

  it('does not resolve an unknown id', () => {
    expect(resolveSchemaId('https://other.invalid/a.json', config, kit)).toBeUndefined();
    expect(resolveSchemaId('https://other.invalid/a.json', { schemaDir: base, schemaIdPrefix: undefined }, kit)).toBeUndefined();
  });
});

describe('kitSchemaDir', () => {
  it('is the repository schema directory inside the workspace', () => {
    expect(kitSchemaDir(packageDir)).toBe(path.resolve(packageDir, '..', '..', 'spec', 'schema'));
  });

  it('is the package copy when the package is installed', () => {
    const installed = path.resolve(path.sep, 'nowhere', 'node_modules', 'rigpack-js');
    expect(kitSchemaDir(installed)).toBe(path.join(installed, 'kit', 'schema'));
  });
});

describe('parseTypesArguments', () => {
  const cwd = path.resolve(path.sep, 'p');
  it('has no config by default and takes --config relative to the current directory', () => {
    expect(parseTypesArguments([], cwd)).toEqual({ config: undefined });
    expect(parseTypesArguments(['--config', 'c.json'], cwd)).toEqual({ config: path.join(cwd, 'c.json') });
  });
  it('refuses a missing value and anything else', () => {
    expect(parseTypesArguments(['--config'], cwd).error).toMatch(/--config/);
    expect(parseTypesArguments(['--out'], cwd).error).toMatch(/unexpected/);
  });
});
