// Binds the normal module (wasm-pkg/, built by `pnpm build`) to the package's source through `initRigpack`: the one shared
// setup of the tests that run the real module. Importing this file is the setup; it fails when the module is not built.
import { readFileSync } from 'node:fs';
import * as glue from '../../wasm-pkg/rigpack_wasm.js';
import { initRigpack } from '../../src/index.js';

await initRigpack(glue, readFileSync(new URL('../../wasm-pkg/rigpack_wasm_bg.wasm', import.meta.url)));
