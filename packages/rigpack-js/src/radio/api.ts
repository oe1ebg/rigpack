// The radio API of the package (SPEC R12, R10, G3; ADR 0028 steps 2 and 3): `identify`, `read` and `write` over a transport.
// Each call makes a session of the Rust core and runs the pump over it. There is no live get or set or capture here, and
// no function takes bytes to send (`write` takes the image, the core's input file): a transport sends only what the pump
// takes from a send step of the core.
import { RigpackError, guard } from '../errors.js';
import type { MachineResult } from '../generated/machine_results.js';
import { boundModule } from '../wasm.js';
import { handleTarget, nodeTarget, refusedTarget } from './backup.js';
import type { BackupTarget, DirectoryHandleLike } from './backup.js';
import { pump } from './pump.js';
import type { Progress, SessionLike } from './pump.js';
import type { RadioInfo, Transport } from './transport.js';
import { requestBluetoothDeviceFor } from './webbluetooth.js';
import type { WebBluetoothDeviceLike } from './webbluetooth.js';
import { requestUsbDeviceFor } from './webusb.js';
import type { WebUsbDeviceLike } from './webusb.js';

export type IdentifyResult = Extract<MachineResult, { kind: 'identify' }>;
export type ReadResult = Extract<MachineResult, { kind: 'read' }> & { image: Uint8Array };

/** The variables that locate the user's data folder (and nothing else): `HOME`, `XDG_DATA_HOME` and `APPDATA`. */
export interface BackupEnvironment {
  HOME?: string | undefined;
  XDG_DATA_HOME?: string | undefined;
  APPDATA?: string | undefined;
}

/**
 * Where a read's full backup goes. In Node: `dir`, or without it the product's default folder (ADR 0022). In a browser:
 * `handle`, a `FileSystemDirectoryHandle` the user granted with readwrite permission (not in the origin-private file
 * system). Every other target (`indexedDb`, `cache`, `download`, an OPFS handle, none) is refused: the core ends with
 * `backup-dir-missing` before anything is opened. `platform` and `env` replace `process.platform` and `process.env` for the
 * default folder (they select nothing but where the backup goes).
 */
export interface BackupOption {
  dir?: string;
  handle?: DirectoryHandleLike;
  indexedDb?: unknown;
  cache?: unknown;
  download?: unknown;
  platform?: string;
  env?: BackupEnvironment;
}

export interface IdentifyOptions {
  /** The id of a radio of the product (see [[radios]]). */
  radio: string;
  transport: Transport;
  /**
   * Interrupt the run. While the signal is aborted, the pump answers each progress step of the core with `interrupted`;
   * the core ends the run with the driver error `interrupted`, sends the radio's declared leave frame once if the
   * radio's mode was entered, and returns no identity. A signal that is already aborted takes effect at the first
   * progress step. Without it nothing changes.
   */
  signal?: AbortSignal;
}

export interface ReadOptions {
  radio: string;
  /** The model code whose image to read. */
  model: string;
  /** How the read runs: `plan` (the default), `radio-started`, `grown`, `prepared` or `prepared-announced`. Another text is a request error. */
  mode?: 'plan' | 'radio-started' | 'grown' | 'prepared' | 'prepared-announced';
  /**
   * The secret of this run only (ADR 0040 WP-A4), a string: for a product whose unlock entry covers the radio. It is
   * checked by the core before anything opens (`secret-missing` without it where the slot is required, `secret-invalid`
   * for the wrong length or encoding), used only to fill the declared unlock field, and dropped when the run ends. It is
   * never part of a result, an event or an error, and nothing is remembered for a later run. A value that is not a
   * string is a `request` error before any session is created. It widens no gate.
   */
  secret?: string;
  transport: Transport;
  backup?: BackupOption;
  /** Told of the plain progress of the read; it changes nothing that is sent. */
  onProgress?: (progress: Progress) => void;
  /**
   * Interrupt the run (ADR 0033 WP14). While the signal is aborted, the pump answers each progress step of the core with
   * `interrupted`; the core ends the run with the driver error `interrupted` (exit code 1), sends the radio's declared
   * leave frame once if the radio's mode was entered, and runs no read-back. Nothing else is sent, and the transport is
   * closed. A signal that is already aborted takes effect at the first progress step. Without it nothing changes.
   */
  signal?: AbortSignal;
}

export type WriteResult = Extract<MachineResult, { kind: 'dry-run' | 'written' | 'unchanged' }>;

export interface WriteOptions {
  radio: string;
  /** The image to write: the core's input file. It is checked by the core, not here. */
  image: Uint8Array;
  transport: Transport;
  /** A live write needs exactly the boolean `true`. Anything else is a dry run. */
  live?: boolean;
  /**
   * The secret of this run only (ADR 0040 WP-A4), a string: for a product whose unlock entry covers the radio. It is
   * checked by the core before anything opens (`secret-missing` without it where the slot is required, `secret-invalid`
   * for the wrong length or encoding), used only to fill the declared unlock field, and dropped when the run ends. It is
   * never part of a result, an event or an error, and nothing is remembered for a later run. A value that is not a
   * string is a `request` error before any session is created. It widens no gate.
   */
  secret?: string;

  /** Where the full backup goes (same rules as [[ReadOptions]]); a live write is refused without a usable target. */
  backup?: BackupOption;
  /** Write every write block of the plan (the core's `all_blocks`); exactly `true` counts. */
  allBlocks?: boolean;
  /**
   * Confirm, for this write only, that the radio may be a variant of the image's model that the product declares (the
   * dry run lists them in `variants`). Exactly `true` confirms; any other value, such as the string `'true'`, does
   * not. Nothing is stored: a second write needs its own confirmation.
   */
  confirmVariant?: boolean;
  /**
   * Allow, for this write only, a model that the product lists but has not verified (P43). Exactly `true` allows; any
   * other value does not. Without it such a write ends with the driver error `model-unverified` after the backup read.
   * A model the product does not list (`model-unknown`) and a model whose declared allowance is false
   * (`model-write-not-allowed`) stay refused. Nothing is stored: a second write needs its own flag.
   */
  allowUnverified?: boolean;
  /**
   * Write as a clone, for this write only (P44). Exactly `true` writes as a clone; any other value does not. The
   * product's radio-owned parts of the write kind `clone` are then taken from the radio's backup as well (the merge runs
   * after the model checks and before the policy check and the read-back). A product that declares no clone parts
   * refuses the option with the driver error `clone-not-declared`, also in a dry run. Nothing is stored.
   */
  clone?: boolean;
  /**
   * Allow, for this write only, an image whose secret bytes differ from the radio's privileged backup (P48). Exactly
   * `true` allows it; any other value does not. Without it such a write rejects with the driver error
   * `secret-differs` (exit code 4) after the privileged backup read, before the backup is saved and before any write
   * frame; the error names the secret view, the range and the region, never a byte value. The flag reaches only the
   * product's secret guard and the reports. Nothing is stored.
   */
  allowSecretChange?: boolean;
  /**
   * The operator values of this write only (P52): a record of slot key to a safe non-negative integer or a decimal
   * string, for a product that declares slots for the image's identity (the dry run lists them in `operator_values`
   * with the supplied values). They are checked before anything is opened: a missing required value rejects with the
   * driver error `operator-value-missing`, a value that is not a decimal unsigned integer or lies outside the declared
   * range with `operator-value-invalid`, a key the identity does not declare with `operator-value-unknown` (exit code
   * 2). A value is filled into the declared field of a frame the product's write set already admits; it is never a
   * permission. Nothing is stored or remembered for a later write.
   */
  operatorValues?: Record<string, number | string>;
  /**
   * The `plan_digest` of the dry run the user confirmed (ADR 0044 S2). A live write whose own plan has another digest
   * rejects with the driver error `plan-differs` before the transport is opened: no backup read, no file, no frame. A
   * dry run ignores it. It must be a string (anything else is a `request` error) and is never kept for a later write.
   */
  expectedPlan?: string;
  /**
   * There is no option for model compatibility (P45): the product declares, at compile time, which pairs of an image
   * model and a radio model a write accepts (write as is, or convert by a declared rule). The dry run lists them in
   * `compatibility`, and a written result names the outcome there. An undeclared pair ends with `model-mismatch`.
   */
  /**
   * The host name a live write lays into the image where the product declares one (schema 0.3.14). A value only: it
   * selects, moves or adds no position. A name that does not fit the declared size or encoding ends the write with
   * the driver error `generated-source-missing` (exit code 2) before any line opens; it is never truncated.
   */
  hostName?: string;
  /** The adapter address, as hex digits (`:` and `-` between bytes are ignored), for a product that declares one. A value only. */
  adapterAddress?: string;
  onProgress?: (progress: Progress) => void;
  /**
   * Interrupt the run (ADR 0033 WP14). While the signal is aborted, the pump answers each progress step of the core with
   * `interrupted`; the core ends the run with the driver error `interrupted` (exit code 1), sends the radio's declared
   * leave frame once if the radio's mode was entered, and runs no read-back. Nothing else is sent, and the transport is
   * closed. A signal that is already aborted takes effect at the first progress step. Without it nothing changes.
   */
  signal?: AbortSignal;
}

const isNode =
  typeof process !== 'undefined' && typeof process.versions === 'object' && typeof process.versions.node === 'string';

/** What of a WebAssembly module of a product the radio API uses (the normal module, or the test module with fakes). */
export interface RadioModule {
  radios(): unknown;
  identify(radio: string): SessionLike;
  read(radio: string, model: string, backupDir?: string, mode?: string, secret?: string): SessionLike;
  write(radio: string, image: Uint8Array, options: { live: boolean; backupDir?: string; allBlocks: boolean; confirmVariant?: boolean; allowUnverified?: boolean; clone?: boolean; allowSecretChange?: boolean; operatorValues?: Record<string, number | string>; hostName?: string; adapterAddress?: string; secret?: string; expectedPlan?: string }): SessionLike;
  defaultBackupDir(platform: string, home?: string, xdgDataHome?: string, appData?: string): string;
}

export interface RadioApi {
  radios(): RadioInfo[];
  identify(options: IdentifyOptions): Promise<IdentifyResult>;
  read(options: ReadOptions): Promise<ReadResult>;
  write(options: WriteOptions): Promise<WriteResult>;
  requestUsbDevice(radio: string): Promise<WebUsbDeviceLike>;
  requestBluetoothDevice(radio: string): Promise<WebBluetoothDeviceLike>;
}

/** The folder name for the core, and the target of its folder and store steps. */
function backupOf(
  m: RadioModule,
  option: BackupOption | undefined,
  node: boolean,
  create = true,
): { dir: string; target: BackupTarget } {
  const o = option ?? {};
  if (o.indexedDb !== undefined || o.cache !== undefined || o.download !== undefined) {
    return { dir: '', target: refusedTarget };
  }
  if (o.handle !== undefined) {
    return { dir: o.handle.name === '' ? 'backup' : o.handle.name, target: handleTarget(o.handle) };
  }
  if (!node) return { dir: '', target: refusedTarget };
  if (o.dir !== undefined) return { dir: o.dir, target: nodeTarget(undefined, create) };
  const env: BackupEnvironment = o.env ?? process.env;
  try {
    const dir = m.defaultBackupDir(o.platform ?? process.platform, env.HOME, env.XDG_DATA_HOME, env.APPDATA);
    return { dir, target: nodeTarget(undefined, create) };
  } catch {
    // an unresolvable default folder is a folder that is not usable: the core ends with backup-dir-missing
    return { dir: '', target: refusedTarget };
  }
}

/** The per-run secret of a read or write: a string, or none. Any other value is a request error before a session exists. */
function secretOf(secret: unknown): string | undefined {
  if (secret === undefined) return undefined;
  if (typeof secret !== 'string') throw new RigpackError('request', 'secret must be a string');
  return secret;
}

/** The confirmed plan of a write: a string, or none. Any other value is a request error before a session exists. */
function expectedPlanOf(expectedPlan: unknown): string | undefined {
  if (expectedPlan === undefined) return undefined;
  if (typeof expectedPlan !== 'string') throw new RigpackError('request', 'expectedPlan must be a string');
  return expectedPlan;
}

/** The radio API over one module. */
/** `node: false` answers as a browser does (no file system folder); default: whether this is Node. */
export function radioApi(m: RadioModule, environment: { node?: boolean } = {}): RadioApi {
  const node = environment.node ?? isNode;
  const radios = (): RadioInfo[] => guard(() => (m.radios() as { radios: RadioInfo[] }).radios);

  const radioOf = (id: unknown): RadioInfo => {
    if (typeof id !== 'string') throw new RigpackError('request', 'radio must be a string');
    const list = radios();
    const found = list.find((r) => r.id === id);
    if (found === undefined) {
      throw new RigpackError('request', `unknown radio ${JSON.stringify(id)}; this product has: ${list.map((r) => r.id).join(', ')}`);
    }
    return found;
  };

  const checkTransport = (radio: RadioInfo, transport: Transport): void => {
    const kind = typeof transport === 'object' && transport !== null ? transport.kind : undefined;
    if (kind !== 'stream' && kind !== 'packet') throw new RigpackError('request', 'transport is not a transport');
    if (kind !== radio.link.kind) {
      throw new RigpackError(
        'request',
        `radio ${radio.id} is reached over a ${radio.link.kind} link; this transport is a ${kind} transport`,
      );
    }
  };

  return {
    radios,

    async identify(options) {
      const radio = radioOf(options.radio);
      checkTransport(radio, options.transport);
      const session = guard(() => m.identify(radio.id));
      const end = await pump(session, options.transport, {
        link: radio.link,
        backup: refusedTarget,
        ...(options.signal === undefined ? {} : { signal: options.signal }),
      });
      return end.result as unknown as IdentifyResult;
    },

    async read(options) {
      const radio = radioOf(options.radio);
      checkTransport(radio, options.transport);
      const backup = backupOf(m, options.backup, node);
      const model = typeof options.model === 'string' ? options.model : '';
      const dir = backup.dir === '' ? undefined : backup.dir;
      const secret = secretOf(options.secret);
      // a call without a mode or a secret is the call of before: the module sees no further argument
      const session = guard(() =>
        secret !== undefined
          ? m.read(radio.id, model, dir, options.mode, secret)
          : options.mode === undefined
            ? m.read(radio.id, model, dir)
            : m.read(radio.id, model, dir, options.mode),
      );
      const end = await pump(session, options.transport, {
        link: radio.link,
        backup: backup.target,
        ...(options.onProgress === undefined ? {} : { onProgress: options.onProgress }),
        ...(options.signal === undefined ? {} : { signal: options.signal }),
      });
      const result = end.result as unknown as Extract<MachineResult, { kind: 'read' }>;
      return { ...result, image: end.image ?? new Uint8Array(0) };
    },

    async write(options) {
      const radio = radioOf(options.radio);
      checkTransport(radio, options.transport);
      if (!(options.image instanceof Uint8Array)) throw new RigpackError('request', 'image must be a Uint8Array');
      const image = options.image;
      // the flags are the literal boolean true or false: JavaScript decides nothing else about a live write
      const live = options.live === true;
      // a dry run creates no folder
      const backup = backupOf(m, options.backup, node, live);
      const allBlocks = options.allBlocks === true;
      const confirmVariant = options.confirmVariant === true;
      const secret = secretOf(options.secret);
      const expectedPlan = expectedPlanOf(options.expectedPlan);
      const session = guard(() =>
        m.write(radio.id, image, {
          live,
          ...(backup.dir === '' ? {} : { backupDir: backup.dir }),
          allBlocks,
          confirmVariant,
          allowUnverified: options.allowUnverified === true,
          clone: options.clone === true,
          allowSecretChange: options.allowSecretChange === true,
          // the operator values of this write only: a record passed as given; the core checks it against the slots
          ...(options.operatorValues !== undefined && options.operatorValues !== null ? { operatorValues: options.operatorValues } : {}),
          // the host values are values only; the core refuses one that does not fit
          ...(typeof options.hostName === 'string' ? { hostName: options.hostName } : {}),
          ...(typeof options.adapterAddress === 'string' ? { adapterAddress: options.adapterAddress } : {}),
          // the secret of this run only: handed to the core, never kept here
          ...(secret !== undefined ? { secret } : {}),
          ...(expectedPlan !== undefined ? { expectedPlan } : {}),
        }),
      );
      const end = await pump(session, options.transport, {
        link: radio.link,
        backup: backup.target,
        ...(options.onProgress === undefined ? {} : { onProgress: options.onProgress }),
        ...(options.signal === undefined ? {} : { signal: options.signal }),
      });
      return end.result as unknown as WriteResult;
    },

    requestUsbDevice: async (radio) => {
      const { id, link } = radioOf(radio);
      if (link.kind === 'packet' && link.usb === undefined) {
        throw new RigpackError('request', `radio ${id} has no USB link; use requestBluetoothDevice`);
      }
      return requestUsbDeviceFor(link);
    },

    requestBluetoothDevice: async (radio) => requestBluetoothDeviceFor(radioOf(radio).link),
  };
}

// The radio API is made over the bound module on each call: importing the package builds nothing, and a call before
// `initRigpack` throws its error (kind `internal`).
const api = (): RadioApi => radioApi(boundModule() as unknown as RadioModule);

/** The radios of the product, each with how it is reached (from its compiled protocol). */
export const radios = (): RadioInfo[] => api().radios();

/** Ask the radio who it is. Opens the link once and sends only read-path frames; nothing is stored. */
export const identify = async (options: IdentifyOptions): Promise<IdentifyResult> => api().identify(options);

/**
 * Read the radio's image. The core asks for the backup folder before it opens anything, checks the identity and the image
 * size, and stores a full backup and its sidecar. Returns the read result and the image.
 */
export const read = async (options: ReadOptions): Promise<ReadResult> => api().read(options);

/**
 * Write an image to the radio through the session core. A dry run is the default; a live write needs `live === true`.
 * The core checks the pack, the image, the identity, the size and the firmware, reads and stores a full backup before any
 * write frame, writes through its gate and reads back. In a browser a live write needs a granted, non-OPFS directory
 * handle in `backup.handle`; every other target is refused before anything is opened. Failures throw a [[RigpackError]]
 * of kind `driver` with the core's `code` and `exitCode`.
 */
export const write = async (options: WriteOptions): Promise<WriteResult> => api().write(options);

/** `navigator.usb.requestDevice` for the USB match of a radio (a user gesture is needed). */
export const requestUsbDevice = async (radio: string): Promise<WebUsbDeviceLike> => api().requestUsbDevice(radio);

/** `navigator.bluetooth.requestDevice` for the declared service of a radio (a user gesture is needed). */
export const requestBluetoothDevice = async (radio: string): Promise<WebBluetoothDeviceLike> =>
  api().requestBluetoothDevice(radio);
