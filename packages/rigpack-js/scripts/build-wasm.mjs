// Builds a product's wasm crate with wasm-pack (target `web`: one ES module that runs in browsers and, with the bytes
// handed to init(), in Node; see src/wasm.ts) into wasm-pkg/ under the name rigpack_wasm.
//
// Usage: node scripts/build-wasm.mjs <product crate directory>   (`pnpm run gen:wasm` passes the test product's)
//
// The crate is the product's: it holds the static Kit and hands it to rigpack-wasm (ADR 0025). A product in another
// repository runs this script on its own crate. There is no second variant and no optimisation step here (the crate's manifest
// turns wasm-pack's own optimiser off: it would download an unpinned tool). wasm-pack and the rustup target
// wasm32-unknown-unknown are pinned dev tools (tools/build_deps.json, docs/DEVELOPMENT.md).
import { rm } from 'node:fs/promises';
import { spawnSync } from 'node:child_process';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const argument = process.argv[2];

if (argument === undefined || argument === '') {
  console.error('usage: node scripts/build-wasm.mjs <product crate directory>');
  process.exit(2);
}

const crate = path.resolve(process.cwd(), argument);
const out = path.join(root, 'wasm-pkg');
const args = ['build', crate, '--target', 'web', '--release', '--no-pack', '--out-dir', out, '--out-name', 'rigpack_wasm'];
const run = spawnSync('wasm-pack', args, { stdio: 'inherit', shell: process.platform === 'win32' });
if (run.error) {
  console.error(`could not run wasm-pack (${run.error.message}); install the pinned dev tools: uv run tools/install_dev_tools.py`);
  process.exit(1);
}
if (run.status !== 0) process.exit(run.status ?? 1);
// wasm-pack drops a .gitignore into its output directory; the repository's own ignores wasm-pkg/
await rm(path.join(out, '.gitignore'), { force: true });

// The test module (SPEC R16, ADR 0028): the same crate with its `fake-radios` feature, which adds fake stream and packet
// radios. It goes to wasm-pkg-test/, which is git-ignored and not in the package's `files` list; the normal module has no
// fake. The tests import it from there.
const testOut = path.join(root, 'wasm-pkg-test');
const testArgs = ['build', crate, '--target', 'web', '--release', '--no-pack', '--out-dir', testOut, '--out-name', 'rigpack_wasm', '--', '--features', 'fake-radios'];
const testRun = spawnSync('wasm-pack', testArgs, { stdio: 'inherit', shell: process.platform === 'win32' });
if (testRun.status !== 0) process.exit(testRun.status ?? 1);
await rm(path.join(testOut, '.gitignore'), { force: true });
