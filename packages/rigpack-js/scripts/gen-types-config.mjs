// The configuration of rigpack-gen-types (scripts/gen-types.mjs) and the resolution of schema ids, as pure functions so
// that they can be tested. A config has the fields of scripts/types.config.json: `schemaDir`, `outDir`, optional
// `schemaIdPrefix`, `schemas` and optional `contract`. Its paths resolve relative to the config file.
import { existsSync, readFileSync } from 'node:fs';
import path from 'node:path';

/** The id prefix of the kit's schemas (their `$id`s are absolute URLs under it). */
export const KIT_ID_PREFIX = 'https://rigpack.invalid/spec/schema/';

/**
 * The directory of the kit's schemas for the package at `packageRoot`: spec/schema of the repository when the package sits in
 * it (the workspace), else the copy that the package's `prepare` build made (`kit/schema`).
 */
export function kitSchemaDir(packageRoot) {
  const workspace = path.resolve(packageRoot, '..', '..', 'spec', 'schema');
  return existsSync(path.join(workspace, 'document.schema.json')) ? workspace : path.join(packageRoot, 'kit', 'schema');
}

function fail(file, why) {
  throw new Error(`${file}: ${why}`);
}

/**
 * Read the config file `file`. Returns the config with `schemaDir`, `outDir` and `contract.file` made absolute. A missing or
 * unreadable file, a file that is not JSON and a config without its required fields throw an Error that names the file.
 */
export function loadConfig(file, read = (f) => readFileSync(f, 'utf-8')) {
  const absolute = path.resolve(file);
  let config;
  try {
    config = JSON.parse(read(absolute));
  } catch (e) {
    return fail(absolute, `cannot read the config (${e instanceof Error ? e.message : String(e)})`);
  }
  if (typeof config !== 'object' || config === null || Array.isArray(config)) fail(absolute, 'the config must be an object');
  if (typeof config.schemaDir !== 'string') fail(absolute, '`schemaDir` is missing');
  if (typeof config.outDir !== 'string') fail(absolute, '`outDir` is missing');
  if (!Array.isArray(config.schemas)) fail(absolute, '`schemas` is missing');
  for (const s of config.schemas) {
    if (typeof s?.file !== 'string' || typeof s?.name !== 'string' || typeof s?.out !== 'string') {
      fail(absolute, 'each schema needs `file`, `name` and `out`');
    }
  }
  if (config.contract !== undefined && (typeof config.contract?.file !== 'string' || typeof config.contract?.out !== 'string')) {
    fail(absolute, '`contract` needs `file` and `out`');
  }
  const base = path.dirname(absolute);
  return {
    schemaDir: path.resolve(base, config.schemaDir),
    outDir: path.resolve(base, config.outDir),
    schemaIdPrefix: typeof config.schemaIdPrefix === 'string' ? config.schemaIdPrefix : undefined,
    schemas: config.schemas,
    contract: config.contract === undefined ? undefined : { file: path.resolve(base, config.contract.file), out: config.contract.out },
  };
}

/**
 * The file that the schema id `id` names: a kit id (under KIT_ID_PREFIX) is a file of `kitDir`, an id under the config's
 * `schemaIdPrefix` is a file of its `schemaDir`. Any other id is not resolved (undefined).
 */
export function resolveSchemaId(id, config, kitDir) {
  if (id.startsWith(KIT_ID_PREFIX)) return path.join(kitDir, id.slice(KIT_ID_PREFIX.length));
  if (config.schemaIdPrefix !== undefined && config.schemaIdPrefix !== '' && id.startsWith(config.schemaIdPrefix)) {
    return path.join(config.schemaDir, id.slice(config.schemaIdPrefix.length));
  }
  return undefined;
}

/** The arguments of rigpack-gen-types: `--config <file>` or none. Returns `{ config }` (undefined: the kit's own) or `{ error }`. */
export function parseTypesArguments(argv, cwd) {
  let config;
  for (let i = 0; i < argv.length; i += 1) {
    const arg = argv[i];
    if (arg === '--config') {
      const value = argv[i + 1];
      if (value === undefined || value === '' || value.startsWith('--')) return { error: '--config needs a file' };
      config = path.resolve(cwd, value);
      i += 1;
    } else {
      return { error: `unexpected argument ${JSON.stringify(arg)}` };
    }
  }
  return { config };
}
