// The session: the state of the open file and the operations of the UI on it. Everything that changes the document goes through
// the edit functions of the API object (`channelsSet`, `channelsDelete`, `settingsSet`); the session keeps their results, the undo
// history and the findings. Nothing here talks to a radio, a file system or a dialog: the Platform does.
import type {
  AppliedEffect,
  BuildResult,
  BuiltFile as ApiBuiltFile,
  ChannelList,
  ChannelsGetResult,
  CheckReport,
  Detected,
  DiffReport,
  Info,
  RegionInfo,
  RigpackDocument,
  SettingsGetResult,
} from 'rigpack-js';
import { byteMapOf } from './bytemap.js';
import type { ByteMap } from './bytemap.js';
import { looksLikeDocument, packOf } from './doc.js';
import { lockedKeys, columnsOf, slotOf } from './channels.js';
import { labelOf } from './display.js';
import type { Rec } from './doc.js';
import { findingTarget, settingTarget } from './findings.js';
import { referenceEffect, resolveRefs } from './refs.js';
import type { RefField } from './refs.js';
import { attempt } from './errors.js';
import { displayValue } from './format.js';
import { formOf, secretKeys } from './settingsForm.js';
import type { Outcome } from './errors.js';
import { bytesLookLikeText, documentName, editedName, extensionOf, stemOf } from './fileNames.js';
import type { OpenedFile, Platform, RigpackApi } from './platform.js';
import { writable } from './store.js';
import type { Readable } from './store.js';

/** A place that a refused delete names. */
export interface Referrer {
  text: string;
  /** The document path of the finding; empty when it has none. */
  path: string;
  /** Whether the UI can edit the field. */
  editable: boolean;
}

/** The result of a trial delete. `document` is null when the core refused it. */
export interface DeletePreview {
  document: RigpackDocument | null;
  findings: ReadonlyArray<{ code: string; message: string }>;
  referrers: Referrer[];
  removed: number;
  /** One line per reference to a deleted entry, with what it becomes. */
  references: string[];
  /** The references that only get another number and keep their target. */
  renumbered: number;
  /** The other values that change. */
  changes: string[];
  /** One line per companion field that a cleared reference changes (a dependency effect of its referrer): the place, old and new value. */
  effects: string[];
}

export interface SourceFile {
  name: string;
  bytes: Uint8Array;
  /** The detection of a binary file; `null` for a document (JSON or YAML text). */
  detected: Detected | null;
  kind: 'file' | 'document';
}

export interface BuiltFile {
  name: string;
  result: ApiBuiltFile<BuildResult>;
  data: Uint8Array;
}

/** A request for a file that waits for the host's `openFile`. */
export type PendingKind = 'open' | 'import' | 'compare';

export interface SessionState {
  /** The requests that wait for the host; each can be cancelled. */
  pending: readonly PendingKind[];
  /** Why the check after the last edit, undo or redo failed: `report` then belongs to an earlier state of the document. */
  staleCheck: string | null;
  /** Why the facts of the opened file could not be read (`info` is then `null`). */
  infoError: string | null;
  source: SourceFile | null;
  /** The facts of the opened file (`info`); `null` for a document or when `info` refused. */
  info: Info | null;
  /** The working document: what the views show and the edits change. */
  document: RigpackDocument | null;
  /** The check of the opened input (file or document), shown first. */
  inputReport: CheckReport | null;
  /** The check of the working document; the same as `inputReport` until the first edit. */
  report: CheckReport | null;
  dirty: boolean;
  /** The working document differs from the opened one (a save does not clear it): the check of the edited document is shown while it holds. */
  changed: boolean;
  canUndo: boolean;
  canRedo: boolean;
  /** What the edits did, newest last. */
  log: string[];
  error: string | null;
  /** The second file of the diff view. */
  second: SourceFile | null;
  diff: DiffReport | null;
  /** What the diff compares: a short text for its header. */
  diffLabel: string;
  built: BuiltFile | null;
  /** The side effects of the last applied edit, one text each (target, action, cause); empty when it had none. */
  effects: string[];
  /**
   * Set anew by each undo and redo. `structural`: the step added, duplicated, moved or deleted entries, so a selection made
   * before it may name other entries now; else it only changed field values.
   */
  restored: { structural: boolean } | null;
  /** The last save of the current document was refused by the core because of error findings: the shell may offer "Save with errors". */
  forceSave: boolean;
}

const EMPTY: SessionState = {
  pending: [],
  staleCheck: null,
  infoError: null,
  source: null,
  info: null,
  document: null,
  inputReport: null,
  report: null,
  dirty: false,
  changed: false,
  canUndo: false,
  canRedo: false,
  log: [],
  error: null,
  second: null,
  diff: null,
  diffLabel: '',
  built: null,
  effects: [],
  restored: null,
  forceSave: false,
};

const encoder = new TextEncoder();
const decoder = new TextDecoder('utf-8');

/** The bytes of a document as JSON text. Copied into the global Uint8Array: under jsdom the encoder answers an array of another realm. */
export function documentBytes(doc: RigpackDocument): Uint8Array {
  return new Uint8Array(encoder.encode(JSON.stringify(doc)));
}

interface Loaded {
  source: SourceFile;
  document: RigpackDocument;
  report: CheckReport;
  info: Info | null;
  infoError: string | null;
}

/** Detect by content: a binary file of a known format, or else text that is a radio document. */
export function loadSource(api: RigpackApi, name: string, bytes: Uint8Array): Outcome<Loaded> {
  const detected = attempt(() => api.detect(bytes));
  if (detected.ok) {
    const report = attempt(() => api.check(bytes));
    if (!report.ok) return report;
    const doc = attempt(() => api.exportDocument(bytes, { lossless: true }));
    if (!doc.ok) return doc;
    const info = attempt(() => api.info(bytes));
    return {
      ok: true,
      value: {
        source: { name, bytes, detected: detected.value, kind: 'file' },
        document: doc.value,
        report: report.value,
        info: info.ok ? info.value : null,
        infoError: info.ok ? null : info.error,
      },
    };
  }
  if (bytesLookLikeText(bytes)) {
    const doc = attempt(() => {
      const d = api.documentFromYaml(decoder.decode(bytes));
      if (!looksLikeDocument(d)) throw new Error('the text is not a radio document');
      return d;
    });
    if (doc.ok) {
      const report = attempt(() => api.check(bytes));
      if (!report.ok) return report;
      return { ok: true, value: { source: { name, bytes, detected: null, kind: 'document' }, document: doc.value, report: report.value, info: null, infoError: null } };
    }
    return { ok: false, error: `not a known file (${detected.error}) and not a radio document (${doc.error})` };
  }
  return detected;
}

/**
 * The values that differ between two documents outside the paths of `skip`, each with its path. An array that changes its
 * length is not walked: it is a map of the entries that exist (a list of used slots), which shrinks with the delete itself.
 */
function documentChanges(a: unknown, b: unknown, skip: readonly string[], path = ''): Array<[string, unknown, unknown]> {
  if (skip.includes(path) || JSON.stringify(a) === JSON.stringify(b)) return [];
  if (Array.isArray(a) && Array.isArray(b) && a.length !== b.length) return [];
  if (typeof a !== 'object' || typeof b !== 'object' || a === null || b === null) return [[path, a, b]];
  const x = a as Rec;
  const y = b as Rec;
  return [...new Set([...Object.keys(x), ...Object.keys(y)])].flatMap((k) => documentChanges(x[k], y[k], skip, path === '' ? k : `${path}.${k}`));
}

export class Session implements Readable<SessionState> {
  private readonly store = writable<SessionState>(EMPTY);
  private undoStack: Step[] = [];
  private redoStack: Step[] = [];
  /** The file each edited document was built into by its edit: the template for the next edit and the build (the size may change). */
  private templates = new WeakMap<object, Uint8Array>();
  private regionCache: { bytes: Uint8Array; map: ByteMap } | null = null;
  /** The saved mark: the working document that counts as saved (the opened one, or the one last saved). `dirty` = the working document is not this one. */
  private savedDocument: RigpackDocument | null = null;
  private openedDocument: RigpackDocument | null = null;
  /** The state as `undo` and `redo` see it inside {@link trial}. */
  private trialState: SessionState | null = null;

  subscribe = this.store.subscribe.bind(this.store);
  /** The number of the request that is waited for, by kind; a cancelled request has none, so its file is ignored. */
  private waiting: Partial<Record<PendingKind, number>> = {};
  private requests = 0;
  private fromFile = true;

  constructor(private readonly api: RigpackApi) {}

  get state(): SessionState {
    return this.trialState ?? this.store.get();
  }

  private patch(p: Partial<SessionState>): void {
    // a new document or file withdraws the offer of a forced save
    const reset = ('document' in p || 'source' in p) && !('forceSave' in p) ? { forceSave: false } : {};
    this.store.set({ ...this.store.get(), ...reset, ...p });
  }

  private fail(error: string): false {
    this.patch({ error });
    return false;
  }

  clearError(): void {
    this.patch({ error: null });
  }

  /** The working document; throws when nothing is open (a programming error of the caller). */
  private doc(): RigpackDocument {
    const d = this.state.document;
    if (!d) throw new Error('no file is open');
    return d;
  }

  /** The original file that holds what a document redacts: passed as `template` to the edit and build functions. */
  private template(): { template: Uint8Array } | Record<string, never> {
    const s = this.state.source;
    if (!s || s.kind !== 'file') return {};
    const d = this.state.document;
    return { template: (d && this.templates.get(d)) || s.bytes };
  }

  // --- open -------------------------------------------------------------------------------------------------------

  /** Open bytes: the format is found by content; `check` runs first and its findings are state. A failure keeps the open document. */
  open(name: string, bytes: Uint8Array): boolean {
    return this.openFrom(true, name, bytes);
  }

  /** Whether the current source was opened from a file; false for a radio read, an import and a revert. Read by the recent-files report. */
  get sourceFromFile(): boolean {
    return this.fromFile;
  }

  private openFrom(fromFile: boolean, name: string, bytes: Uint8Array): boolean {
    this.fromFile = fromFile;
    try {
      return this.openBytes(name, bytes);
    } finally {
      this.fromFile = true;
    }
  }

  private openBytes(name: string, bytes: Uint8Array): boolean {
    const loaded = loadSource(this.api, name, bytes);
    if (!loaded.ok) return this.fail(`${name}: ${loaded.error}`);
    this.undoStack = [];
    this.redoStack = [];
    this.regionCache = null;
    this.savedDocument = loaded.value.document;
    this.openedDocument = loaded.value.document;
    this.store.set({
      ...EMPTY,
      pending: this.state.pending,
      source: loaded.value.source,
      info: loaded.value.info,
      infoError: loaded.value.infoError,
      document: loaded.value.document,
      inputReport: loaded.value.report,
      report: loaded.value.report,
    });
    return true;
  }

  /** Ask the Platform for a file and open it; a cancelled dialog leaves everything as it is. */
  async openWith(platform: Platform): Promise<boolean> {
    const file = await this.request('open', platform);
    if (!file) return false;
    return this.open(file.name, file.bytes);
  }

  close(): void {
    this.undoStack = [];
    this.redoStack = [];
    this.regionCache = null;
    this.savedDocument = null;
    this.openedDocument = null;
    this.waiting = {};
    this.store.set(EMPTY);
  }

  // --- requests for a file ----------------------------------------------------------------------------------------

  /** Ask the host for a file; `null` when one of this kind is pending, the dialog was cancelled, it failed or the request was cancelled. */
  private async request(kind: PendingKind, platform: Platform): Promise<OpenedFile | null> {
    if (this.waiting[kind] !== undefined) return null;
    const mine = ++this.requests;
    this.waiting[kind] = mine;
    const before = this.state;
    this.patch({ pending: [...before.pending, kind] });
    const during = this.state;
    let file: OpenedFile | null = null;
    let failure: string | null = null;
    try {
      file = (await platform.openFile()) ?? null;
    } catch (e) {
      failure = `the file could not be read: ${messageOf(e)}`;
    }
    if (this.waiting[kind] !== mine) return null;
    // a cancelled dialog leaves everything as it was, when nothing else happened meanwhile
    const untouched = file === null && failure === null && this.state === during;
    this.cancel(kind);
    if (untouched) this.store.set(before);
    if (failure !== null) this.fail(failure);
    return file;
  }

  /** Stop waiting for a request: the document, the edits and the history stay, and a file delivered later is ignored. */
  cancel(kind: PendingKind): void {
    delete this.waiting[kind];
    this.patch({ pending: this.state.pending.filter((k) => k !== kind) });
  }

  /** Run a save and show a rejection of the host's `saveFile`; the session keeps its document, history and edited mark. */
  async guardSave(save: Promise<boolean>): Promise<boolean> {
    try {
      const saved = await save;
      // a save that worked takes the alert of an earlier failed one away
      if (saved) this.patch({ error: null });
      return saved;
    } catch (e) {
      return this.fail(`the file could not be saved: ${messageOf(e)}`);
    }
  }

  /** Read the facts of the opened file again. */
  retryInfo(): void {
    const s = this.state.source;
    if (!s || s.kind !== 'file') return;
    const info = attempt(() => this.api.info(s.bytes));
    this.patch({ info: info.ok ? info.value : null, infoError: info.ok ? null : info.error });
  }

  /** Check the working document again, after a check that failed. */
  recheck(): void {
    const doc = this.state.document;
    if (!doc) return;
    const report = attempt(() => this.api.check(documentBytes(doc)));
    this.patch(report.ok ? { report: report.value, staleCheck: null } : { staleCheck: report.error });
  }

  /** Throw away the edits: the document is exported again from the opened file. */
  revert(): boolean {
    const s = this.state.source;
    if (!s) return false;
    return this.openFrom(false, s.name, s.bytes);
  }

  // --- edits (always through the edit functions) -----------------------------------------------------------------------

  private commit(
    edited: RigpackDocument,
    line: string,
    data?: Uint8Array,
    effects: readonly AppliedEffect[] = [],
    secrets: ReadonlySet<string> = new Set(),
    structural = false,
  ): void {
    const shown = counted(effects.map((e) => effectText(e, secrets)));
    // the document the edit returns still names the input's image size: the document of the edited file is the one to go on with
    let next = edited;
    if (data) {
      const before = this.template();
      const grew = 'template' in before && before.template.length !== data.length;
      if (grew) {
        const again = attempt(() => this.api.exportDocument(data, { lossless: true }));
        if (again.ok) next = again.value;
      }
      this.templates.set(next, data);
    }
    const previous = this.doc();
    this.undoStack.push({ document: previous, structural });
    this.redoStack = [];
    const report = attempt(() => this.api.check(documentBytes(next)));
    this.patch({
      document: next,
      report: report.ok ? report.value : this.state.report,
      staleCheck: report.ok ? null : report.error,
      dirty: true,
      changed: true,
      canUndo: true,
      canRedo: false,
      log: [...this.state.log, ...(shown.length > 0 ? [`${line} (${shown.join('; ')})`] : [line])],
      error: null,
      built: null,
      effects: shown,
    });
  }

  /** The lists of the working document's pack that can be edited: how an entry is addressed, whether it can be created or removed. */
  lists(): ChannelList[] {
    const r = this.listsOutcome();
    return r.ok ? r.value : [];
  }

  /** As {@link lists}, with the reason when the lists cannot be read (a failure is not a document without lists). */
  listsOutcome(): Outcome<ChannelList[]> {
    const doc = this.state.document;
    const pack = doc ? packOf(doc) : undefined;
    if (pack === undefined) return { ok: true, value: [] };
    const r = attempt(() => this.api.channelLists(pack));
    return r.ok ? { ok: true, value: r.value.lists } : r;
  }

  /** The current entries of a list and its columns, from the working document. */
  channels(list: string): Outcome<ChannelsGetResult> {
    const doc = this.state.document;
    if (!doc) return { ok: false, error: 'no file is open' };
    return attempt(() => this.api.channelsGet(doc, list, this.template()));
  }

  /** Set fields of the entry at `slot` of a list. A refusal (findings or an error) is shown and leaves the document unchanged. */
  setChannel(list: string, slot: number, values: Record<string, unknown>): boolean {
    const got = this.channels(list);
    const secrets = new Set(got.ok ? columnsOf(got.value).filter((c) => c.kind === 'redacted').map((c) => c.key) : []);
    const secret = Object.keys(values).find((k) => secrets.has(k));
    const refused = `${secret} is secret and redacted, it is not edited`;
    const r = attempt(() => this.api.channelsSet(this.doc(), list, slot, values, this.template()));
    if (!r.ok) return this.fail(secret !== undefined ? refused : r.error);
    if (!r.value.applied || !r.value.document) return this.fail(secret !== undefined ? refused : refusal(r.value.findings));
    const what = r.value.created ? `created ${list} slot ${slot}` : `${list} slot ${slot}: ${r.value.changed.join(', ') || 'nothing changed'}`;
    if (!r.value.created && r.value.changed.length === 0) {
      this.patch({ error: null });
      return true;
    }
    this.commit(r.value.document, what, r.value.data, effectsOf(r.value), secrets, r.value.created);
    return true;
  }

  deleteChannels(list: string, slots: number[]): boolean {
    const r = attempt(() => this.api.channelsDelete(this.doc(), list, slots, this.template()));
    if (!r.ok) return this.fail(r.error);
    if (!r.value.applied || !r.value.document) return this.fail(refusal(r.value.findings));
    if (r.value.removed === 0) return this.fail(`no entry in ${list} slot ${slots.join(', ')}`);
    this.commit(r.value.document, `removed ${r.value.removed} from ${list}: slot ${r.value.slots.join(', ')}`, r.value.data, effectsOf(r.value as { effects?: AppliedEffect[] }), new Set(), true);
    return true;
  }

  /** Which list edits the host's API object offers. */
  can(): { add: boolean; duplicate: boolean; move: boolean; setMany: boolean } {
    return {
      add: typeof this.api.channelsAdd === 'function',
      duplicate: typeof this.api.channelsDuplicate === 'function',
      move: typeof this.api.channelsMove === 'function',
      setMany: typeof this.api.channelsSetMany === 'function',
    };
  }

  private secretColumns(list: string): Set<string> {
    const got = this.channels(list);
    return new Set(got.ok ? columnsOf(got.value).filter((c) => c.kind === 'redacted').map((c) => c.key) : []);
  }

  /** The text of a refusal that never names a value: the findings of the core, or the error text of the call. */
  private refusedWith(findings: ReadonlyArray<{ code: string; message: string }>): false {
    return this.fail(refusal(findings));
  }

  /** The error kind of the last {@link addChannel} call that threw (`request` when the core needs values), else undefined. */
  lastAddKind: string | undefined;

  /** Add an entry from `values` and the defaults, at the next free place or at `at`. Returns the slot of the new entry, or null on a refusal. */
  addChannel(list: string, values: Record<string, unknown> = {}, at?: number): number | null {
    this.lastAddKind = undefined;
    const add = this.api.channelsAdd;
    if (!add) {
      this.fail('this host offers no add');
      return null;
    }
    const secrets = this.secretColumns(list);
    const r = attempt(() => add(this.doc(), list, values, at === undefined ? this.template() : { ...this.template(), at }));
    if (!r.ok) {
      this.lastAddKind = r.kind;
      this.fail(r.error);
      return null;
    }
    if (!r.value.applied || !r.value.document || r.value.slot === null) {
      this.refusedWith(r.value.findings);
      return null;
    }
    this.commit(r.value.document, `added ${list} slot ${r.value.slot}`, r.value.data, effectsOf(r.value), secrets, true);
    return r.value.slot;
  }

  /** Copy the entry at `slot`; returns the slot of the copy, or null on a refusal. */
  duplicateChannel(list: string, slot: number, at?: number): number | null {
    const dup = this.api.channelsDuplicate;
    if (!dup) {
      this.fail('this host offers no duplicate');
      return null;
    }
    const r = attempt(() => dup(this.doc(), list, slot, at === undefined ? this.template() : { ...this.template(), at }));
    if (!r.ok) {
      this.fail(r.error);
      return null;
    }
    if (!r.value.applied || !r.value.document || r.value.slot === null) {
      this.refusedWith(r.value.findings);
      return null;
    }
    this.commit(r.value.document, `duplicated ${list} slot ${slot} to slot ${r.value.slot}`, r.value.data, [], new Set(), true);
    return r.value.slot;
  }

  /** Move the entry at `slot` to the place `to`. A refusal of the core (a sort rule, a secret field) is shown and nothing changes. */
  moveChannel(list: string, slot: number, to: number): boolean {
    const move = this.api.channelsMove;
    if (!move) return this.fail('this host offers no move');
    const r = attempt(() => move(this.doc(), list, slot, to, this.template()));
    if (!r.ok) return this.fail(r.error);
    if (!r.value.applied || !r.value.document) return this.refusedWith(r.value.findings);
    this.commit(r.value.document, `moved ${list} slot ${slot} to ${r.value.to}`, r.value.data, [], new Set(), true);
    return true;
  }

  /** Set fields of several entries in one step: all change or none, and one undo restores them. */
  setChannels(list: string, items: ReadonlyArray<{ slot: number; values: Record<string, unknown> }>): boolean {
    const many = this.api.channelsSetMany;
    if (!many) return this.fail('this host offers no bulk set');
    const secrets = this.secretColumns(list);
    const keys = [...new Set(items.flatMap((i) => Object.keys(i.values)))];
    const secret = keys.find((k) => secrets.has(k));
    if (secret !== undefined) return this.fail(`${secret} is secret and redacted, it is not edited`);
    const r = attempt(() => many(this.doc(), list, [...items], this.template()));
    if (!r.ok) return this.fail(r.error);
    if (!r.value.applied || !r.value.document) return this.refusedWith(r.value.findings);
    const changed = r.value.entries.filter((e) => e.changed.length > 0).length;
    if (changed === 0) {
      this.patch({ error: null });
      return true;
    }
    const effects = r.value.entries.flatMap((e) => e.effects ?? []);
    this.commit(r.value.document, `set ${keys.join(', ')} of ${changed} entries in ${list}`, r.value.data, effects, secrets);
    return true;
  }

  /** A trial delete: the result of the core with nothing committed, and the changes in other lists and settings that it would make. */
  previewDelete(list: string, slots: number[]): Outcome<DeletePreview> {
    const doc = this.state.document;
    if (!doc) return { ok: false, error: 'no file is open' };
    const r = attempt(() => this.api.channelsDelete(doc, list, slots, this.template()));
    if (!r.ok) return r;
    const value = r.value;
    const none = { references: [], renumbered: 0, changes: [], effects: [], referrers: [] };
    if (!value.applied || !value.document) {
      const referrers = this.referrersOf(value.findings);
      return { ok: true, value: { ...none, document: null, findings: value.findings, removed: 0, referrers } };
    }
    const secrets = new Set<string>();
    for (const l of this.lists()) {
      const g = this.channels(l.list);
      if (g.ok) for (const c of columnsOf(g.value)) if (c.kind === 'redacted') secrets.add(c.key);
    }
    const sg = this.settings();
    for (const k of secretKeys(sg.ok ? sg.value : null)) secrets.add(k);
    return {
      ok: true,
      value: { ...none, document: value.document, findings: [], removed: value.removed, ...this.changesOf(doc, value.document, list, slots, secrets, effectsOf(value as { effects?: AppliedEffect[] })) },
    };
  }

  /** The referrers that a refused delete names: by list, entry and field (or setting) when the path leads there, else the path. */
  private referrersOf(findings: ReadonlyArray<{ code: string; path?: string | null; region?: string | null }>): Referrer[] {
    const lists = this.lists();
    const entriesOf = (l: ChannelList): Rec[] => {
      const g = this.channels(l.list);
      return g.ok ? (g.value.entries as Rec[]) : [];
    };
    const sg = this.settings();
    const settings = sg.ok ? formOf(sg.value) : [];
    return findings
      .filter((f) => f.code === 'dangling-reference')
      .map((f): Referrer => {
        const path = f.path ?? '';
        const target = findingTarget(lists, path, entriesOf);
        if (target) {
          const got = this.channels(target.list);
          const column = got.ok ? columnsOf(got.value).find((c) => c.key === target.field) : undefined;
          const meta = lists.find((l) => l.list === target.list);
          if (column && meta) {
            const locked = got.ok && lockedKeys(got.value, target.slot).has(column.key);
            const editable = column.editable && !locked && !column.readOnly && column.kind !== 'redacted' && column.references !== undefined;
            return { text: `${target.list} ${meta.address} ${target.slot}, field ${labelOf(column.key, column)}`, path, editable };
          }
        }
        const key = settingTarget(path, new Set(settings.map((s) => s.key)));
        const field = settings.find((s) => s.key === key);
        if (field) return { text: `setting ${labelOf(field.key, field)}`, path, editable: field.editable && !field.readOnly && field.references !== undefined };
        return { text: path || f.region || 'a place without a path', path, editable: false };
      });
  }

  /**
   * The values in the lists and settings that differ between two documents (a secret value shows as its placeholder).
   * References are reported by their targets; the other values of the other lists and of the settings as before.
   */
  private changesOf(
    before: RigpackDocument,
    after: RigpackDocument,
    deleted: string,
    slots: number[],
    secrets: ReadonlySet<string>,
    applied: readonly AppliedEffect[] = [],
  ): Pick<DeletePreview, 'references' | 'renumbered' | 'changes' | 'effects'> {
    const changes: string[] = [];
    const effects: string[] = [];
    const shownEffects = new Set<AppliedEffect>();
    const references: string[] = [];
    let renumbered = 0;
    const lists = this.lists();
    const reader = (doc: RigpackDocument) => {
      const cache = new Map<string, ChannelsGetResult | null>();
      return (list: string): ChannelsGetResult | null => {
        if (!cache.has(list)) {
          const g = attempt(() => this.api.channelsGet(doc, list, this.template()));
          cache.set(list, g.ok ? g.value : null);
        }
        return cache.get(list) ?? null;
      };
    };
    const getBefore = reader(before);
    const getAfter = reader(after);
    const plain = (where: string, key: string, a: unknown, b: unknown): void => {
      // a value that a dependency effect of a cleared reference changed is shown once, as that effect, with its place
      const effect = applied.find((e) => key.split('.').pop() === e.target && JSON.stringify(e.old) === JSON.stringify(a) && JSON.stringify(e.new) === JSON.stringify(b));
      if (effect) {
        shownEffects.add(effect);
        const secret = secrets.has(key);
        effects.push(`${where}: ${displayValue(a, secret, Infinity)} → ${displayValue(b, secret, Infinity)} (${effect.action} because ${effect.cause} is cleared)`);
        return;
      }
      changes.push(`${where}: ${displayValue(a, secrets.has(key), Infinity)} → ${displayValue(b, secrets.has(key), Infinity)}`);
    };
    const compare = (where: string, label: string, field: RefField, a: unknown, b: unknown, holderA: Rec, holderB: Rec): void => {
      if (field.references && !secrets.has(field.key)) {
        const effect = referenceEffect(
          `${where}, ${label}`,
          field,
          { resolved: resolveRefs(field.references, lists, getBefore), value: a, holder: holderA },
          { resolved: resolveRefs(field.references, lists, getAfter), value: b, holder: holderB },
          deleted,
          slots,
        );
        if (effect.explained) {
          references.push(...effect.lines);
          renumbered += effect.renumbered;
          return;
        }
      }
      // the entries of the deleted list are compared with themselves at their new place, so a difference is an effect
      if (JSON.stringify(a) !== JSON.stringify(b)) plain(`${where} ${field.key}`, field.key, a, b);
    };
    for (const l of lists) {
      const a = getBefore(l.list);
      const b = getAfter(l.list);
      if (!a || !b) continue;
      const own = l.list === deleted;
      const bySlot = new Map(b.entries.map((e, i) => [slotOf(l, e as Rec, i), e as Rec] as const));
      const columns = columnsOf(a);
      let survivor = 0;
      a.entries.forEach((entry, i) => {
        const e = entry as Rec;
        const slot = slotOf(l, e, i);
        if (own && slot !== undefined && slots.includes(slot)) return;
        // a delete keeps the order of the entries that stay
        const n = own && l.address === 'position' ? (b.entries[survivor++] as Rec | undefined) : bySlot.get(slot);
        if (!n) return;
        for (const c of columns) compare(`${l.list} ${l.address} ${slot}`, labelOf(c.key, c), c, e[c.key], n[c.key], e, n);
      });
    }
    const sa = attempt(() => this.api.settingsGet(before, this.template()));
    const sb = attempt(() => this.api.settingsGet(after, this.template()));
    if (sa.ok && sb.ok) {
      const now = new Map(sb.value.settings.map((s) => [s.key, s.value] as const));
      const holderA = Object.fromEntries(sa.value.settings.map((s) => [s.key, s.value]));
      const holderB = Object.fromEntries(now);
      for (const s of formOf(sa.value)) compare(`setting ${s.key}`, labelOf(s.key, s), s, s.value, now.get(s.key), holderA, holderB);
    }
    // what neither a list nor the settings show, for example a part of the document that only the core edits; `source` describes
    // the file the document was read from (its checksum follows every edit) and holds no value of the radio
    const shown = [...lists.map((l) => l.path), 'settings', 'source'];
    for (const [path, a, b] of documentChanges(before, after, shown)) plain(path, path, a, b);
    // an effect that no difference of a list, a setting or the document showed is listed by its field
    for (const e of applied) {
      if (!shownEffects.has(e)) {
        const secret = secrets.has(e.target);
        effects.push(`${e.target}: ${displayValue(e.old, secret, Infinity)} → ${displayValue(e.new, secret, Infinity)} (${e.action} because ${e.cause} is cleared)`);
      }
    }
    return { references, renumbered, changes, effects };
  }

  /** The settings of the working document with their field data and values. */
  settings(): Outcome<SettingsGetResult> {
    const doc = this.state.document;
    if (!doc) return { ok: false, error: 'no file is open' };
    return attempt(() => this.api.settingsGet(doc, this.template()));
  }

  setSetting(key: string, value: unknown): boolean {
    // which settings are secret comes from the field data of the working document, not from the shape of a value
    const got = this.settings();
    const secrets = secretKeys(got.ok ? got.value : null);
    const refused = `${key} is secret and redacted, it is not edited`;
    const r = attempt(() => this.api.settingsSet(this.doc(), key, value, this.template()));
    if (!r.ok) return this.fail(secrets.has(key) ? refused : r.error);
    if (!r.value.applied || !r.value.document) return this.fail(secrets.has(key) ? refused : refusal(r.value.findings));
    if (JSON.stringify(r.value.old) === JSON.stringify(r.value.new)) {
      this.patch({ error: null });
      return true;
    }
    const shownOld = displayValue(r.value.old, secrets.has(key), Infinity);
    const shownNew = displayValue(r.value.new, secrets.has(key), Infinity);
    this.commit(r.value.document, `setting ${key}: ${shownOld} → ${shownNew}`, r.value.data, effectsOf(r.value), secrets);
    return true;
  }

  /**
   * Run `probe` to learn where `undo` and `redo` lead, without effect: inside it they move only a private copy of the state.
   * Nothing is checked, logged or published, and the history is as before afterwards.
   */
  trial<T>(probe: () => T): T {
    const undo = [...this.undoStack];
    const redo = [...this.redoStack];
    this.trialState = this.store.get();
    try {
      return probe();
    } finally {
      this.trialState = null;
      this.undoStack = undo;
      this.redoStack = redo;
    }
  }

  undo(): boolean {
    const step = this.undoStack.pop();
    if (!step) return false;
    this.redoStack.push({ document: this.doc(), structural: step.structural });
    this.restore(step, 'undone');
    return true;
  }

  redo(): boolean {
    const step = this.redoStack.pop();
    if (!step) return false;
    this.undoStack.push({ document: this.doc(), structural: step.structural });
    this.restore(step, 'redone');
    return true;
  }

  private restore({ document: doc, structural }: Step, verb: string): void {
    if (this.trialState) {
      this.trialState = { ...this.trialState, document: doc, canUndo: this.undoStack.length > 0, canRedo: this.redoStack.length > 0 };
      return;
    }
    const report = attempt(() => this.api.check(documentBytes(doc)));
    this.patch({
      document: doc,
      report: report.ok ? report.value : this.state.report,
      staleCheck: report.ok ? null : report.error,
      dirty: doc !== this.savedDocument,
      changed: doc !== this.openedDocument,
      canUndo: this.undoStack.length > 0,
      canRedo: this.redoStack.length > 0,
      log: [...this.state.log, `edit ${verb}`],
      restored: { structural },
      error: null,
      built: null,
      effects: [],
    });
  }

  // --- export / import ----------------------------------------------------------------------------------------------

  /** The text of the working (lossless) document as JSON or YAML. */
  documentText(format: 'json' | 'yaml'): Outcome<string> {
    const doc = this.state.document;
    if (!doc) return { ok: false, error: 'no file is open' };
    if (format === 'json') return { ok: true, value: `${JSON.stringify(doc, null, 2)}\n` };
    return attempt(() => this.api.documentToYaml(doc));
  }

  async saveDocument(platform: Platform, format: 'json' | 'yaml'): Promise<boolean> {
    const text = this.documentText(format);
    if (!text.ok) return this.fail(text.error);
    const base = this.state.source?.name ?? 'radio';
    await platform.saveFile({ data: text.value, suggestedName: documentName(base, format) });
    return true;
  }

  /** Build a document given as JSON or YAML text and open the result like a file; a refusal keeps the open document. */
  importText(text: string, name: string): boolean {
    const doc = attempt(() => this.api.documentFromYaml(text));
    if (!doc.ok) return this.fail(`${name}: ${doc.error}`);
    const built = attempt(() => this.api.build(doc.value, this.template()));
    if (!built.ok) return this.fail(`${name}: ${built.error}`);
    const source = this.state.source;
    const ext = source && source.kind === 'file' ? extensionOf(source.name) : '';
    return this.openFrom(false, `${stemOf(name)}${ext}`, built.value.data);
  }

  async importWith(platform: Platform): Promise<boolean> {
    const file = await this.request('import', platform);
    if (!file) return false;
    return this.importFile(file);
  }

  importFile(file: OpenedFile): boolean {
    return this.importText(decoder.decode(file.bytes), file.name);
  }

  // --- build --------------------------------------------------------------------------------------------------------

  /** Build a file from the working document, over the opened file (it supplies what a document lacks). The core refuses a built file with errors unless `force`. */
  build(options: { force?: boolean } = {}): Outcome<BuiltFile> {
    const doc = this.state.document;
    const source = this.state.source;
    if (!doc || !source) return this.failOutcome('no file is open');
    const r = attempt(() => this.api.build(doc, options.force ? { ...this.template(), force: true } : this.template()));
    if (!r.ok) return this.failOutcome(r.error);
    const ext = source.kind === 'file' ? extensionOf(source.name) : '';
    const built: BuiltFile = { name: editedName(`${stemOf(source.name)}${ext}`), result: r.value, data: r.value.data };
    this.patch({ built, error: null });
    return { ok: true, value: built };
  }

  /**
   * The image of the working document for a write: built again from the document on every call, with no change to the session
   * state (no `built`, no error banner). The core checks the image; nothing is kept.
   */
  imageForWrite(): Outcome<Uint8Array> {
    const doc = this.state.document;
    if (!doc || !this.state.source) return { ok: false, error: 'no file is open' };
    const r = attempt(() => this.api.build(doc, this.template()));
    return r.ok ? { ok: true, value: r.value.data } : r;
  }

  private failOutcome(error: string): Outcome<never> {
    this.patch({ error });
    return { ok: false, error };
  }

  /** Build the edited file and hand it to the Platform to save. */
  async saveEdited(platform: Platform): Promise<boolean> {
    const built = this.build();
    if (!built.ok) {
      this.patch({ forceSave: true });
      return false;
    }
    return this.saveFileOf(platform, built.value);
  }

  /** The explicit second step after a refused save: build with the force option and hand exactly one file to the host. */
  async saveWithErrors(platform: Platform): Promise<boolean> {
    if (!this.state.forceSave) return this.fail('save the edited file first: the offer applies only after a refused save');
    const built = this.build({ force: true });
    if (!built.ok) return false;
    const saved = await this.saveFileOf(platform, built.value);
    this.patch({ forceSave: false });
    return saved;
  }

  async saveBuilt(platform: Platform): Promise<boolean> {
    const b = this.state.built;
    if (!b) return this.fail('build the file first');
    return this.saveFileOf(platform, b);
  }

  /** Hand a built file to the Platform; when `saveFile` resolves, the document it was built from becomes the saved one. A rejection changes nothing. */
  private async saveFileOf(platform: Platform, file: BuiltFile): Promise<boolean> {
    const saved = this.state.document;
    const source = this.state.source;
    await platform.saveFile({ data: file.data, suggestedName: file.name });
    // a file opened or closed while the save was pending has its own saved mark
    if (saved && this.state.source === source) {
      this.savedDocument = saved;
      this.patch({ dirty: this.state.document !== saved });
    }
    return true;
  }

  // --- diff ---------------------------------------------------------------------------------------------------------

  /** Compare the opened file with a second file (opened by content like any other). */
  setSecond(name: string, bytes: Uint8Array): boolean {
    const source = this.state.source;
    if (!source || source.kind !== 'file') return this.fail('open a file first: the diff compares files');
    const detected = attempt(() => this.api.detect(bytes));
    if (!detected.ok) return this.fail(`${name}: ${detected.error}`);
    const d = attempt(() => this.api.diff(source.bytes, bytes));
    if (!d.ok) return this.fail(d.error);
    this.patch({ second: { name, bytes, detected: detected.value, kind: 'file' }, diff: d.value, diffLabel: `${source.name} ↔ ${name}`, error: null });
    return true;
  }

  async openSecondWith(platform: Platform): Promise<boolean> {
    const file = await this.request('compare', platform);
    if (!file) return false;
    return this.setSecond(file.name, file.bytes);
  }

  /** Compare the opened file with the file built from the edits (nothing is saved). */
  diffWithBuilt(force = false): boolean {
    const source = this.state.source;
    if (!source || source.kind !== 'file') return this.fail('open a file first: the diff compares files');
    const built = this.build(force ? { force } : {});
    if (!built.ok) return false;
    const d = attempt(() => this.api.diff(source.bytes, built.value.data));
    if (!d.ok) return this.fail(d.error);
    this.patch({ second: null, diff: d.value, diffLabel: `${source.name} ↔ built from the edited document`, error: null });
    return true;
  }

  // --- bytes --------------------------------------------------------------------------------------------------------

  /** The byte map of the opened file (lazily; cached), or an error for a document, which has no bytes. */
  byteMap(): Outcome<ByteMap> {
    const s = this.state.source;
    // no state is changed here: a view calls this while it renders
    if (!s || s.kind !== 'file') return { ok: false, error: 'a radio document has no bytes' };
    if (!this.regionCache || this.regionCache.bytes !== s.bytes) {
      const list = attempt((): RegionInfo[] => this.api.regions(s.bytes));
      if (!list.ok) return list;
      this.regionCache = { bytes: s.bytes, map: byteMapOf(s.bytes, list.value) };
    }
    return { ok: true, value: this.regionCache.map };
  }

  /** Open an image read from a radio like a file; it does not count as a file opened (no recent entry). */
  openImage(name: string, bytes: Uint8Array): boolean {
    return this.openFrom(false, name, bytes);
  }
}

const messageOf = (e: unknown): string => (e instanceof Error ? e.message : String(e));

/** The text of an applied side effect: what changed and which field caused it (no value of the document is named twice). */
export function effectText(e: AppliedEffect, secrets: ReadonlySet<string> = new Set()): string {
  const secret = secrets.has(e.target);
  return `${e.action} ${e.target}: ${displayValue(e.old, secret, Infinity)} → ${displayValue(e.new, secret, Infinity)}, caused by ${e.cause}`;
}

/** One step of the undo history: the document before it (after it, on the redo side) and whether entries came, went or moved. */
interface Step {
  document: RigpackDocument;
  structural: boolean;
}

/** Equal texts once, with their number: a bulk set reports the same side effect for several entries. */
function counted(texts: readonly string[]): string[] {
  const n = new Map<string, number>();
  for (const t of texts) n.set(t, (n.get(t) ?? 0) + 1);
  return [...n].map(([t, times]) => (times > 1 ? `${t} (${times} times)` : t));
}

/** The side effects an edit result reports (an older core without rules has none). */
function effectsOf(result: { effects?: AppliedEffect[] }): readonly AppliedEffect[] {
  return result.effects ?? [];
}

/** The text of a refusal: what the findings say. */
export function refusal(findings: ReadonlyArray<{ code: string; message: string }>): string {
  if (findings.length === 0) return 'the edit was refused';
  return findings.map((f) => `${f.code}: ${f.message}`).join('; ');
}

export function createSession(api: RigpackApi): Session {
  return new Session(api);
}
