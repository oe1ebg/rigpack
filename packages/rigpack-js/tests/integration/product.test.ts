// Integration tier: a product in another repository (SPEC R12, R16, R17; ADR 0036). The test product's package is built from a
// copy outside the workspace. The kit is referenced only as a dependency at one commit of a local git repository, through
// `git+file:` specifiers; nothing reaches the network. It checks that the git dependency yields runnable JS, that the
// product builds its own module into its own directory, that the module hands over through `initRigpack`, and that the type
// generator resolves a kit schema from a product's schema. A missing tool fails the test, it does not skip it.
import { spawnSync } from 'node:child_process';
import {
  cpSync,
  existsSync,
  lstatSync,
  mkdirSync,
  mkdtempSync,
  readdirSync,
  readFileSync,
  realpathSync,
  rmSync,
  writeFileSync,
} from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { afterAll, describe, expect, it } from 'vitest';
import { specVersion } from 'rigpack-js';

const packageDir = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '../..');
const kitRoot = path.resolve(packageDir, '../..');
const TIMEOUT = 1_500_000;

const temps: string[] = [];
afterAll(() => {
  for (const dir of temps) rmSync(dir, { recursive: true, force: true, maxRetries: 5 });
});

function tempDir(prefix: string): string {
  const dir = mkdtempSync(path.join(os.tmpdir(), prefix));
  temps.push(dir);
  return dir;
}

/** The environment of a child: the outer pnpm's `npm_config_*` (and other `npm_*`) variables are left out. */
function childEnvironment(extra: Record<string, string> = {}): NodeJS.ProcessEnv {
  const env: NodeJS.ProcessEnv = {};
  for (const [key, value] of Object.entries(process.env)) {
    if (!/^npm_/i.test(key)) env[key] = value;
  }
  return { ...env, ...extra };
}

function run(command: string, args: string[], cwd: string, extra: Record<string, string> = {}): string {
  const result = spawnSync(command, args, {
    cwd,
    env: childEnvironment(extra),
    encoding: 'utf-8',
    shell: process.platform === 'win32',
    maxBuffer: 256 * 1024 * 1024,
  });
  if (result.error !== undefined) throw new Error(`could not run ${command}: ${result.error.message}`);
  if (result.status !== 0) {
    const tail = (text: string): string => text.split('\n').slice(-60).join('\n');
    throw new Error(`${command} ${args.join(' ')} failed (${String(result.status)})\n${tail(result.stdout)}\n${tail(result.stderr)}`);
  }
  return result.stdout;
}

/** A tool the test needs: a missing one is a failure. */
function requireTool(command: string, args: string[]): void {
  const result = spawnSync(command, args, { env: childEnvironment(), encoding: 'utf-8', shell: process.platform === 'win32' });
  if (result.error !== undefined || result.status !== 0) {
    throw new Error(`the tool ${command} is needed by this test and cannot run (${result.error?.message ?? `status ${String(result.status)}`})`);
  }
}

/** The body of the `[section]` table of a TOML text (up to the next table header). */
function tomlSection(text: string, section: string): string {
  const lines = text.split(/\r?\n/);
  const start = lines.findIndex((l) => l.trim() === `[${section}]`);
  if (start < 0) throw new Error(`no [${section}] in the manifest`);
  const rest = lines.slice(start + 1);
  const end = rest.findIndex((l) => /^\s*\[/.test(l));
  return (end < 0 ? rest : rest.slice(0, end)).join('\n');
}

function tomlString(body: string, key: string): string {
  const found = new RegExp(`^${key.replace(/[-.]/g, '\\$&')}\\s*=\\s*"([^"]*)"`, 'm').exec(body);
  if (found?.[1] === undefined) throw new Error(`no ${key} in the manifest`);
  return found[1];
}

const forward = (p: string): string => p.split(path.sep).join('/');

/** Every file of a directory tree with its size and time, links not followed. */
function snapshot(dir: string): string[] {
  const out: string[] = [];
  const walk = (current: string): void => {
    for (const entry of readdirSync(current, { withFileTypes: true })) {
      const full = path.join(current, entry.name);
      if (entry.isDirectory()) walk(full);
      else {
        const stat = lstatSync(full);
        out.push(`${path.relative(dir, full)}:${String(stat.size)}:${String(stat.mtimeMs)}`);
      }
    }
  };
  walk(dir);
  return out.sort();
}

function jsonFiles(dir: string): string[] {
  return readdirSync(dir).filter((n) => n.endsWith('.json')).sort();
}

const VIEW_LABEL = 'Product notes view';

/** The source of the product's Svelte shell: it names only the synthetic toyclone pack. */
function writeProductShell(product: string): void {
  const files: Record<string, string> = {
    'tsconfig.json': `${JSON.stringify(
      {
        compilerOptions: {
          target: 'ES2022',
          lib: ['ES2022', 'DOM', 'DOM.Iterable'],
          module: 'ESNext',
          moduleResolution: 'Bundler',
          types: [],
          strict: true,
          verbatimModuleSyntax: true,
          isolatedModules: true,
          skipLibCheck: true,
          allowImportingTsExtensions: true,
          noEmit: true,
        },
        include: ['src'],
      },
      null,
      2,
    )}\n`,
    'vite.config.ts': [
      "import { svelte } from '@sveltejs/vite-plugin-svelte';",
      "import { defineConfig } from 'vite';",
      '',
      "export default defineConfig({ plugins: [svelte()], resolve: { conditions: ['browser'] } });",
      '',
    ].join('\n'),
    'index.html': '<!doctype html>\n<html lang="en"><head><meta charset="utf-8"><title>Test product</title></head><body><div id="app"></div><script type="module" src="/src/main.ts"></script></body></html>\n',
    'src/env.d.ts': '/// <reference types="vite/client" />\n',
    'src/theme.css': [
      "/* The product's second theme: it overrides --rp- tokens only. */",
      ":root[data-rp-theme='product'] {",
      '  --rp-color-accent: #7a2e8c;',
      '  --rp-color-accent-text: #ffffff;',
      '}',
      '',
    ].join('\n'),
    'src/ProductNotes.svelte': [
      '<script lang="ts">',
      "  import type { ProductViewProps } from 'rigpack-ui';",
      '',
      '  let { session }: ProductViewProps = $props();',
      '</script>',
      '',
      `<h2>${VIEW_LABEL}</h2>`,
      "<button type=\"button\" onclick={() => session.setChannel('tc.channels', 1, { name: 'Edit 1' })}>Rename slot 1</button>",
      '',
    ].join('\n'),
    'src/Shell.svelte': [
      '<script lang="ts">',
      "  import { onMount } from 'svelte';",
      "  import { mount } from 'rigpack-ui';",
      "  import type { HostStorage, NavigationEntry, Platform, ProductView, RigpackApi, TaskDefinition } from 'rigpack-ui';",
      "  import ProductNotes from './ProductNotes.svelte';",
      "  import './theme.css';",
      '',
      '  interface Props {',
      '    api: RigpackApi;',
      '    platform: Platform;',
      '  }',
      '  let { api, platform }: Props = $props();',
      '  let advanced: HTMLElement | undefined = $state();',
      '  let simplified: HTMLElement | undefined = $state();',
      '',
      '  const views: ProductView[] = [{ id: \'notes\', label: \'' + VIEW_LABEL + '\', component: ProductNotes, needsDocument: true }];',
      "  const navigation: NavigationEntry[] = [",
      "    { id: 'channels', label: 'Channel table', list: 'tc.channels' },",
      "    { id: 'notes', label: 'Notes', view: 'notes' },",
      '  ];',
      '  const tasks: TaskDefinition[] = [',
      "    { id: 'rename', title: 'Rename a channel', steps: [{ kind: 'edit-entries', title: 'Channel name', list: 'tc.channels' }] },",
      '  ];',
      '  const preferences = new Map<string, unknown>();',
      '  const host: HostStorage = {',
      '    getPreference: async (key) => preferences.get(key),',
      '    setPreference: async (key, value) => void preferences.set(key, value),',
      '  };',
      "  document.documentElement.dataset['rpTheme'] = 'product';",
      '',
      '  onMount(() => {',
      '    if (advanced) mount({ target: advanced, api, platform, shell: \'advanced\', navigation, views, labels: { simplifiedView: \'Guided view\' } });',
      '    if (simplified) mount({ target: simplified, api, platform, shell: \'simplified\', host, tasks, labels: { advancedView: \'Expert view\' } });',
      '  });',
      '</script>',
      '',
      '<div bind:this={advanced}></div>',
      '<div bind:this={simplified}></div>',
      '',
    ].join('\n'),
    'src/main.ts': [
      "import { mount } from 'svelte';",
      "import * as rigpack from 'rigpack-js';",
      "import type { Platform, RigpackApi } from 'rigpack-ui';",
      "import Shell from './Shell.svelte';",
      '',
      'const api: RigpackApi = {',
      ...[
        'detect', 'check', 'info', 'exportDocument', 'build', 'diff', 'dump', 'regions', 'documentToYaml', 'documentFromYaml', 'channelLists', 'channelsGet',
        'channelsSet', 'channelsDelete', 'channelsAdd', 'channelsDuplicate', 'channelsMove', 'channelsSetMany', 'settingsGet', 'settingsSet', 'radios', 'identify', 'read',
      ].map((name) => `  ${name}: rigpack.${name},`),
      '};',
      'const platform: Platform = {',
      '  openFile: async () => null,',
      '  saveFile: async () => undefined,',
      '  requestTransport: async () => null,',
      '};',
      "const target = document.getElementById('app');",
      "if (!target) throw new Error('no #app element');",
      'mount(Shell, { target, props: { api, platform } });',
      '',
    ].join('\n'),
  };
  for (const [name, text] of Object.entries(files)) {
    const file = path.join(product, name);
    mkdirSync(path.dirname(file), { recursive: true });
    writeFileSync(file, text, 'utf-8');
  }
}

describe('a product that depends on the kit packages at one commit', () => {
  it(
    'installs both packages, builds its own module, binds it through initRigpack and generates its types',
    () => {
      for (const [command, args] of [['git', ['--version']], ['pnpm', ['--version']], ['cargo', ['--version']], ['wasm-pack', ['--version']]] as const) {
        requireTool(command, [...args]);
      }

      // ---- one commit of a local repository: the tracked and not-ignored files of the working tree -----------------------
      const work = tempDir('rigpack-kit-');
      const repo = path.join(work, 'kit');
      mkdirSync(repo);
      const listed = run('git', ['ls-files', '-z', '--cached', '--others', '--exclude-standard'], kitRoot)
        .split('\0')
        .filter((f) => f !== '' && existsSync(path.join(kitRoot, f)));
      for (const file of listed) {
        const target = path.join(repo, file);
        mkdirSync(path.dirname(target), { recursive: true });
        cpSync(path.join(kitRoot, file), target, { verbatimSymlinks: true });
      }
      const identity = ['-c', 'user.name=rigpack-test', '-c', 'user.email=rigpack-test@example.invalid', '-c', 'commit.gpgsign=false', '-c', 'core.autocrlf=false'];
      run('git', ['init', '-q'], repo);
      run('git', [...identity, 'add', '-A'], repo);
      run('git', [...identity, 'commit', '-q', '-m', 'snapshot of the working tree'], repo);
      const commit = run('git', ['rev-parse', 'HEAD'], repo).trim();
      expect(commit).toMatch(/^[0-9a-f]{40}$/);
      const checkout = path.join(work, 'checkout');
      run('git', [...identity, 'clone', '-q', '--no-hardlinks', repo, checkout], work);
      expect(run('git', ['rev-parse', 'HEAD'], checkout).trim()).toBe(commit);

      // ---- the product: its package.json names the kit only as a git dependency at that commit ---------------------------
      const product = tempDir('rigpack-product-');
      const repoUrl = pathToFileURL(repo).href;
      const uiManifest = JSON.parse(readFileSync(path.join(kitRoot, 'packages', 'rigpack-ui', 'package.json'), 'utf-8')) as {
        peerDependencies: Record<string, string>;
        devDependencies: Record<string, string>;
      };
      const svelte = uiManifest.peerDependencies.svelte;
      // the Svelte build tools are the product's own dev tools, at the versions that the kit pins
      const svelteTools = Object.fromEntries(
        ['@sveltejs/vite-plugin-svelte', 'svelte-check', 'typescript', 'vite'].map((name) => {
          const version = uiManifest.devDependencies[name];
          if (version === undefined) throw new Error(`the kit pins no version of ${name}`);
          return [name, version];
        }),
      );
      const generatorVersion = (JSON.parse(readFileSync(path.join(kitRoot, 'packages', 'rigpack-js', 'package.json'), 'utf-8')) as { devDependencies: Record<string, string> }).devDependencies['json-schema-to-typescript'];
      writeFileSync(
        path.join(product, 'package.json'),
        `${JSON.stringify(
          {
            name: 'testproduct',
            version: '0.0.0',
            private: true,
            type: 'module',
            // the type generator's tool is the product's own dev tool, at the version that the kit pins
            devDependencies: { 'json-schema-to-typescript': generatorVersion, ...svelteTools },
            dependencies: {
              'rigpack-js': `git+${repoUrl}#${commit}&path:packages/rigpack-js`,
              'rigpack-ui': `git+${repoUrl}#${commit}&path:packages/rigpack-ui`,
              svelte,
            },
          },
          null,
          2,
        )}\n`,
        'utf-8',
      );
      // the pnpm setting that lets the rigpack-js git dependency run its `prepare` build (pnpm 12 reads it from this file)
      const rigpackJs = `git+${repoUrl}#${commit}&path:packages/rigpack-js`;
      writeFileSync(path.join(product, 'pnpm-workspace.yaml'), `allowBuilds:\n  ${JSON.stringify(`rigpack-js@${rigpackJs}`)}: true\n`, 'utf-8');

      run('pnpm', ['install', '--offline', '--strict-peer-dependencies'], product);

      const installedJs = path.join(product, 'node_modules', 'rigpack-js');
      expect(existsSync(path.join(installedJs, 'dist', 'index.js'))).toBe(true);
      expect(existsSync(path.join(installedJs, 'wasm-pkg-test'))).toBe(false);
      // rigpack-ui's peer resolves to that same rigpack-js
      const installedUi = realpathSync(path.join(product, 'node_modules', 'rigpack-ui'));
      expect(realpathSync(path.join(path.dirname(installedUi), 'rigpack-js'))).toBe(realpathSync(installedJs));

      // the kit schema copy is byte-identical to its sources
      const kitCopy = path.join(installedJs, 'kit');
      expect(jsonFiles(path.join(kitCopy, 'schema'))).toEqual(jsonFiles(path.join(kitRoot, 'spec', 'schema')));
      for (const name of jsonFiles(path.join(kitCopy, 'schema'))) {
        expect(readFileSync(path.join(kitCopy, 'schema', name)).equals(readFileSync(path.join(kitRoot, 'spec', 'schema', name))), name).toBe(true);
      }
      expect(readFileSync(path.join(kitCopy, 'binding_api.json')).equals(readFileSync(path.join(kitRoot, 'spec', 'dictionary', 'binding_api.json')))).toBe(true);

      // ---- the product's crate: a standalone copy of the test product's, built from the kit's manifests --------------------
      const crate = path.join(product, 'wasm');
      mkdirSync(path.join(crate, 'src'), { recursive: true });
      const source = path.join(checkout, 'products', 'testkit', 'wasm');
      cpSync(path.join(source, 'src'), path.join(crate, 'src'), { recursive: true });
      const workspaceManifest = readFileSync(path.join(checkout, 'Cargo.toml'), 'utf-8');
      const workspacePackage = tomlSection(workspaceManifest, 'workspace.package');
      const pinned = tomlString(tomlSection(workspaceManifest, 'workspace.dependencies'), 'wasm-bindgen');
      let manifest = readFileSync(path.join(source, 'Cargo.toml'), 'utf-8');
      for (const key of ['version', 'edition', 'license']) {
        manifest = manifest.replace(`${key}.workspace = true`, `${key} = "${tomlString(workspacePackage, key)}"`);
      }
      manifest = manifest.replace(/path = "((?:\.\.\/)+)([^"]*)"/g, (_all, _up: string, rest: string) => `path = "${forward(path.join(checkout, rest))}"`);
      manifest = manifest.replace('wasm-bindgen.workspace = true', `wasm-bindgen = "${pinned}"`);
      writeFileSync(path.join(crate, 'Cargo.toml'), `${manifest.trimEnd()}\n\n[workspace]\n`, 'utf-8');
      cpSync(path.join(checkout, 'Cargo.lock'), path.join(crate, 'Cargo.lock'));
      cpSync(path.join(checkout, 'rust-toolchain.toml'), path.join(product, 'rust-toolchain.toml'));
      cpSync(path.join(checkout, 'rust-toolchain.toml'), path.join(crate, 'rust-toolchain.toml'));

      // the module goes to a directory of the product; nothing under node_modules changes
      const cargoEnvironment = {
        CARGO_NET_OFFLINE: 'true',
        CARGO_TARGET_DIR: path.join(kitRoot, 'target', 'rigpack-js-product-test'),
      };
      const before = [...snapshot(realpathSync(installedJs)), ...snapshot(installedUi)];
      const moduleDir = path.join(product, 'module');
      run('pnpm', ['exec', 'rigpack-build-wasm', crate, '--out-dir', moduleDir], product, cargoEnvironment);
      for (const file of ['rigpack_wasm.js', 'rigpack_wasm.d.ts', 'rigpack_wasm_bg.wasm', 'rigpack_wasm_bg.wasm.d.ts']) {
        expect(existsSync(path.join(moduleDir, file)), file).toBe(true);
      }
      expect(existsSync(path.join(moduleDir, '.gitignore'))).toBe(false);
      expect([...snapshot(realpathSync(installedJs)), ...snapshot(installedUi)]).toEqual(before);

      // ---- a smoke script: the product's glue, handed over through initRigpack ---------------------------------------------
      writeFileSync(
        path.join(product, 'smoke.mjs'),
        [
          "import { readFileSync } from 'node:fs';",
          "import * as glue from './module/rigpack_wasm.js';",
          "import { initRigpack, specVersion } from 'rigpack-js';",
          "await initRigpack(glue, readFileSync(new URL('./module/rigpack_wasm_bg.wasm', import.meta.url)));",
          'console.log(JSON.stringify(specVersion()));',
          '',
        ].join('\n'),
        'utf-8',
      );
      const answer = run('node', ['smoke.mjs'], product).trim();
      expect(JSON.parse(answer)).toEqual(JSON.parse(JSON.stringify(specVersion())));

      // ---- the types of a synthetic product schema that references a kit schema by its id -----------------------------------
      mkdirSync(path.join(product, 'schemas'));
      writeFileSync(
        path.join(product, 'schemas', 'thing.schema.json'),
        `${JSON.stringify({
          $schema: 'https://json-schema.org/draft/2020-12/schema',
          $id: 'https://product.invalid/schema/thing.schema.json',
          title: 'Thing',
          type: 'object',
          required: ['name'],
          properties: {
            name: { type: 'string' },
            facts: { $ref: 'https://rigpack.invalid/spec/schema/info.schema.json' },
          },
        })}\n`,
        'utf-8',
      );
      writeFileSync(
        path.join(product, 'types.config.json'),
        `${JSON.stringify({
          schemaDir: 'schemas',
          outDir: 'generated',
          schemaIdPrefix: 'https://product.invalid/schema/',
          schemas: [{ file: 'thing.schema.json', name: 'Thing', out: 'thing.ts' }],
        })}\n`,
        'utf-8',
      );
      run('pnpm', ['exec', 'rigpack-gen-types', '--config', 'types.config.json'], product);
      const generated = readFileSync(path.join(product, 'generated', 'thing.ts'), 'utf-8');
      expect(generated).toMatch(/export interface Thing\b/);
      expect(generated).toMatch(/export interface TheJSONFormOfTheFactsOfAFileInfo\b/);

      // ---- the product's own Svelte shell: it mounts both shells of the kit with its tasks, labels, host storage, a navigation
      // entry, a product view and a second token theme. It is type-checked with svelte-check and built with Vite. -----------
      writeProductShell(product);
      const checked = run('pnpm', ['exec', 'svelte-check', '--tsconfig', './tsconfig.json', '--fail-on-warnings'], product);
      expect(checked).toMatch(/0 errors and 0 warnings/);
      run('pnpm', ['exec', 'vite', 'build'], product);
      const assets = path.join(product, 'dist', 'assets');
      const bundles = readdirSync(assets).filter((n) => n.endsWith('.js'));
      expect(bundles.length).toBeGreaterThan(0);
      expect(bundles.some((n) => readFileSync(path.join(assets, n), 'utf-8').includes(VIEW_LABEL))).toBe(true);
    },
    TIMEOUT,
  );
});
