#!/usr/bin/env node
// Builds a product's wasm crate with wasm-pack (target `web`: one ES module that runs in browsers and, with the bytes
// handed to initRigpack(), in Node; see src/wasm.ts) under the name rigpack_wasm. It is the package bin `rigpack-build-wasm`.
//
// Usage: rigpack-build-wasm <crate> [--out-dir <dir>] [--test-out-dir <dir>]
//
// The module goes to `--out-dir` (relative paths resolve against the current directory); without it, to wasm-pkg/ of this
// package (`pnpm run gen:wasm` does that for the test product). The module with the crate's `fake-radios` feature (fake
// stream and packet radios, SPEC R16, ADR 0028) is built only with `--test-out-dir`, and only into that directory.
//
// The crate is the product's: it holds the static Kit and hands it to rigpack-wasm (ADR 0025, ADR 0036). There is no
// optimisation step here (the crate's manifest turns wasm-pack's own optimiser off: it would download an unpinned tool).
// wasm-pack and the rustup target wasm32-unknown-unknown are the product's pinned dev tools (tools/build_deps.json,
// docs/DEVELOPMENT.md).
import { rm } from 'node:fs/promises';
import { spawnSync } from 'node:child_process';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { USAGE, parseBuildArguments } from './build-wasm-args.mjs';

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const parsed = parseBuildArguments(process.argv.slice(2), process.cwd());

if (parsed.error !== undefined) {
  console.error(`${parsed.error}\n${USAGE}`);
  process.exit(2);
}

const { crate, testOutDir } = parsed;
const out = parsed.outDir ?? path.join(root, 'wasm-pkg');

function build(outDir, extra) {
  const args = ['build', crate, '--target', 'web', '--release', '--no-pack', '--out-dir', outDir, '--out-name', 'rigpack_wasm', ...extra];
  const run = spawnSync('wasm-pack', args, { stdio: 'inherit', shell: process.platform === 'win32' });
  if (run.error) {
    console.error(`could not run wasm-pack (${run.error.message}); install the pinned dev tools: uv run tools/install_dev_tools.py`);
    process.exit(1);
  }
  if (run.status !== 0) process.exit(run.status ?? 1);
  // wasm-pack drops a .gitignore into its output directory; the module is the product's to track or ignore
  return rm(path.join(outDir, '.gitignore'), { force: true });
}

await build(out, []);
if (testOutDir !== undefined) await build(testOutDir, ['--', '--features', 'fake-radios']);
