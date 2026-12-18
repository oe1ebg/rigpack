// The guided tasks of the simplified shell (ADR 0043): the typed definitions a product hands to `mount`, the check of a
// definition against the open document, and the state of a running task. A step changes the document only through the
// session's edit functions, and no property of a definition hides a finding. No Svelte import.
import type { RigpackDocument } from 'rigpack-js';
import { attempt } from '../logic/errors.js';
import type { RigpackApi } from '../logic/platform.js';
import type { Session } from '../logic/session.js';
import { formOf } from '../logic/settingsForm.js';

/** Choose one of the lists of the document (of `lists`, when given); the later steps work on it. */
export interface ChooseListStep {
  kind: 'choose-list';
  title: string;
  lists?: readonly string[];
}

/** Edit the entries of `list`, or of the chosen list. */
export interface EditEntriesStep {
  kind: 'edit-entries';
  title: string;
  list?: string;
}

/** Edit the settings `keys`, or those of `group`; all settings without either. */
export interface EditSettingsStep {
  kind: 'edit-settings';
  title: string;
  keys?: readonly string[];
  group?: string;
}

export interface CheckFindingsStep {
  kind: 'check-findings';
  title: string;
}

export type TaskStep = ChooseListStep | EditEntriesStep | EditSettingsStep | CheckFindingsStep;

/** A guided task of a product. The kit adds the review step at the end. */
export interface TaskDefinition {
  id: string;
  title: string;
  intro?: string;
  steps: readonly TaskStep[];
}

/** The product's terms; a term that calls the simplified shell a mode for beginners is not used. */
export interface ShellLabels {
  simplifiedView?: string;
  advancedView?: string;
  checkFile?: string;
  editChannels?: string;
  editSettings?: string;
}

export const DEFAULT_LABELS: Required<ShellLabels> = {
  simplifiedView: 'Simplified view',
  advancedView: 'Advanced view',
  checkFile: 'Check a file',
  editChannels: 'Edit channels',
  editSettings: 'Edit settings',
};

export function labelsOf(given: ShellLabels | undefined): Required<ShellLabels> {
  const out = { ...DEFAULT_LABELS };
  for (const key of Object.keys(out) as Array<keyof ShellLabels>) {
    const text = given?.[key];
    if (text && !/beginner/i.test(text)) out[key] = text;
  }
  return out;
}

/** What a definition is checked against: the lists and settings of the open document. */
export interface DocumentFacts {
  lists: readonly string[];
  settings: ReadonlyArray<{ key: string; group?: string | null | undefined }>;
}

export function factsOf(session: Session): DocumentFacts {
  const got = session.settings();
  return { lists: session.lists().map((l) => l.list), settings: got.ok ? formOf(got.value) : [] };
}

/** Why a definition is not offered for the open document; `null` when it is. */
export function taskProblem(task: TaskDefinition, facts: DocumentFacts): string | null {
  if (!Array.isArray(task.steps) || task.steps.length === 0) return 'the task has no steps';
  const keys = new Set(facts.settings.map((s) => s.key));
  const groups = new Set(facts.settings.map((s) => s.group));
  const noList = (name: string): string | null => (facts.lists.includes(name) ? null : `unknown list "${name}"`);
  for (const step of task.steps as readonly TaskStep[]) {
    let problem: string | null = null;
    switch (step.kind) {
      case 'choose-list':
        problem = step.lists?.map(noList).find((p) => p !== null) ?? (facts.lists.length === 0 ? 'the document has no lists' : null);
        break;
      case 'edit-entries':
        if (step.list !== undefined) problem = noList(step.list);
        else if (facts.lists.length === 0) problem = 'the document has no lists';
        break;
      case 'edit-settings': {
        const missing = step.keys?.find((k) => !keys.has(k));
        if (missing !== undefined) problem = `unknown setting "${missing}"`;
        else if (step.group !== undefined && !groups.has(step.group)) problem = `unknown settings group "${step.group}"`;
        break;
      }
      case 'check-findings':
        break;
      default:
        problem = `unknown step kind "${String((step as { kind: unknown }).kind)}"`;
    }
    if (problem !== null) return problem;
  }
  return null;
}

/** A running task. It lives in the shared UI state, so it stays across a switch of the shell. */
export interface ActiveTask {
  definition: TaskDefinition;
  /** A kit entry: one editor, with no review step and nothing to cancel. */
  kit: boolean;
  /** The step shown; `definition.steps.length` is the review step. */
  step: number;
  /** The working document when the task started. */
  start: RigpackDocument;
  /** The file of that document, for the review; `null` when it cannot be built. */
  startImage: Uint8Array | null;
  /** The list chosen in the task. */
  list: string | null;
}

/** The file of the working document, also when the document has error findings. Nothing in the session changes. */
export function imageOf(api: RigpackApi, session: Session): Uint8Array | null {
  const image = session.imageForWrite();
  if (image.ok) return image.value;
  const { document, source } = session.state;
  if (!document) return null;
  const forced = attempt(() => api.build(document, source?.kind === 'file' ? { template: source.bytes, force: true } : { force: true }));
  return forced.ok ? forced.value.data : null;
}

export function startTask(api: RigpackApi, session: Session, definition: TaskDefinition, kit = false): ActiveTask | null {
  const start = session.state.document;
  if (!start) return null;
  return { definition, kit, step: 0, start, startImage: kit ? null : imageOf(api, session), list: null };
}

export interface HistoryReach {
  /** Whether the history leads to the document. */
  found: boolean;
  /** The steps taken towards it. */
  steps: number;
}

type Direction = 'undo' | 'redo';

/** Step towards `to` until it is there or the history ends. */
function walk(session: Session, to: RigpackDocument, direction: Direction): HistoryReach {
  let steps = 0;
  while (session.state.document !== to && session[direction]()) steps += 1;
  return { found: session.state.document === to, steps };
}

/** Where `to` is, found on a trial of the history; the way back is walked too, so both ends are where they were. */
function locate(session: Session, to: RigpackDocument): HistoryReach & { direction: Direction } {
  return session.trial(() => {
    const look = (direction: Direction, back: Direction): HistoryReach & { direction: Direction } => {
      const reach = walk(session, to, direction);
      for (let i = 0; i < reach.steps; i += 1) session[back]();
      return { ...reach, direction };
    };
    const before = look('undo', 'redo');
    if (before.found) return before;
    const after = look('redo', 'undo');
    return after.found ? after : before;
  });
}

/** How far the history is from `to`. Nothing is moved: the session and its log stay as they are. */
export function reachOf(session: Session, to: RigpackDocument): HistoryReach {
  const { found, steps } = locate(session, to);
  return { found, steps };
}

/** Go to `to` through the history. When the history does not lead there, the document is left as it was. */
export function returnTo(session: Session, to: RigpackDocument): HistoryReach {
  const { found, steps, direction } = locate(session, to);
  if (found) walk(session, to, direction);
  return { found, steps };
}

/** The session as an editor of some settings sees it: `settings()` lists only those. Every edit goes to the session. */
export function settingsSubset(session: Session, step: EditSettingsStep): Session {
  if (step.keys === undefined && step.group === undefined) return session;
  return new Proxy(session, {
    get(target, property) {
      if (property === 'settings') {
        return () => {
          const got = target.settings();
          if (!got.ok) return got;
          const keys = new Set(
            formOf(got.value)
              .filter((f) => (step.keys ? step.keys.includes(f.key) : f.group === step.group))
              .map((f) => f.key),
          );
          return { ok: true, value: { ...got.value, settings: got.value.settings.filter((s) => keys.has(s.key)) } };
        };
      }
      const value: unknown = Reflect.get(target, property, target);
      return typeof value === 'function' ? (value as (...args: unknown[]) => unknown).bind(target) : value;
    },
  });
}
