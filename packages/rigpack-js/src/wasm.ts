// Loads the WebAssembly module once, when the package is imported (top-level await): in a browser (or any bundler
// that understands `new URL(..., import.meta.url)`) wasm-bindgen fetches the module next to its glue; in Node the bytes
// are read from disk and handed over. Nothing else in the package touches the module before this has finished.
import type * as NodeFs from 'node:fs/promises';
import init, * as bindings from '../wasm-pkg/rigpack_wasm.js';

const isNode =
  typeof process !== 'undefined' && typeof process.versions === 'object' && typeof process.versions.node === 'string';

/* c8 ignore start -- the browser branch has no test in this tier */
if (isNode) {
  // a variable specifier keeps bundlers for browsers from trying to resolve the Node module
  const fs = 'node:fs/promises';
  const { readFile } = (await import(/* @vite-ignore */ /* webpackIgnore: true */ fs)) as typeof NodeFs;
  // the file name is built at run time so that a bundler does not take this `new URL` for an asset and embed the module a
  // second time (the browser branch below names it literally, in the wasm-bindgen glue, which is the one a bundle needs)
  const wasmPath = ['..', 'wasm-pkg', ['rigpack_wasm_bg', 'wasm'].join('.')].join('/');
  const bytes = await readFile(new URL(wasmPath, import.meta.url));
  await init({ module_or_path: bytes });
} else {
  await init();
}
/* c8 ignore stop */

export const wasm = bindings;
