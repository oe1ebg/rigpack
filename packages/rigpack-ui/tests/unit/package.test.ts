// The shape of the package (SPEC R15, R16): what its manifest says, what its sources may import and name. The scans read the
// package's own files, relative to this file; nothing else.
import { readFileSync, readdirSync, statSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { describe, expect, it } from 'vitest';
import * as logic from '../../src/logic/index.js';

const here = path.dirname(fileURLToPath(import.meta.url));
const packageDir = path.resolve(here, '../..');
const SELF = path.basename(fileURLToPath(import.meta.url));

function walk(dir: string): string[] {
  return readdirSync(dir).flatMap((name) => {
    const full = path.join(dir, name);
    return statSync(full).isDirectory() ? walk(full) : [full];
  });
}

const read = (file: string): string => readFileSync(file, 'utf-8');
const sources = walk(path.join(packageDir, 'src'));
const tests = walk(path.join(packageDir, 'tests')).filter((f) => path.basename(f) !== SELF);
const rel = (f: string): string => path.relative(packageDir, f).split(path.sep).join('/');

/** The files whose text matches `pattern`. */
const hits = (files: string[], pattern: RegExp): string[] => files.filter((f) => pattern.test(read(f))).map(rel);

describe('package.json', () => {
  const pkg = JSON.parse(read(path.join(packageDir, 'package.json'))) as Record<string, unknown>;

  it('is a private ESM package with the source exports and no build', () => {
    expect(pkg['name']).toBe('rigpack-ui');
    expect(pkg['private']).toBe(true);
    expect(pkg['type']).toBe('module');
    expect(pkg['version']).toBe('0.1.0');
    expect(pkg['license']).toBe('MIT');
    expect((pkg['engines'] as Record<string, string>)['node']).toBe('>=26.0.0');
    const exports = pkg['exports'] as Record<string, Record<string, string> | string>;
    expect(Object.keys(exports)).toEqual(['.', './logic', './tokens.css']);
    expect(exports['./tokens.css']).toBe('./src/design/tokens.css');
    expect(exports['.']).toEqual({ types: './src/index.ts', svelte: './src/index.ts', default: './src/index.ts' });
    expect(exports['./logic']).toEqual({ types: './src/logic/index.ts', default: './src/logic/index.ts' });
    expect(JSON.stringify(exports)).not.toContain('dist');
  });

  it('pins the three component-base candidates exactly as devDependencies, for the harness comparison page only', () => {
    const dev = pkg['devDependencies'] as Record<string, string>;
    expect(dev['bits-ui']).toBe('2.22.0');
    expect(dev['melt']).toBe('0.44.0');
    expect(dev['@internationalized/date']).toBe('3.12.4');
    expect(dev['@melt-ui/svelte']).toBeUndefined();
    // the owner chose SVAR as the component base (ADR 0045): the only two runtime dependencies, pinned exactly
    expect(pkg['dependencies']).toEqual({ '@svar-ui/svelte-core': '2.6.3', '@svar-ui/svelte-grid': '2.7.7' });
    expect(Object.values(pkg['peerDependencies'] as Record<string, string>)).toEqual(['*', '5.59.2']);
    for (const [name, range] of Object.entries(dev)) expect(range, name).not.toMatch(/^[\^~><*]/);
  });

  it('runs no generator and has rigpack-js as a plain-range peer and a workspace dev dependency', () => {
    const scripts = pkg['scripts'] as Record<string, string>;
    expect(scripts['build']).toBeUndefined();
    expect(Object.keys(scripts).sort()).toEqual(['lint', 'test', 'test:e2e', 'test:integration', 'typecheck']);
    for (const command of Object.values(scripts)) expect(command).not.toMatch(/gen[:-]|generate/);
    expect((pkg['peerDependencies'] as Record<string, string>)['rigpack-js']).toBe('*');
    expect((pkg['devDependencies'] as Record<string, string>)['rigpack-js']).toBe('workspace:*');
    // the owner chose SVAR as the component base (ADR 0045): the only two runtime dependencies, pinned exactly
    expect(pkg['dependencies']).toEqual({ '@svar-ui/svelte-core': '2.6.3', '@svar-ui/svelte-grid': '2.7.7' });
    for (const field of ['peerDependencies', 'dependencies']) {
      for (const value of Object.values((pkg[field] ?? {}) as Record<string, string>)) expect(value).not.toMatch(/^workspace:/);
    }
  });
});

describe('sources', () => {
  it('keep the logic free of Svelte and hold no generated folder or menu file', () => {
    const logicFiles = sources.filter((f) => f.includes(`${path.sep}logic${path.sep}`));
    expect(logicFiles.length).toBeGreaterThan(5);
    expect(hits(logicFiles, /from\s+['"]svelte|\.svelte['"]/)).toEqual([]);
    expect(sources.filter((f) => /generated|menu/i.test(rel(f)))).toEqual([]);
  });

  it('keep the shared UI state free of Svelte', () => {
    const stateFiles = sources.filter((f) => f.includes(`${path.sep}state${path.sep}`));
    expect(stateFiles.length).toBeGreaterThan(1);
    expect(hits(stateFiles, /from\s+['"]svelte|\.svelte['"]/)).toEqual([]);
  });

  it('import no component-base candidate: those are for the harness comparison page only', () => {
    expect(hits(sources, /['"](?:bits-ui|melt|@internationalized\/date)(?:\/[^'"]*)?['"]/)).toEqual([]);
  });

  it('import only types from rigpack-js, and load no module', () => {
    const valueImport = /^(?:import|export)\s+(?!type\b)[^;]*?from\s+['"]rigpack-js['"]/m;
    expect(hits(sources, valueImport)).toEqual([]);
    expect(hits(sources, /from\s+['"]rigpack-js['"]/)).not.toEqual([]);
    expect(hits(sources, new RegExp(['\\.wa' + 'sm', 'WebAssem' + 'bly', '\\bin' + 'it\\('].join('|')))).toEqual([]);
  });

  it('touch no file system, port or USB device themselves', () => {
    const pattern = new RegExp(['navigator\\.ser' + 'ial', 'navigator\\.u' + 'sb', 'node:' + 'fs', 'showOpenFile' + 'Picker'].join('|'));
    expect(hits(sources, pattern)).toEqual([]);
  });

  it('call `write` in exactly one module (the write logic), and name no live option or plan anywhere else', () => {
    const w = 'wri' + 'te';
    expect(hits(sources, new RegExp([`\\.${w}\\(`, `api\\.${w}\\b`].join('|')))).toEqual(['src/logic/write.ts']);
    const option = new RegExp([`\\bli` + `ve\\s*[?:]`, `${w}Plan`, `expectedPlan`, `confirmVariant`, `allowUnverified`, `\\bclone\\b`].join('|'));
    expect(hits(sources, option)).toEqual(['src/logic/write.ts']);
    // the kit panel has no restore, live get or live set
    expect(hits(sources, /liveGet|liveSet|api\.restore|restorePlan/)).toEqual([]);
  });

  it('keep the App, the read panel and every other view free of a write control', () => {
    const w = new RegExp('\\bwrit(?:e|ing|ten)\\b|\\blive\\b', 'i');
    const names = sources
      .filter((f) => f.endsWith('.svelte') && !/WritePanel\.svelte$|AdvancedShell\.svelte$|StatusLine\.svelte$/.test(f))
      .map(rel);
    expect(names).toContain('src/App.svelte');
    expect(names).toContain('src/components/RadioPanel.svelte');
    expect(hits(sources.filter((f) => names.includes(rel(f))), w)).toEqual([]);
  });

  it('hold no real-radio fact: no serial rate literal and no converted-name helper', () => {
    const rates = '(?:300|600|1200|2400|4800|9600|14400|19200|28800|38400|57600|115200|230400|460800|921600)';
    const rate = new RegExp(`\\b(?:baud|rate)\\w*\\W{0,4}${rates}\\b|\\b${rates}\\W{0,4}(?:baud|rate)\\b`, 'i');
    expect(hits([...sources, ...tests], rate)).toEqual([]);
    expect(hits([...sources, ...tests], new RegExp('converted' + 'Name'))).toEqual([]);
  });
});

describe('tests', () => {
  it('have a component test for every component and import every logic module', () => {
    const unit = tests.filter((f) => f.includes(`${path.sep}unit${path.sep}`));
    const names = unit.map((f) => path.basename(f));
    for (const component of sources.filter((f) => f.endsWith('.svelte') && /[\\/](?:components|shells)[\\/]/.test(f))) {
      expect(names, component).toContain(`${path.basename(component, '.svelte')}.component.test.ts`);
    }
    const unitText = unit.map(read).join('\n');
    for (const module of sources.filter((f) => f.includes(`${path.sep}state${path.sep}`))) {
      expect(unitText, module).toContain(`state/${path.basename(module, '.ts')}.js`);
    }
    for (const module of sources.filter((f) => f.includes(`${path.sep}logic${path.sep}`) && !f.endsWith('index.ts'))) {
      expect(unitText, module).toContain(`logic/${path.basename(module, '.ts')}.js`);
    }
  });

  it('read no conformance file and no built module in the unit tier, and name no absolute path', () => {
    const unit = tests.filter((f) => f.includes(`${path.sep}unit${path.sep}`));
    expect(hits(unit, new RegExp(['conform' + 'ance', 'wasm' + '-pkg'].join('|')))).toEqual([]);
    expect(hits(tests, /['"`](?:\/(?:Users|home|tmp|private|var)\/|[A-Za-z]:\\)/)).toEqual([]);
  });
});

describe('the logic entry', () => {
  it('runs no Svelte code: it exports functions and values only', () => {
    expect(Object.keys(logic)).toEqual(expect.arrayContaining(['createSession', 'summarize', 'columnsOf', 'runRead']));
    expect(Object.keys(logic)).not.toContain('App');
  });
});

describe('the end-to-end tier', () => {
  const e2e = walk(path.join(packageDir, 'tests', 'e2e'));
  const harness = e2e.filter((f) => f.includes(`${path.sep}harness${path.sep}`));

  it('has a harness page, a spec and one chromium project, and no other browser', () => {
    expect(harness.map((f) => path.basename(f)).sort()).toEqual([
      'Bits.svelte',
      'Melt.svelte',
      'Own.svelte',
      'ProductView.svelte',
      'compare.html',
      'compare.ts',
      'fakeRadio.ts',
      'index.html',
      'main.ts',
      'second-theme.css',
      'size.vite.config.ts',
      'vite.config.ts',
    ]);
    expect(e2e.some((f) => f.endsWith('.spec.ts'))).toBe(true);
    const config = read(path.join(packageDir, 'playwright.config.ts'));
    expect(config.match(/name:\s*'[^']+'/g)).toEqual(["name: 'chromium'"]);
    expect(config).not.toMatch(/firefox|webkit/i);
    expect(config).not.toContain('globalSetup');
    expect(config).toContain('reuseExistingServer: false');
    expect(config).toContain('retries: 0');
    expect(config).toContain('--strictPort');
  });

  it('names no fixed port in the config or the harness server', () => {
    expect(read(path.join(packageDir, 'playwright.config.ts'))).not.toMatch(/\b\d{4,5}\b(?!_)/);
    expect(hits(harness, /\bport\s*:\s*\d/)).toEqual([]);
  });

  it('keeps the exports of the package and imports nothing of tests/ into src', () => {
    const pkg = JSON.parse(read(path.join(packageDir, 'package.json'))) as { exports: Record<string, unknown> };
    expect(Object.keys(pkg.exports)).toEqual(['.', './logic', './tokens.css']);
    expect(hits(sources, /from\s+['"][^'"]*tests\//)).toEqual([]);
  });

  it('has a harness that touches no file system, port or USB device and calls no write function', () => {
    const w = 'wri' + 'te';
    const pattern = new RegExp(
      ['node:' + 'fs', 'navigator\\.ser' + 'ial', 'navigator\\.u' + 'sb', 'showOpenFile' + 'Picker', `\\.${w}\\(`, `api\\.${w}\\b`, `\\b${w}\\s*:`, `${w}Plan`].join('|'),
    );
    expect(hits(harness, pattern)).toEqual([]);
    expect(hits(e2e, new RegExp(['serial' + 'Mock', `\\.${w}\\(`].join('|')))).toEqual([]);
  });
});
