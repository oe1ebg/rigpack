// The WebAssembly module of the product (ADR 0025, ADR 0036). The package carries no module: a product builds its own crate
// (rigpack-build-wasm) into a directory it owns and hands the generated glue to `initRigpack` once. Importing the package
// loads nothing and reads no file. Every function of the package runs on the module bound here; before `initRigpack` has
// finished each one throws a `RigpackError` of kind `internal` that names `initRigpack`.
import { RigpackError } from './errors.js';

type Fn = (...args: unknown[]) => unknown;

/** What of the generated glue module the package uses: the file functions, the radio functions and the class Session. */
export interface WasmModule {
  build: Fn;
  channelLists: Fn;
  channelsAdd: Fn;
  channelsDelete: Fn;
  channelsDuplicate: Fn;
  channelsGet: Fn;
  channelsMove: Fn;
  channelsSet: Fn;
  channelsSetMany: Fn;
  check: Fn;
  classifyPorts: Fn;
  commandDescribe: Fn;
  convert: Fn;
  defaultBackupDir: Fn;
  detect: Fn;
  dictLookup: Fn;
  dictSearch: Fn;
  diff: Fn;
  documentFromYaml: Fn;
  documentSchema: Fn;
  documentToYaml: Fn;
  dump: Fn;
  exportDocument: Fn;
  identify: Fn;
  info: Fn;
  linkSettings: Fn;
  radios: Fn;
  read: Fn;
  regions: Fn;
  settingsGet: Fn;
  settingsSet: Fn;
  specVersion: Fn;
  validateDocument: Fn;
  write: Fn;
  Session: unknown;
}

/** The argument of the glue's init function: where the module's bytes come from. */
export interface InitArgument {
  module_or_path: unknown;
}

/** The glue that `wasm-pack build --target web` generates (`rigpack_wasm.js`), as a module namespace. */
export interface RigpackGlue {
  // a method, so that the generated, more specific parameter type is accepted
  default(init?: InitArgument): Promise<unknown>;
}

interface State {
  glue: RigpackGlue;
  ready: boolean;
  promise: Promise<void>;
}

let state: State | undefined;

const NOT_INITIALISED =
  'rigpack-js is not initialised: call initRigpack(glue, source) with the glue of the product\'s WebAssembly module first';

/** The module that `initRigpack` bound, or a `RigpackError` of kind `internal` before it has finished. */
export function boundModule(): WasmModule {
  if (state === undefined || !state.ready) throw new RigpackError('internal', NOT_INITIALISED);
  return state.glue as unknown as WasmModule;
}

/**
 * Bind the WebAssembly module of the product. `glue` is the module namespace of the generated `rigpack_wasm.js`; `source`
 * is where the module's bytes come from (a `Uint8Array` or `Response` in Node or a browser, a URL in a browser); without it
 * the glue's own default location is used (a browser, or a bundler that understands `new URL(..., import.meta.url)`).
 * The module is bound once: the same glue again resolves without a second init, a different one is refused.
 * The function takes no pack, spec or rule: the product's module has them compiled in.
 */
export function initRigpack(glue: RigpackGlue, source?: unknown): Promise<void> {
  if (state !== undefined) {
    if (state.glue === glue) return state.promise;
    return Promise.reject(
      new RigpackError('request', 'initRigpack: a different WebAssembly module is already bound; the module is bound once'),
    );
  }
  if (typeof glue !== 'object' || glue === null || typeof glue.default !== 'function') {
    return Promise.reject(new RigpackError('request', 'initRigpack: glue must be the module of the generated rigpack_wasm.js'));
  }
  const argument = source === undefined ? undefined : { module_or_path: source };
  const claimed: State = {
    glue,
    ready: false,
    promise: Promise.resolve(),
  };
  claimed.promise = (async () => {
    try {
      await (argument === undefined ? glue.default() : glue.default(argument));
      claimed.ready = true;
    } catch (e) {
      // a failed init binds nothing: the product may try again
      if (state === claimed) state = undefined;
      throw e instanceof RigpackError ? e : new RigpackError('internal', `initRigpack: ${e instanceof Error ? e.message : String(e)}`);
    }
  })();
  state = claimed;
  return claimed.promise;
}

/** The bound module, looked up on each use. */
export const wasm: WasmModule = new Proxy({} as WasmModule, {
  get: (_target, property) => (boundModule() as unknown as Record<string | symbol, unknown>)[property],
  has: (_target, property) => property in (boundModule() as unknown as object),
});
