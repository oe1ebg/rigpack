// Turns the API contract (spec/dictionary/binding_api.json) into TypeScript: the error kinds, the shapes of the contract,
// one options interface per available function that has optional arguments, and the table of option names the wrappers
// check their arguments against. Used by gen-types.mjs; the output (src/generated/contract.ts) is build output and is not
// committed. The functions marked planned have no implementation and get no options interface and no table entry.

const camel = (s) => s.replace(/_([a-z0-9])/g, (_, c) => c.toUpperCase());
const pascal = (s) => {
  const c = camel(s);
  return c[0].toUpperCase() + c.slice(1);
};

// `export` is a reserved word in some positions: its JavaScript name is the one exception of the dictionary's names
const JS_NAMES = { export: 'exportDocument' };
export const jsName = (name) => JS_NAMES[name] ?? camel(name);

const BASES = {
  string: 'string',
  int: 'number',
  number: 'number',
  bool: 'boolean',
  bytes: 'Uint8Array',
  'bytes|document': 'Uint8Array | RigpackDocument',
  any: 'unknown',
  object: 'Record<string, unknown>',
  document: 'RigpackDocument',
  finding: 'Finding',
};

/** A type string of the contract (`string?`, `$Shape[]`, `enum:a|b`, ...) as a TypeScript type. */
export function tsType(type) {
  const m = /^(bytes\|document|[^[?]+)(\[\])?(\?)?$/.exec(type);
  if (!m) throw new Error(`bad contract type ${JSON.stringify(type)}`);
  const [, base, list, nullable] = m;
  let t;
  if (base in BASES) t = BASES[base];
  else if (base.startsWith('$')) t = base.slice(1);
  else if (base.startsWith('enum:')) t = base.slice(5).split('|').map((v) => `'${v}'`).join(' | ');
  else throw new Error(`unknown contract type ${JSON.stringify(type)}`);
  if (list) t = t.includes(' ') ? `(${t})[]` : `${t}[]`;
  return nullable ? `${t} | null` : t;
}

const doc = (text, indent = '') => `${indent}/** ${text.replace(/\*\//g, '* /')} */\n`;

function shape(name, s) {
  let out = doc(s.doc) + `export interface ${name} {\n`;
  for (const [k, t] of Object.entries(s.keys)) out += `  ${k}: ${tsType(t)};\n`;
  for (const [k, t] of Object.entries(s.optional_keys ?? {})) out += `  ${k}?: ${tsType(t)};\n`;
  return out + '}\n';
}

function options(name, text, args) {
  let out = doc(text) + `export interface ${name} {\n`;
  for (const a of args) {
    if (a.doc) out += doc(a.doc, '  ');
    out += `  ${camel(a.name)}?: ${tsType(a.type)};\n`;
  }
  return out + '}\n';
}

export function contractToTs(c) {
  let out = `import type { RigpackDocument } from './document.js';\nimport type { Finding } from './findings.js';\n\n`;

  const kinds = c.error_kinds.map((k) => k.name);
  out += doc('Every kind a RigpackError can have (error_kinds of the contract).');
  out += `export const ERROR_KINDS = [${kinds.map((k) => `'${k}'`).join(', ')}] as const;\n`;
  out += `export type RigpackErrorKind = (typeof ERROR_KINDS)[number];\n\n`;

  out += doc('A file the binding built: the facts of its build and check, and the bytes under `data`.');
  out += `export type BuiltFile<T> = Omit<T, 'data'> & { data: Uint8Array };\n\n`;

  out += doc('The result of an edit function: its facts, and the edited file under `data` (absent when the rules refused the edit).');
  out += `export type EditedFile<T> = T & { data?: Uint8Array };\n\n`;

  for (const [name, s] of Object.entries(c.shapes)) out += shape(name, s) + '\n';

  const table = {};
  for (const [name, f] of Object.entries(c.functions)) {
    if (f.status !== 'available') continue;
    const js = jsName(name);
    const optional = f.args.filter((a) => a.optional);
    if (optional.length === 0) continue;
    table[js] = optional.map((a) => camel(a.name));
    out += options(`${pascal(js)}Options`, `Options of ${js}: ${f.doc}`, optional) + '\n';
  }
  out += doc('The names of the optional arguments of each available function that has some (its options object).');
  out += `export const FUNCTION_OPTIONS: Readonly<Record<string, readonly string[]>> = ${JSON.stringify(table)};\n`;
  return out;
}
