// Errors of rigpack-js are data for the UI: it shows them, it does not crash on them. rigpack-js is imported for types only
// (the host owns the module), so a `RigpackError` is recognised by its name.

/** A result that carries its error as text instead of throwing. */
export type Outcome<T> = { ok: true; value: T } | { ok: false; error: string; kind?: string };

interface ErrorLike {
  name: string;
  message: string;
  kind?: unknown;
  offset?: unknown;
  region?: unknown;
}

export function isRigpackError(e: unknown): e is Error & ErrorLike {
  return e instanceof Error && e.name === 'RigpackError';
}

/** A short, human text for anything thrown by a call of the API object. A parse error says where. */
export function describeError(e: unknown): string {
  if (isRigpackError(e)) {
    const at = typeof e.offset === 'number' ? ` (at offset ${e.offset}${typeof e.region === 'string' && e.region ? `, ${e.region}` : ''})` : '';
    return `${e.message}${at}`;
  }
  if (e instanceof Error) return e.message;
  return String(e);
}

/** Run a call and turn a throw into an {@link Outcome}. */
export function attempt<T>(fn: () => T): Outcome<T> {
  try {
    return { ok: true, value: fn() };
  } catch (e) {
    const kind = isRigpackError(e) && typeof e.kind === 'string' ? e.kind : undefined;
    return kind === undefined ? { ok: false, error: describeError(e) } : { ok: false, error: describeError(e), kind };
  }
}

/** Await a call and turn a rejection into an {@link Outcome}. */
export async function attemptAsync<T>(fn: () => Promise<T>): Promise<Outcome<T>> {
  try {
    return { ok: true, value: await fn() };
  } catch (e) {
    const kind = isRigpackError(e) && typeof e.kind === 'string' ? e.kind : undefined;
    return kind === undefined ? { ok: false, error: describeError(e) } : { ok: false, error: describeError(e), kind };
  }
}

/** The stable code of a driver error of the session core (for example `plan-differs`), or `undefined` for any other throw. */
export function driverCode(e: unknown): string | undefined {
  if (!isRigpackError(e)) return undefined;
  const code = (e as { code?: unknown }).code;
  return typeof code === 'string' && code !== '' ? code : undefined;
}
