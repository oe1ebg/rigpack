// The runtime dependencies of the UI package (ADR 0045): every transitive package as installed has a licence statement inside the
// allow list of the project's Rust dependency policy (deny.toml), and docs/UI-EDITOR.md lists each one with version and licence.
import { existsSync, readFileSync, realpathSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { describe, expect, it } from 'vitest';

const here = path.dirname(fileURLToPath(import.meta.url));
const packageDir = path.resolve(here, '../..');
const repoDir = path.resolve(packageDir, '../..');

interface Manifest {
  name: string;
  version: string;
  license?: string | { type?: string };
  dependencies?: Record<string, string>;
}

function readManifest(dir: string): Manifest {
  return JSON.parse(readFileSync(path.join(dir, 'package.json'), 'utf-8')) as Manifest;
}

/** The directory of `name` as Node resolves it from `from`: the nearest `node_modules/<name>` going up from the real path. */
function resolveFrom(from: string, name: string): string {
  let dir = realpathSync(from);
  for (;;) {
    const candidate = path.join(dir, 'node_modules', name);
    if (existsSync(path.join(candidate, 'package.json'))) return realpathSync(candidate);
    const parent = path.dirname(dir);
    if (parent === dir) throw new Error(`${name} is not installed for ${from}`);
    dir = parent;
  }
}

/** Every transitive runtime dependency of the package's own `dependencies`, with version and licence. */
export function walk(): Array<{ name: string; version: string; license: string }> {
  const own = readManifest(packageDir).dependencies ?? {};
  const found = new Map<string, { name: string; version: string; license: string }>();
  const visit = (name: string, from: string): void => {
    const dir = resolveFrom(from, name);
    const m = readManifest(dir);
    const key = `${m.name}@${m.version}`;
    if (found.has(key)) return;
    const license = typeof m.license === 'string' ? m.license : (m.license?.type ?? '');
    found.set(key, { name: m.name, version: m.version, license });
    for (const dep of Object.keys(m.dependencies ?? {})) visit(dep, dir);
  };
  for (const name of Object.keys(own)) visit(name, packageDir);
  return [...found.values()].sort((a, b) => `${a.name}@${a.version}`.localeCompare(`${b.name}@${b.version}`));
}

/** The licences of the `allow` list of the `[licenses]` table of deny.toml. */
function allowed(): string[] {
  const text = readFileSync(path.join(repoDir, 'deny.toml'), 'utf-8');
  const block = /^allow\s*=\s*\[([^\]]*)\]/m.exec(text);
  if (!block) throw new Error('deny.toml has no allow list');
  return [...(block[1] ?? '').matchAll(/"([^"]+)"/g)].map((m) => m[1] ?? '');
}

describe('the transitive runtime dependencies', () => {
  const all = walk();

  it('reach both SVAR packages and nothing else direct', () => {
    const names = all.map((p) => p.name);
    expect(names).toContain('@svar-ui/svelte-grid');
    expect(names).toContain('@svar-ui/svelte-core');
    expect(Object.keys(readManifest(packageDir).dependencies ?? {}).sort()).toEqual(['@svar-ui/svelte-core', '@svar-ui/svelte-grid']);
  });

  it('each have a licence statement inside the allow list of the project policy', () => {
    const list = allowed();
    expect(list).toContain('MIT');
    for (const p of all) {
      expect(p.license, `${p.name}@${p.version} has no licence statement`).not.toBe('');
      expect(list, `${p.name}@${p.version}: ${p.license}`).toContain(p.license);
    }
  });

  it('are each listed with version and licence in the editor document', () => {
    const doc = readFileSync(path.join(repoDir, 'docs', 'UI-EDITOR.md'), 'utf-8');
    for (const p of all) expect(doc, `${p.name}@${p.version}`).toContain(`| \`${p.name}\` | ${p.version} | ${p.license} |`);
  });
});
