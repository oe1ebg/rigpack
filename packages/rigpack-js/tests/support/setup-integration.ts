// The setup file of the integration tier: the normal module is bound through `initRigpack` before any test runs, for the
// built package (imported by its name, so dist/) and for the source (some tests import src/ for the radio API).
import { readFileSync } from 'node:fs';
import * as glue from '../../wasm-pkg/rigpack_wasm.js';
import { initRigpack as initBuilt } from 'rigpack-js';
import { initRigpack as initSource } from '../../src/index.js';

const bytes = readFileSync(new URL('../../wasm-pkg/rigpack_wasm_bg.wasm', import.meta.url));
await initBuilt(glue, bytes);
await initSource(glue, bytes);
