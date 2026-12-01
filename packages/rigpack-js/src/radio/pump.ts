// The async pump (SPEC R12, G3, R10; ADR 0028): it drives one session of the Rust core (identify, read or write) over one
// transport. It answers each step with exactly one event and holds no rule: it checks no identity, size, code, gate or
// folder rule; every decision comes from the core's end. A transport exception becomes a failed or disconnected event for
// the core; it is never thrown past the core. The transport is closed in all cases. A driver end error is thrown as a
// `RigpackError` of kind `driver` with the driver's code.
import { RigpackError, toRigpackError } from '../errors.js';
import type { BackupTarget } from './backup.js';
import { issueFrame, issueVendor } from './frame.js';
import { TransportFailure, failureOf } from './transport.js';
import type { Control, MappedRequest, RadioLink, Transport } from './transport.js';

/** How far a session is, as the core's progress step reports it. */
export interface Progress {
  session: string;
  step: string;
  done: number;
  total: number;
}

/** A step of the core as the module returns it. */
export type StepOut =
  | { kind: 'folder'; path: string }
  | { kind: 'open'; receive: number | null }
  | { kind: 'sleep'; ms: number }
  | { kind: 'clock' }
  | { kind: 'send'; notBefore: number; path: string; bytes: Uint8Array }
  | { kind: 'receive'; deadline: number }
  | { kind: 'map'; control: Control }
  | { kind: 'control'; control: Control }
  | {
      kind: 'vendor';
      direction: 'in' | 'out';
      request: number;
      value: number;
      index: number;
      path: string;
      length?: number;
      bytes?: Uint8Array;
    }
  | { kind: 'store'; path: string; bytes: Uint8Array }
  | ({ kind: 'progress' } & Progress);

/** The end of a session as the module returns it. */
export type EndOut =
  | { kind: 'end'; ok: true; result: Record<string, unknown>; image?: Uint8Array }
  | { kind: 'end'; ok: false; error: { code: string; message: string }; exit?: number };

/** What of the module's `Session` the pump uses. */
export interface SessionLike {
  start(): StepOut | EndOut;
  step(event: Record<string, unknown>): StepOut | EndOut;
  free?(): void;
}

export interface PumpOptions {
  /** How the radio is reached, from `radios()`. */
  link: RadioLink;
  /** Where the folder and store steps go. */
  backup: BackupTarget;
  /** Wait this many milliseconds; default: a timer. */
  sleep?: (ms: number) => Promise<void>;
  /** Told of each progress step; it changes nothing that is sent. */
  onProgress?: (progress: Progress) => void;
  /**
   * An interrupt (ADR 0033 WP14): while it is aborted, the pump answers a progress step with `interrupted` instead of
   * `noted`. It never stops pumping, closes nothing early and sends nothing: the core ends the run at that step, with
   * the driver error `interrupted` (after the leave frame, once the radio's mode was entered).
   */
  signal?: AbortSignal;
}

/** What a successful end carries. */
export interface PumpResult {
  result: Record<string, unknown>;
  image?: Uint8Array;
}

const timer = (ms: number): Promise<void> => new Promise((resolve) => setTimeout(resolve, Math.max(0, ms)));

type Event = Record<string, unknown>;

/** The event that reports a failure of the transport. */
function failed(e: unknown, operation: string): Event {
  const f = failureOf(e, operation);
  if (f.reason === 'disconnected') return { kind: 'disconnected' };
  return { kind: 'failed', reason: f.reason, message: f.message, operation: f.operation ?? operation };
}

function mapped(list: MappedRequest[]): Event {
  return { kind: 'requests', requests: list };
}

/** Drive `session` over `transport` until the core ends. */
export async function pump(session: SessionLike, transport: Transport, options: PumpOptions): Promise<PumpResult> {
  const sleep = options.sleep ?? timer;
  const answer = async (step: StepOut): Promise<Event> => {
    switch (step.kind) {
      case 'folder':
        return { kind: 'folder', usable: await options.backup.folder(step.path) };
      case 'open':
        try {
          await transport.open(options.link, step.receive);
          return { kind: 'opened' };
        } catch (e) {
          return failed(e, 'open');
        }
      case 'sleep':
        await sleep(step.ms);
        return { kind: 'slept' };
      case 'clock':
        return { kind: 'tick', now: transport.now() };
      case 'send':
        try {
          const wait = step.notBefore - transport.now();
          if (wait > 0) await sleep(wait);
          await transport.send(issueFrame(step.bytes));
          return { kind: 'sent', now: transport.now() };
        } catch (e) {
          return failed(e, 'write');
        }
      case 'receive':
        try {
          const bytes = await transport.receive(step.deadline);
          return { kind: 'received', bytes, now: transport.now() };
        } catch (e) {
          return failed(e, 'read');
        }
      case 'map':
        try {
          return mapped(transport.vendorRequests(step.control));
        } catch (e) {
          return failed(e, 'map');
        }
      case 'control':
        try {
          await transport.apply(step.control);
          return { kind: 'applied' };
        } catch (e) {
          return failed(e, 'control');
        }
      case 'vendor':
        try {
          await transport.vendor(
            issueVendor({
              direction: step.direction,
              request: step.request,
              value: step.value,
              index: step.index,
              ...(step.length === undefined ? {} : { length: step.length }),
              ...(step.bytes === undefined ? {} : { data: step.bytes }),
            }),
          );
          return { kind: 'applied' };
        } catch (e) {
          return failed(e, 'vendor');
        }
      case 'store': {
        const stored = await options.backup.store(step.path, step.bytes);
        return stored.kind === 'stored'
          ? { kind: 'stored' }
          : { kind: 'storeFailed', reason: stored.kind, message: stored.message };
      }
      case 'progress':
        try {
          options.onProgress?.({ session: step.session, step: step.step, done: step.done, total: step.total });
        } catch {
          // a progress callback that throws changes nothing that is sent
        }
        return { kind: options.signal?.aborted === true ? 'interrupted' : 'noted' };
    }
  };

  try {
    let out = session.start();
    for (;;) {
      if (out.kind === 'end') {
        if (out.ok) return out.image === undefined ? { result: out.result } : { result: out.result, image: out.image };
        throw new RigpackError('driver', out.error.message, {
          code: out.error.code,
          exitCode: typeof out.exit === 'number' ? out.exit : undefined,
        });
      }
      out = session.step(await answer(out));
    }
  } catch (e) {
    throw toRigpackError(e);
  } finally {
    try {
      await transport.close();
    } catch {
      // a transport that cannot close has nothing more to say
    }
    session.free?.();
  }
}

export { TransportFailure };
