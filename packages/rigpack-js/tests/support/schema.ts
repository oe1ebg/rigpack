// A small validator of the subset of JSON Schema that spec/schema/machine_results.schema.json uses (type, const, enum,
// required, properties, items, minimum, pattern, $ref into the file's own $defs, oneOf/anyOf). The package has no JSON Schema
// library; this checks what the results of identify and read must satisfy.
import { readFileSync } from 'node:fs';
import path from 'node:path';
import { conformanceDir } from './conformance.js';

type Schema = Record<string, unknown>;

const file = JSON.parse(readFileSync(path.join(conformanceDir, '..', 'spec', 'schema', 'machine_results.schema.json'), 'utf-8')) as Schema;

const others = new Map<string, Schema>();

function schemaFile(name: string): Schema {
  let found = others.get(name);
  if (found === undefined) {
    found = JSON.parse(readFileSync(path.join(conformanceDir, '..', 'spec', 'schema', name), 'utf-8')) as Schema;
    others.set(name, found);
  }
  return found;
}

function resolve(ref: string): Schema {
  const hash = ref.indexOf('#');
  const prefix = '/$defs/';
  const rest = ref.slice(hash + 1);
  if (hash < 0 || !rest.startsWith(prefix)) throw new Error(`unsupported $ref ${ref}`);
  const owner = hash === 0 ? file : schemaFile(ref.slice(0, hash));
  const found = ((owner['$defs'] ?? {}) as Record<string, Schema>)[rest.slice(prefix.length)];
  if (found === undefined) throw new Error(`no definition ${ref}`);
  return found;
}

function check(schema: Schema, value: unknown, at: string, errors: string[]): void {
  if (typeof schema['$ref'] === 'string') return check(resolve(schema['$ref']), value, at, errors);
  for (const key of ['oneOf', 'anyOf'] as const) {
    const alts = schema[key] as Schema[] | undefined;
    if (alts !== undefined) {
      const ok = alts.some((a) => {
        const e: string[] = [];
        check(a, value, at, e);
        return e.length === 0;
      });
      if (!ok) errors.push(`${at}: matches none of ${key}`);
    }
  }
  if ('const' in schema && schema['const'] !== value) errors.push(`${at}: not ${JSON.stringify(schema['const'])}`);
  const en = schema['enum'] as unknown[] | undefined;
  if (en !== undefined && !en.includes(value)) errors.push(`${at}: not in enum`);
  const type = schema['type'] as string | string[] | undefined;
  const types = type === undefined ? [] : Array.isArray(type) ? type : [type];
  const actual = value === null ? 'null' : Array.isArray(value) ? 'array' : Number.isInteger(value) ? 'integer' : typeof value;
  if (types.length > 0 && !types.some((t) => t === actual || (t === 'number' && actual === 'integer'))) {
    errors.push(`${at}: type ${actual} is not ${types.join('|')}`);
    return;
  }
  if (typeof value === 'number' && typeof schema['minimum'] === 'number' && value < schema['minimum']) errors.push(`${at}: below minimum`);
  if (typeof value === 'string' && typeof schema['pattern'] === 'string' && !new RegExp(schema['pattern']).test(value)) errors.push(`${at}: pattern`);
  if (Array.isArray(value) && schema['items'] !== undefined) value.forEach((v, i) => check(schema['items'] as Schema, v, `${at}[${String(i)}]`, errors));
  if (typeof value === 'object' && value !== null && !Array.isArray(value)) {
    const obj = value as Record<string, unknown>;
    for (const r of (schema['required'] ?? []) as string[]) if (!(r in obj)) errors.push(`${at}: missing ${r}`);
    const props = (schema['properties'] ?? {}) as Record<string, Schema>;
    for (const [k, sub] of Object.entries(props)) if (k in obj) check(sub, obj[k], `${at}.${k}`, errors);
    if (schema['additionalProperties'] === false) {
      for (const k of Object.keys(obj)) if (!(k in props)) errors.push(`${at}: unexpected ${k}`);
    }
  }
}

/** The errors of `value` against the definition `name` of machine_results.schema.json (none when it validates). */
export function validateResult(name: string, value: unknown): string[] {
  const errors: string[] = [];
  check({ $ref: `#/$defs/${name}` }, value, '$', errors);
  return errors;
}
