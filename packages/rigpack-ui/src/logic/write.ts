// The write panel's logic (ADR 0044, SPEC R15): the one module of the package that calls `write`. The UI holds no safety rule: it
// passes values to the write function of rigpack-js and shows what the core answers. The core is the only authority; every
// check that matters (identity, folder, plan digest, secret) is the core's.
//
// The flow: a dry run (no live flag, no expected plan) shows the plan the core returned; the user types the model name of that
// plan; the live run carries the digest of that plan as `expectedPlan`. The plan and the typed confirmation are used up when
// the live run starts. A change after the dry run drops the plan. One controller has at most one run at a time. A failed run is
// not repeated: the only way on is a new dry run. The per-run secret is an argument of one call and is never kept.
import type { BackupOption, Progress, RadioInfo, Transport, WriteOptions, WriteResult } from 'rigpack-js';
import { describeError, driverCode } from './errors.js';
import type { Platform, RigpackApi } from './platform.js';
import { entriesOf } from './radio.js';
import type { RadioEntry } from './radio.js';
import type { Session } from './session.js';
import { writable } from './store.js';
import type { Readable } from './store.js';

export type DryRunPlan = Extract<WriteResult, { kind: 'dry-run' }>;
export type WrittenResult = Extract<WriteResult, { kind: 'written' | 'unchanged' }>;

/** The text the user types, besides the model name, to allow a change of secret bytes. */
export const CHANGE_SECRET_TEXT = 'change secret';

export type WritePhase = 'idle' | 'planning' | 'planned' | 'running' | 'done' | 'failed';

/** What the driver code says about the radio. */
export type RadioChange = 'not-changed' | 'changed' | 'unknown';

/** The driver codes that the driver raises only before the first write-path frame. */
const NOT_CHANGED: ReadonlySet<string> = new Set([
  'plan-differs',
  'backup-dir-missing',
  'backup-io',
  'backup-exists-different',
  'model-mismatch',
  'size-mismatch',
  'firmware-mismatch',
  'variant-confirmation-required',
  'policy-refused',
  'secret-missing',
  'secret-invalid',
  'secret-differs',
]);
/** The codes after which the backup was stored before the write. */
const BACKUP_STORED: ReadonlySet<string> = new Set(['write-disconnected', 'readback-mismatch']);

/** Whether the radio may have changed after this code. Every code that is not in the table is unknown. */
export function radioChange(code: string | null): RadioChange {
  if (code === null) return 'unknown';
  if (NOT_CHANGED.has(code)) return 'not-changed';
  return code === 'readback-mismatch' ? 'changed' : 'unknown';
}

export interface WriteFailure {
  /** The driver code; `null` for an error without one. */
  code: string | null;
  /** The core's text, as it is. */
  message: string;
  radio: RadioChange;
  /** What is known of the backup, or `null` when none was stored (or it is not known). */
  backup: string | null;
}

export function radioChangeText(c: RadioChange): string {
  switch (c) {
    case 'not-changed':
      return 'The radio was not changed.';
    case 'changed':
      return 'The radio was changed and the read-back differs.';
    case 'unknown':
      return 'It is not known whether the radio was changed.';
  }
}

/** The failure of a thrown error: the code, the core's text, what that says about the radio and about the backup. */
export function failureOf(e: unknown, folder: string): WriteFailure {
  const code = driverCode(e) ?? null;
  const backup = code !== null && BACKUP_STORED.has(code) ? `A backup of the radio was stored before the write, in ${folder}.` : null;
  return { code, message: describeError(e), radio: radioChange(code), backup };
}

/** The folder a backup option names, for the panel. */
export function backupLabel(backup: BackupOption | undefined): string {
  if (!backup) return 'no folder chosen';
  if (backup.handle) return `the folder ${backup.handle.name}`;
  if (typeof backup.dir === 'string' && backup.dir !== '') return `the folder ${backup.dir}`;
  return 'the default backup folder of the product';
}

/** The text of one progress report. */
export function stepText(p: Progress): string {
  return p.total > 0 ? `${p.session}: ${p.step} ${p.done} of ${p.total}` : `${p.session}: ${p.step}`;
}

export interface WriteState {
  phase: WritePhase;
  /** The key of the chosen radio entry. */
  entryKey: string;
  allowSecretChange: boolean;
  /** Where the full backup of a live run goes, as text. */
  folder: string;
  /** The plan the core returned, while it is valid. */
  plan: DryRunPlan | null;
  /** The model name the user has to type for this plan; `null` without a plan. */
  confirmModel: string | null;
  /** The plan has no digest: no live run is offered. */
  noDigest: boolean;
  /** A run or a folder chooser is active in this controller: every control is locked. */
  locked: boolean;
  /** The secret field held a value at the dry run (a flag, never the value): the live run asks for it again. */
  hadSecret: boolean;
  /** The progress reports of the live run, in order. */
  steps: string[];
  result: WrittenResult | null;
  failure: WriteFailure | null;
  /** A note: a cancelled choice, a dropped plan, a refused start. */
  message: string;
}

/** What the plan was made for: any change to this drops the plan. */
interface Planned {
  plan: DryRunPlan;
  digest: string;
  document: unknown;
  source: unknown;
  entryKey: string;
  transport: Transport;
  allowSecretChange: boolean;
  hadSecret: boolean;
  /** The secret field was filled again after the plan was shown. */
  refilled: boolean;
}

export interface TypedConfirmation {
  /** The typed model name. */
  model: string;
  /** The typed text for a secret change (needed only when the plan allows one). */
  secretChange?: string;
}

/** Whether the typed text confirms the plan: the exact model name, and the separate text for a secret change when set. */
export function confirmationValid(state: Pick<WriteState, 'confirmModel' | 'allowSecretChange'>, typed: TypedConfirmation): boolean {
  if (state.confirmModel === null || typed.model !== state.confirmModel) return false;
  return !state.allowSecretChange || typed.secretChange === CHANGE_SECRET_TEXT;
}

export interface WriteControllerOptions {
  /** Whether another run of the shell (a read or an identify) holds the radio. */
  blocked?: () => boolean;
}

const initial = (entryKey: string, folder: string): WriteState => ({
  phase: 'idle',
  entryKey,
  allowSecretChange: false,
  folder,
  plan: null,
  confirmModel: null,
  noDigest: false,
  locked: false,
  hadSecret: false,
  steps: [],
  result: null,
  failure: null,
  message: '',
});

export class WriteController implements Readable<WriteState> {
  private readonly store;
  private planned: Planned | null = null;
  private running_ = false;
  private hasSecret = false;
  private chosen: BackupOption | undefined;
  private readonly unsubscribe: () => void;
  subscribe;

  constructor(
    private readonly api: RigpackApi,
    private readonly platform: Platform,
    private readonly session: Session,
    private readonly options: WriteControllerOptions = {},
  ) {
    this.store = writable<WriteState>(initial(this.entries()[0]?.key ?? '', backupLabel(platform.backup)));
    this.subscribe = this.store.subscribe.bind(this.store);
    let first = true;
    this.unsubscribe = session.subscribe((s) => {
      if (first) {
        first = false;
        return;
      }
      const p = this.planned;
      if (p && (s.document !== p.document || s.source !== p.source)) this.drop('The document changed: the plan and the confirmation were dropped. Run a new dry run.');
    });
  }

  /** Stop listening to the session. */
  dispose(): void {
    this.unsubscribe();
  }

  get state(): WriteState {
    return this.store.get();
  }

  private patch(p: Partial<WriteState>): void {
    this.store.set({ ...this.state, ...p });
  }

  /** The radio entries of the product. */
  entries(): RadioEntry[] {
    try {
      return entriesOf(this.api.radios());
    } catch {
      return [];
    }
  }

  private entry(): RadioEntry | undefined {
    return this.entries().find((e) => e.key === this.state.entryKey) ?? this.entries()[0];
  }

  /** The backup option now: the folder the user chose, or else the Platform's. */
  private backup(): BackupOption | undefined {
    return this.chosen ?? this.platform.backup;
  }

  private get running(): boolean {
    return this.running_;
  }

  /** Set the run flag and publish it in the state, so the panel locks its controls while a chooser or a run is active. */
  private set running(v: boolean) {
    this.running_ = v;
    if (this.state.locked !== v) this.patch({ locked: v });
  }

  /** Whether a run is active, here or in another panel of the shell. */
  get locked(): boolean {
    return this.running || (this.options.blocked?.() ?? false);
  }

  /** Remove the plan and the confirmation and return to idle. */
  private drop(message: string): void {
    this.planned = null;
    this.patch({ phase: this.running ? this.state.phase : 'idle', plan: null, confirmModel: null, noDigest: false, hadSecret: false, message });
  }

  private change(apply: () => void, why: string): void {
    if (this.locked) return;
    apply();
    if (this.planned) this.drop(why);
  }

  setEntry(key: string): void {
    if (key === this.state.entryKey) return;
    this.change(() => this.patch({ entryKey: key }), 'The radio changed: the plan and the confirmation were dropped.');
  }

  setAllowSecretChange(on: boolean): void {
    if (on === this.state.allowSecretChange) return;
    this.change(() => this.patch({ allowSecretChange: on }), 'The secret-change option changed: the plan and the confirmation were dropped.');
  }

  /** Tell the controller whether the secret field holds a value (never the value). */
  setHasSecret(has: boolean): void {
    if (has === this.hasSecret || this.running) return;
    this.hasSecret = has;
    const p = this.planned;
    if (!p) return;
    if (!p.hadSecret && has) return this.drop('A secret was given: the plan and the confirmation were dropped. Run a new dry run.');
    if (p.hadSecret && has) p.refilled = true;
    else if (p.hadSecret && p.refilled && !has) this.drop('The secret was removed: the plan and the confirmation were dropped. Run a new dry run.');
  }

  /** Ask the Platform for a backup folder. A cancelled choice changes nothing. */
  async chooseBackup(): Promise<void> {
    if (this.locked || !this.platform.requestBackup) return;
    this.running = true;
    let chosen: BackupOption | null | undefined;
    try {
      chosen = await this.platform.requestBackup();
    } catch (e) {
      this.running = false;
      this.patch({ message: `The folder could not be chosen: ${describeError(e)}` });
      return;
    }
    this.running = false;
    if (!chosen) return;
    this.chosen = chosen;
    this.patch({ folder: backupLabel(chosen) });
    if (this.planned) this.drop('The backup folder changed: the plan and the confirmation were dropped.');
  }

  /** Remove a finished run from view and go back to idle. Not while a run is active. */
  reset(): void {
    if (this.locked) return;
    this.planned = null;
    this.patch({ phase: 'idle', plan: null, confirmModel: null, noDigest: false, hadSecret: false, steps: [], result: null, failure: null, message: '' });
  }

  private refuse(message: string): false {
    this.patch({ message });
    return false;
  }

  /** The first action of every write: a dry run, with no live flag and no expected plan. The secret is used for this call only. */
  async dryRun(secret = ''): Promise<boolean> {
    if (this.locked) return this.refuse('A run is active: no second run was started.');
    const entry = this.entry();
    const document = this.session.state.document;
    const source = this.session.state.source;
    if (!entry || !this.api.write || !document || !source) return this.refuse('Open a file and choose a radio first.');
    this.running = true;
    this.planned = null;
    this.patch({ phase: 'planning', plan: null, confirmModel: null, noDigest: false, hadSecret: false, steps: [], result: null, failure: null, message: '' });
    const folder = backupLabel(this.backup());
    try {
      const image = this.session.imageForWrite();
      if (!image.ok) {
        this.patch({ phase: 'failed', allowSecretChange: false, failure: { code: null, message: image.error, radio: 'not-changed', backup: null } });
        return false;
      }
      const transport = await this.platform.requestTransport(entry.radio, entry.way);
      if (!transport) {
        this.patch({ phase: 'idle', message: 'No transport was chosen; nothing was planned.' });
        return false;
      }
      const result = await this.api.write(this.writeOptions(entry.radio, image.value, transport, false, secret, undefined));
      if (result.kind !== 'dry-run') {
        this.patch({ phase: 'failed', failure: { code: null, message: 'the core did not return a plan', radio: 'unknown', backup: null } });
        return false;
      }
      if (this.session.state.document !== document || this.session.state.source !== source) {
        this.patch({ phase: 'idle', message: 'The document changed during the dry run: no plan is shown. Run a new dry run.' });
        return false;
      }
      const digest = typeof result.plan_digest === 'string' && result.plan_digest !== '' ? result.plan_digest : null;
      this.planned =
        digest === null
          ? null
          : {
              plan: result,
              digest,
              document,
              source,
              entryKey: entry.key,
              transport,
              allowSecretChange: this.state.allowSecretChange,
              hadSecret: secret !== '',
              refilled: false,
            };
      this.hasSecret = false;
      this.patch({ phase: 'planned', plan: result, confirmModel: result.identity.model, hadSecret: digest !== null && secret !== '', noDigest: digest === null, message: digest === null ? 'The core gave no plan digest: no live run is offered.' : '' });
      return true;
    } catch (e) {
      this.patch({ phase: 'failed', allowSecretChange: false, failure: failureOf(e, folder) });
      return false;
    } finally {
      this.running = false;
    }
  }

  /** The `write` options of this controller's runs: only the keys the kit panel may pass. */
  private writeOptions(radio: RadioInfo, image: Uint8Array, transport: Transport, live: boolean, secret: string, expectedPlan: string | undefined, onProgress?: (p: Progress) => void): WriteOptions {
    const o: WriteOptions = { radio: radio.id, image, transport };
    if (live) o.live = true;
    if (expectedPlan !== undefined) o.expectedPlan = expectedPlan;
    if (this.state.allowSecretChange) o.allowSecretChange = true;
    const backup = this.backup();
    if (backup !== undefined) o.backup = backup;
    if (secret !== '') o.secret = secret;
    if (onProgress) o.onProgress = onProgress;
    return o;
  }

  /**
   * The live run of the confirmed plan. It makes no call unless the typed text confirms the plan; the plan and the confirmation
   * are used up when it starts. The image and the options come from the current state, and the core compares them with the
   * digest of the confirmed plan.
   */
  async live(typed: TypedConfirmation, secret = ''): Promise<boolean> {
    if (this.locked) return this.refuse('A run is active: no second run was started.');
    const p = this.planned;
    if (!p || !this.api.write) return this.refuse('There is no plan to write: run a dry run first.');
    if (!confirmationValid({ confirmModel: this.state.confirmModel, allowSecretChange: p.allowSecretChange }, typed)) {
      return this.refuse('The typed text does not match: no write was started.');
    }
    const entry = this.entry();
    if (!entry || entry.key !== p.entryKey) return this.refuse('The radio changed: run a new dry run.');
    // the plan and the confirmation are used up here, in every end state
    this.running = true;
    this.planned = null;
    this.hasSecret = false;
    const folder = backupLabel(this.backup());
    this.patch({ phase: 'running', plan: p.plan, confirmModel: null, hadSecret: false, steps: [], result: null, failure: null, message: '' });
    try {
      const image = this.session.imageForWrite();
      if (!image.ok) {
        this.patch({ phase: 'failed', plan: null, failure: { code: null, message: image.error, radio: 'not-changed', backup: null } });
        return false;
      }
      const steps: string[] = [];
      const result = await this.api.write(
        this.writeOptions(entry.radio, image.value, p.transport, true, secret, p.digest, (pr) => {
          steps.push(stepText(pr));
          this.patch({ steps: [...steps] });
        }),
      );
      if (result.kind === 'written' || result.kind === 'unchanged') {
        this.patch({ phase: 'done', plan: null, result });
        return true;
      }
      this.patch({ phase: 'failed', plan: null, failure: { code: null, message: 'the core returned no write result', radio: 'unknown', backup: null } });
      return false;
    } catch (e) {
      this.patch({ phase: 'failed', plan: null, failure: failureOf(e, folder) });
      return false;
    } finally {
      this.running = false;
      // the option is off again after every run and is stored nowhere
      this.patch({ allowSecretChange: false });
    }
  }
}

/** The write controller of a shell, or `null` when the API object has no `write`: then the shell has no Write section. */
export function createWriteController(api: RigpackApi, platform: Platform, session: Session, options: WriteControllerOptions = {}): WriteController | null {
  return typeof api.write === 'function' ? new WriteController(api, platform, session, options) : null;
}
