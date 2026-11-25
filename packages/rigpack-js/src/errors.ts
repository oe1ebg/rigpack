import { ERROR_KINDS, type RigpackErrorKind } from './generated/contract.js';

export { ERROR_KINDS };
export type { RigpackErrorKind };

export interface RigpackErrorDetails {
  /** Byte offset of a parse error. */
  offset?: number | undefined;
  /** Region key of a parse error. */
  region?: string | undefined;
  /** The stable code of a driver error (`kind` `driver`), as the session core names it. */
  code?: string | undefined;
  /** The exit code the shared table of rigpack-io gives that driver code (3 read-back differs, 4 refused, else 1). */
  exitCode?: number | undefined;
}

/**
 * The one error type of the package. `kind` says what went wrong, as the core names it; check findings are data, not
 * errors. The kinds are the `error_kinds` of `spec/dictionary/binding_api.json` (the Python package has the same list):
 * `parse` (with `offset` and `region`), `unknown_format`, `spec`, `document`, `field_type`, `unsupported`, `request`
 * (a call that cannot be served as asked: a wrong argument, an unknown name or option), `json`, `refused` (a built file
 * whose own check found errors, not forced) and `internal` (the module failed in a way that is not an error of the core).
 * `transport` (a transport could not be used) and `driver` (the session core ended with a driver error, whose stable
 * code is `code`) belong to the radio layer.
 */
export class RigpackError extends Error {
  readonly kind: RigpackErrorKind;
  readonly offset: number | undefined;
  readonly region: string | undefined;
  /** The code of a driver error (for example `backup-dir-missing`), else undefined. */
  readonly code: string | undefined;
  /** The exit code of a driver error from the shared table of the core, else undefined. */
  readonly exitCode: number | undefined;

  constructor(kind: RigpackErrorKind, message: string, details: RigpackErrorDetails = {}) {
    super(message);
    this.name = 'RigpackError';
    this.kind = kind;
    this.offset = details.offset;
    this.region = details.region;
    this.code = details.code;
    this.exitCode = details.exitCode;
  }
}

const KINDS: ReadonlySet<string> = new Set<string>(ERROR_KINDS);

/** Turn whatever the WebAssembly module threw into a [[RigpackError]]. */
export function toRigpackError(thrown: unknown): RigpackError {
  if (thrown instanceof RigpackError) return thrown;
  if (typeof thrown === 'object' && thrown !== null) {
    const t = thrown as { kind?: unknown; message?: unknown; offset?: unknown; region?: unknown };
    if (typeof t.kind === 'string' && KINDS.has(t.kind) && typeof t.message === 'string') {
      return new RigpackError(t.kind as RigpackErrorKind, t.message, {
        offset: typeof t.offset === 'number' ? t.offset : undefined,
        region: typeof t.region === 'string' ? t.region : undefined,
        code: typeof (thrown as { code?: unknown }).code === 'string' ? (thrown as { code: string }).code : undefined,
      });
    }
  }
  // a trap of the module (unreachable, a Rust panic, out of memory) or a JavaScript error: not an error of the core. After
  // a trap the module may be unusable.
  const message = thrown instanceof Error ? thrown.message : String(thrown);
  return new RigpackError('internal', message);
}

/** Run `f`, mapping what it throws to [[RigpackError]]. */
export function guard<T>(f: () => T): T {
  try {
    return f();
  } catch (e) {
    throw toRigpackError(e);
  }
}
