// Helpers of the integration tier: the shared conformance corpus (`conformance/`, SPEC R8) read from disk.
import { existsSync, readdirSync, readFileSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

export const conformanceDir = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '../../../../conformance');

/** The byte-file extensions of each pack of the corpus (the packs are the kit's synthetic ones). */
export const PACKS: Readonly<Record<string, readonly string[]>> = {
  toyclone: ['tcimg', 'tcx', 'tcb', 'tcl', 'tcn'],
  toypacket: ['tpimg', 'tpc', 'tps', 'tpn', 'tpk', 'tpq'],
};

export function readBytes(...parts: string[]): Uint8Array {
  return new Uint8Array(readFileSync(path.join(conformanceDir, ...parts)));
}

export function readJson<T = unknown>(...parts: string[]): T {
  return JSON.parse(readFileSync(path.join(conformanceDir, ...parts), 'utf-8')) as T;
}

export function hex(bytes: Uint8Array): string {
  return Buffer.from(bytes).toString('hex');
}

/** The keys (paths below conformance/) that MANIFEST.json lists, sorted. */
export function manifest(): string[] {
  return Object.keys(readJson<{ files: Record<string, unknown> }>('MANIFEST.json').files).sort();
}

const extension = (name: string): string => name.slice(name.lastIndexOf('.') + 1);
const stem = (name: string): string => name.slice(0, name.lastIndexOf('.'));

/** The byte files of `<pack>/<folder>/` that the manifest lists, as names without the extension. */
export function fromManifest(pack: string, folder: string): string[] {
  const exts = PACKS[pack] ?? [];
  return manifest()
    .map((key) => key.split('/'))
    .filter((p) => p.length === 3 && p[0] === pack && p[1] === folder && exts.includes(extension(p[2] ?? '')))
    .map((p) => stem(p[2] ?? ''))
    .sort();
}

/** The byte files of `<pack>/<folder>/` on disk, as names without the extension. */
export function fromDirectory(pack: string, folder: string): string[] {
  const exts = PACKS[pack] ?? [];
  return readdirSync(path.join(conformanceDir, pack, folder))
    .filter((n) => exts.includes(extension(n)))
    .map(stem)
    .sort();
}

/** The extension of the byte file `<pack>/<folder>/<name>.*`. */
export function byteExtension(pack: string, folder: string, name: string): string {
  const found = readdirSync(path.join(conformanceDir, pack, folder)).find(
    (n) => stem(n) === name && (PACKS[pack] ?? []).includes(extension(n)),
  );
  if (found === undefined) throw new Error(`no byte file ${pack}/${folder}/${name}`);
  return extension(found);
}

export interface FixtureCase {
  pack: string;
  folder: string;
  name: string;
  /** The corpus path of the byte file, with its extension. */
  file: string;
}

/** Every byte file of the folder, from the directories. */
export function byteFiles(folder: string): FixtureCase[] {
  return Object.keys(PACKS).flatMap((pack) =>
    fromDirectory(pack, folder).map((name) => ({ pack, folder, name, file: `${name}.${byteExtension(pack, folder, name)}` })),
  );
}

export interface ConvertCase {
  pack: string;
  name: string;
}

/** The convert cases (`<pack>/convert/<case>/`) on disk. */
export function convertCases(): ConvertCase[] {
  return Object.keys(PACKS).flatMap((pack) =>
    (existsSync(path.join(conformanceDir, pack, 'convert'))
      ? readdirSync(path.join(conformanceDir, pack, 'convert'), { withFileTypes: true })
      : []
    )
      .filter((d) => d.isDirectory())
      .map((d) => ({ pack, name: d.name }))
      .sort((a, b) => a.name.localeCompare(b.name)),
  );
}

/** The convert cases that the manifest lists. */
export function convertCasesInManifest(): ConvertCase[] {
  const found = new Map<string, ConvertCase>();
  for (const key of manifest()) {
    const p = key.split('/');
    if (p.length === 4 && p[1] === 'convert' && p[3] === 'case.json') {
      found.set(`${p[0]}/${p[2]}`, { pack: p[0] ?? '', name: p[2] ?? '' });
    }
  }
  return [...found.values()].sort((a, b) => `${a.pack}/${a.name}`.localeCompare(`${b.pack}/${b.name}`));
}

export interface DriverCase {
  pack: string;
  name: string;
}

/** The driver scenarios (`<pack>/driver/<scenario>/`) on disk. */
export function driverScenarios(): DriverCase[] {
  return Object.keys(PACKS).flatMap((pack) => {
    const dir = path.join(conformanceDir, pack, 'driver');
    return (existsSync(dir) ? readdirSync(dir, { withFileTypes: true }) : [])
      .filter((d) => d.isDirectory())
      .map((d) => ({ pack, name: d.name }))
      .sort((a, b) => a.name.localeCompare(b.name));
  });
}

/** The driver scenarios that the manifest lists. */
export function driverScenariosInManifest(): DriverCase[] {
  const found = new Map<string, DriverCase>();
  for (const key of manifest()) {
    const p = key.split('/');
    if (p.length === 4 && p[1] === 'driver') found.set(`${p[0]}/${p[2]}`, { pack: p[0] ?? '', name: p[2] ?? '' });
  }
  return [...found.values()].sort((a, b) => `${a.pack}/${a.name}`.localeCompare(`${b.pack}/${b.name}`));
}

/** The recorded sessions of a scenario in file order, as parsed transcripts. */
export function sessions(pack: string, scenario: string): Record<string, unknown>[] {
  const dir = path.join(conformanceDir, pack, 'driver', scenario);
  return readdirSync(dir)
    .filter((n) => n.endsWith('.json'))
    .sort()
    .map((n) => readJson<Record<string, unknown>>(pack, 'driver', scenario, n));
}

/** The `driver` metadata of the first session of a scenario. */
export function firstSession(
  pack: string,
  scenario: string,
): { image?: string; expect?: string; identity?: unknown; mode?: string } {
  return (sessions(pack, scenario)[0]?.['driver'] ?? {}) as {
    image?: string;
    expect?: string;
    identity?: unknown;
    mode?: string;
  };
}

export interface ApiEditCase {
  pack: string;
  name: string;
}

/** The api edit cases of the corpus (`<pack>/api_edits/<case>.json`) that the manifest lists, sorted. */
export function apiEditCases(): ApiEditCase[] {
  return manifest()
    .map((key) => key.split('/'))
    .filter((p) => p.length === 3 && p[1] === 'api_edits' && p[0] !== undefined && p[0] in PACKS && p[2]?.endsWith('.json') === true)
    .map((p) => ({ pack: p[0] ?? '', name: (p[2] ?? '').slice(0, -'.json'.length) }));
}

export interface LookupCase {
  pack: string;
  name: string;
}

/** The lookup cases of the corpus (`<pack>/lookup/<case>.json`) that the manifest lists, sorted. */
export function lookupCases(): LookupCase[] {
  return manifest()
    .map((key) => key.split('/'))
    .filter((p) => p.length === 3 && p[1] === 'lookup' && p[0] !== undefined && p[0] in PACKS && p[2]?.endsWith('.json') === true)
    .map((p) => ({ pack: p[0] ?? '', name: (p[2] ?? '').slice(0, -'.json'.length) }));
}

/** The lookup cases that a directory holds, sorted (the manifest and the directory must agree). */
export function lookupCasesInDirectory(): LookupCase[] {
  return Object.keys(PACKS).flatMap((pack) =>
    readdirSync(path.join(conformanceDir, pack, 'lookup'))
      .filter((n) => n.endsWith('.json'))
      .map((n) => ({ pack, name: n.slice(0, -'.json'.length) }))
      .sort((a, b) => a.name.localeCompare(b.name)),
  );
}

export interface PortCase {
  pack: string;
  name: string;
}

/** The port cases of the corpus (`<pack>/ports/<case>.json`) that the manifest lists, sorted. */
export function portCases(): PortCase[] {
  return manifest()
    .map((key) => key.split('/'))
    .filter((p) => p.length === 3 && p[1] === 'ports' && p[0] !== undefined && p[0] in PACKS && p[2]?.endsWith('.json') === true)
    .map((p) => ({ pack: p[0] ?? '', name: (p[2] ?? '').slice(0, -'.json'.length) }));
}

/** The port cases that a directory holds, sorted (the manifest and the directory must agree). */
export function portCasesInDirectory(): PortCase[] {
  return Object.keys(PACKS).flatMap((pack) =>
    readdirSync(path.join(conformanceDir, pack, 'ports'))
      .filter((n) => n.endsWith('.json'))
      .map((n) => ({ pack, name: n.slice(0, -'.json'.length) }))
      .sort((a, b) => a.name.localeCompare(b.name)),
  );
}
