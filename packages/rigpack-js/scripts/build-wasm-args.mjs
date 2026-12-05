// The command line of rigpack-build-wasm (scripts/build-wasm.mjs), as a pure function so that it can be tested.
import path from 'node:path';

export const USAGE = 'usage: rigpack-build-wasm <crate> [--out-dir <dir>] [--test-out-dir <dir>]';

/**
 * Parse the arguments after the script name. Relative paths resolve against `cwd`. Returns `{ crate, outDir, testOutDir }`
 * (the options are undefined when not given) or `{ error }` with the reason; the caller prints the usage and exits with 2.
 */
export function parseBuildArguments(argv, cwd) {
  let crate;
  let outDir;
  let testOutDir;
  for (let i = 0; i < argv.length; i += 1) {
    const arg = argv[i];
    if (arg === '--out-dir' || arg === '--test-out-dir') {
      const value = argv[i + 1];
      if (value === undefined || value === '' || value.startsWith('--')) return { error: `${arg} needs a directory` };
      i += 1;
      if (arg === '--out-dir') outDir = path.resolve(cwd, value);
      else testOutDir = path.resolve(cwd, value);
    } else if (arg.startsWith('--')) {
      return { error: `unknown option ${arg}` };
    } else if (crate === undefined && arg !== '') {
      crate = path.resolve(cwd, arg);
    } else {
      return { error: `unexpected argument ${JSON.stringify(arg)}` };
    }
  }
  if (crate === undefined) return { error: 'the crate directory is missing' };
  return { crate, outDir, testOutDir };
}
