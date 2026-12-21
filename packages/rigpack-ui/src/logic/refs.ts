// References and member collections (SPEC R15, R21, ADR 0046). Everything here comes from what the core returns: the column or
// setting data (`references`, `limits`, `type`), the entries of the target lists and their columns. No list, field or limit
// of any pack is named here.
import type { ChannelList, ChannelsGetResult, ColumnReference, FieldCondition, ListLimits } from 'rigpack-js';
import { columnsOf, slotOf } from './channels.js';
import { labelOf, toDisplay } from './display.js';
import type { Presentation } from './display.js';
import type { Rec } from './doc.js';
import { plural } from './format.js';

export interface RefField {
  key: string;
  type: string;
  references?: ColumnReference[];
  limits?: ListLimits;
}

/** `collection` for a field that holds a list of references, `single` for one reference, `null` without references. */
export function shapeOf(field: RefField, sample?: unknown): 'collection' | 'single' | null {
  if (!field.references || field.references.length === 0) return null;
  return field.type === 'bitmap' || field.limits !== undefined || Array.isArray(sample) ? 'collection' : 'single';
}

export interface Target {
  address: number;
  /** The shown name; `null` when the name is empty (see {@link isEmptyName}). */
  name: string | null;
  /** The name as the document holds it, for the value a write names the target by; `null` when it has none. */
  stored: string | null;
  /** The text of the declared substitute, shown (and marked) when the name is empty; `null` when there is none to show. */
  substitute: string | null;
  entry: Rec;
}

/** The only judgement of an empty name: no text, or text that is empty or only whitespace. */
export function isEmptyName(value: unknown): boolean {
  return typeof value !== 'string' || value.trim() === '';
}

/** The mark that tells a substitute from a name. It is text, so it is part of every accessible name. */
export const SUBSTITUTE_MARK = '(substitute)';

export interface Resolved {
  ref: ColumnReference;
  addressKind: ChannelList['address'];
  /** The label of the column the names come from; `null` when the targets are shown by address. */
  nameLabel: string | null;
  /** The label of the column of the substitute; `null` when none is declared or shown. */
  substituteLabel: string | null;
  targets: Target[];
}

type Entries = (list: string) => ChannelsGetResult | null;

/** As {@link resolveRefs}, from the working document of a session. */
export function sessionRefs(
  session: { lists: () => ChannelList[]; channels: (list: string) => { ok: true; value: ChannelsGetResult } | { ok: false } },
  references: readonly ColumnReference[] | undefined,
): Resolved[] {
  return resolveRefs(references ?? [], session.lists(), (list) => {
    const got = session.channels(list);
    return got.ok ? got.value : null;
  });
}

/**
 * The resolved references of every column that has them, by column key, from the working document. Each target list is read
 * once.
 */
export function columnRefs(
  session: Parameters<typeof sessionRefs>[0],
  columns: ReadonlyArray<{ key: string; references?: ColumnReference[] }>,
): Map<string, Resolved[]> {
  const read = new Map<string, ReturnType<typeof session.channels>>();
  const once = {
    lists: () => session.lists(),
    channels: (list: string) => {
      const got = read.get(list) ?? session.channels(list);
      read.set(list, got);
      return got;
    },
  };
  return new Map(columns.filter((c) => c.references).map((c) => [c.key, sessionRefs(once, c.references)] as const));
}

/** The targets of each reference: the live entries of its list with their address and name. */
export function resolveRefs(references: readonly ColumnReference[], lists: readonly ChannelList[], get: Entries): Resolved[] {
  return references.map((ref): Resolved => {
    const meta = lists.find((l) => l.list === ref.list);
    const got = meta ? get(ref.list) : null;
    if (!meta || !got) return { ref, addressKind: meta?.address ?? 'position', nameLabel: null, substituteLabel: null, targets: [] };
    const columns = columnsOf(got);
    // a declared name column wins; else the first text column. A redacted column is never a name.
    const column = ref.name_key === undefined ? columns.find((c) => c.kind === 'text') : columns.find((c) => c.key === ref.name_key && c.kind !== 'redacted');
    // a substitute is only declared beside a name column; a redacted column is never one
    const sub = ref.substitute_key === undefined || ref.name_key === undefined ? undefined : columns.find((c) => c.key === ref.substitute_key && c.kind !== 'redacted');
    const targets: Target[] = [];
    (got.entries as Rec[]).forEach((entry, i) => {
      const address = slotOf(meta, entry, i);
      if (address === undefined) return;
      const value = column ? entry[column.key] : undefined;
      const empty = isEmptyName(value);
      targets.push({
        address,
        name: empty ? null : (value as string),
        stored: typeof value === 'string' && value !== '' ? value : null,
        substitute: empty && sub ? substituteText(entry[sub.key], sub) : null,
        entry,
      });
    });
    return { ref, addressKind: meta.address, nameLabel: column ? labelOf(column.key, column) : null, substituteLabel: sub ? labelOf(sub.key, sub) : null, targets };
  });
}

/**
 * The text of a substitute value: text that is not empty, or a number in its display format with its display unit. The
 * document unit is only for a number without a display format: a format scales the number.
 */
function substituteText(value: unknown, column: Presentation & { unit?: string }): string | null {
  if (typeof value === 'string') return isEmptyName(value) ? null : value;
  if (typeof value !== 'number') return null;
  const unit = column.display_unit ?? (column.display_format ? undefined : column.unit);
  return `${toDisplay(value, column.display_format)}${unit ? ` ${unit}` : ''}`;
}

const same = (a: unknown, b: unknown): boolean => JSON.stringify(a) === JSON.stringify(b);
const isRec = (v: unknown): v is Rec => typeof v === 'object' && v !== null && !Array.isArray(v);

function valueAt(entry: Rec, key: string): unknown {
  if (key in entry) return entry[key];
  return key.split('.').reduce<unknown>((v, k) => (isRec(v) ? v[k] : undefined), entry);
}

function meets(entry: Rec, c: FieldCondition): boolean {
  const v = valueAt(entry, c.field);
  const among = (c.values ?? []).some((x) => same(x, v));
  switch (c.op) {
    case 'eq':
      return same(v, c.value);
    case 'ne':
      return !same(v, c.value);
    case 'in':
      return among;
    case 'not_in':
      return !among;
    default:
      return true;
  }
}

export const isEligible = (r: Resolved, target: Target): boolean => (r.ref.eligible ?? []).every((c) => meets(target.entry, c));

/** The stored number of a value (`{index, name}` is read by its index); `null` when it has none. */
export function storedOf(value: unknown): number | null {
  const v = isRec(value) ? value['index'] : value;
  return typeof v === 'number' ? v : null;
}

/** The reference that applies to a member record or an entry: its tag decides. */
export function refFor(resolved: readonly Resolved[], holder: unknown): Resolved | null {
  return resolved.find((r) => !r.ref.tag || (isRec(holder) && same(holder[r.ref.tag.key], r.ref.tag.value))) ?? null;
}

/** One tag beside a whole list of plain values: it names the target list of every member. */
export const hasListTag = (resolved: readonly Resolved[]): boolean => resolved.some((r) => r.ref.tag !== undefined && r.ref.target_key === undefined);

/**
 * The references a choice can come from. With `keepTag` the edit cannot change the stored tag (of `holder`), so only the list
 * of that tag is offered, and none for a tag that no reference names.
 */
export function choosable(resolved: readonly Resolved[], holder: unknown, keepTag: boolean): readonly Resolved[] {
  if (!keepTag || !resolved.some((r) => r.ref.tag)) return resolved;
  const r = refFor(resolved, holder ?? {});
  return r ? [r] : [];
}

export type Pointed =
  | { kind: 'none' }
  | { kind: 'keep'; stored: number }
  | { kind: 'missing'; stored: number }
  | { kind: 'target'; resolved: Resolved; target: Target; stored: number }
  | { kind: 'unknown'; raw: unknown };

export function pointAt(resolved: Resolved | null, stored: number | null, raw: unknown): Pointed {
  if (!resolved || stored === null) return { kind: 'unknown', raw };
  if (resolved.ref.none.includes(stored)) return { kind: 'none' };
  if (resolved.ref.keep?.includes(stored)) return { kind: 'keep', stored };
  const target = resolved.targets.find((t) => t.address === stored - resolved.ref.base);
  return target ? { kind: 'target', resolved, target, stored } : { kind: 'missing', stored };
}

/** One element of a collection. */
export interface Member {
  raw: unknown;
  pointed: Pointed;
}

/** The members of a collection. `holder` is the entry or settings that hold it: a tag for the whole list is read there. */
export function membersOf(resolved: readonly Resolved[], value: unknown, holder?: unknown): Member[] {
  const beside = hasListTag(resolved) ? refFor(resolved, holder ?? {}) : (resolved[0] ?? null);
  return (Array.isArray(value) ? value : []).map((raw): Member => {
    const record = isRec(raw) && resolved.some((r) => r.ref.target_key !== undefined);
    const r = record ? refFor(resolved, raw) : beside;
    const key = r?.ref.target_key;
    return { raw, pointed: pointAt(r, storedOf(record && key !== undefined ? (raw as Rec)[key] : raw), raw) };
  });
}

export function targetText(r: Resolved, t: Target): string {
  if (t.name !== null) return `${t.address}: ${t.name}`;
  if (t.substitute !== null) return `${t.address}: ${t.substitute} ${SUBSTITUTE_MARK}`;
  return `${r.ref.list} ${r.addressKind} ${t.address}`;
}

export function pointedText(p: Pointed): string {
  switch (p.kind) {
    case 'none':
      return 'none';
    case 'keep':
      return `special value ${p.stored}`;
    case 'missing':
      return `${p.stored} (the entry does not exist)`;
    case 'target':
      return targetText(p.resolved, p.target);
    case 'unknown':
      return typeof p.raw === 'string' ? p.raw : JSON.stringify(p.raw);
  }
}

/**
 * The text of a cell of a reference field: each stored number with the name of its target (`2: Beta`), or with the marked
 * substitute of an empty name, the members of a collection in their stored order. A value without a target, or whose target has
 * neither a name nor a substitute, stays the stored value. `null` when no value of the cell points at a target with a name or a
 * substitute: the cell then shows what it shows for any field.
 */
export function namedCell(field: RefField, resolved: readonly Resolved[], entry: Rec): string | null {
  const value = entry[field.key];
  const collection = shapeOf(field, value) === 'collection';
  const members = collection
    ? membersOf(resolved, value, entry)
    : [{ raw: value, pointed: pointAt(refFor(resolved, entry), storedOf(value), value) }];
  const shown = (t: Target): string | null => (t.name !== null ? t.name : t.substitute !== null ? `${t.substitute} ${SUBSTITUTE_MARK}` : null);
  if (!members.some((m) => m.pointed.kind === 'target' && shown(m.pointed.target) !== null)) return null;
  return members
    .map(({ raw, pointed: p }) => {
      if (p.kind === 'target') {
        const text = shown(p.target);
        return text === null ? String(p.stored) : `${p.stored}: ${text}`;
      }
      if (p.kind === 'keep' || p.kind === 'missing') return String(p.stored);
      // a none value, or a value that no list of a tag explains
      const key = refFor(resolved, raw)?.ref.target_key;
      const stored = storedOf(isRec(raw) && key !== undefined ? raw[key] : raw);
      return stored === null ? JSON.stringify(raw) : String(stored);
    })
    .join(', ');
}

/**
 * The value of the field (or of a member) that names `target`; `null` is the first none value. The value has the form that the
 * document stores, `current`: `{index, name}` where the document holds that, a bare number everywhere else (also when the
 * value is not known, or differs between entries). The key `name_key` says where a name is shown, not how a value is stored.
 */
export function writtenValue(r: Resolved, target: Target | null, current?: unknown): unknown {
  const stored = target ? target.address + r.ref.base : (r.ref.none[0] ?? 0);
  return isRec(current) ? { index: stored, name: target?.stored ?? null } : stored;
}

/** Whether `target` is a member already. */
export function isMember(members: readonly Member[], r: Resolved, target: Target): boolean {
  return members.some((m) => m.pointed.kind === 'target' && m.pointed.resolved.ref === r.ref && m.pointed.target === target);
}

/** The collection with `target` added: at the end, or in the ascending order of a bitmap. */
export function withMember(field: RefField, value: unknown, r: Resolved, target: Target): unknown[] {
  const now = Array.isArray(value) ? [...(value as unknown[])] : [];
  const stored = writtenValue(r, target);
  const key = r.ref.target_key;
  const element = key === undefined ? stored : { ...(r.ref.tag ? { [r.ref.tag.key]: r.ref.tag.value } : {}), [key]: stored };
  now.push(element);
  if (field.type === 'bitmap') return [...new Set(now as number[])].sort((a, b) => a - b);
  return now;
}

export function withoutMember(value: unknown, index: number): unknown[] {
  return (Array.isArray(value) ? (value as unknown[]) : []).filter((_, i) => i !== index);
}

/** The collection with the member at `from` swapped with the one at `to`. */
export function swapped(value: unknown, from: number, to: number): unknown[] {
  const now = Array.isArray(value) ? [...(value as unknown[])] : [];
  if (from >= 0 && to >= 0 && from < now.length && to < now.length) [now[from], now[to]] = [now[to], now[from]];
  return now;
}

/** What a collection states about itself: its count, its limits, its order and where its members come from. */
export function semanticsOf(field: RefField, resolved: readonly Resolved[], count: number): string[] {
  const limit = (name: string, n: number | undefined): string => (n === undefined ? `${name} not declared` : `${name} ${n}`);
  return [
    `${plural(count, 'member')}, ${limit('capacity', field.limits?.capacity)}, ${limit('minimum', field.limits?.minimum)}.`,
    field.type === 'bitmap' ? 'The order is not stored.' : 'The order is stored. The dictionary does not declare its effect.',
    `Members come from ${resolved.map((r) => `${r.ref.list} (addressed by ${r.addressKind})`).join(', ')}.`,
  ];
}

export function nameNotes(resolved: readonly Resolved[]): string[] {
  return resolved.map((r) => {
    if (r.nameLabel === null) return `${r.ref.list}: entries are shown by their address.`;
    const names = `Names come from the column ${r.nameLabel} of ${r.ref.list}.`;
    return r.substituteLabel === null ? names : `${names} An empty name shows the column ${r.substituteLabel}, marked as a substitute.`;
  });
}

/** Whether the search text matches the name or the address of a target, without regard to case. */
export function matches(r: Resolved, t: Target, query: string): boolean {
  return targetText(r, t).toLowerCase().includes(query.trim().toLowerCase());
}

// --- what a delete does to the references ------------------------------------------------------------------------------

export interface ReferenceEffect {
  /** One line per reference to a deleted entry: what it names and what it becomes. */
  lines: string[];
  /** The references that only get another number and keep their target. */
  renumbered: number;
  /** False when the value differs in a way the references do not explain: show it as a plain change. */
  explained: boolean;
}

/** The address a surviving target has after the delete of `slots` from its list. */
function movedAddress(r: Resolved, address: number, slots: readonly number[]): number {
  return r.addressKind === 'position' ? address - slots.filter((s) => s < address).length : address;
}

/**
 * Compare one reference value before and after the trial delete of `slots` of the list `deleted`. The result of the core is
 * `after`; this only says which of its differences concern which target.
 */
export function referenceEffect(
  where: string,
  field: RefField,
  before: { resolved: readonly Resolved[]; value: unknown; holder: Rec },
  after: { resolved: readonly Resolved[]; value: unknown; holder: Rec },
  deleted: string,
  slots: readonly number[],
): ReferenceEffect {
  const collection = shapeOf(field, before.value) === 'collection';
  const list = (resolved: readonly Resolved[], v: unknown, holder: Rec): Member[] => {
    if (collection) return membersOf(resolved, v, holder);
    const r = refFor(resolved, holder);
    return [{ raw: v, pointed: pointAt(r, storedOf(v), v) }];
  };
  const was = list(before.resolved, before.value, before.holder);
  const now = list(after.resolved, after.value, after.holder);
  const gone = (m: Member): boolean => m.pointed.kind === 'target' && m.pointed.resolved.ref.list === deleted && slots.includes(m.pointed.target.address);
  const identity = (m: Member, moved: boolean): string => {
    const p = m.pointed;
    if (p.kind !== 'target') return JSON.stringify(p);
    const address = moved && p.resolved.ref.list === deleted ? movedAddress(p.resolved, p.target.address, slots) : p.target.address;
    return `${p.resolved.ref.list}#${address}`;
  };
  const kept = was.filter((m) => !gone(m));
  const expected = kept.map((m) => identity(m, true));
  const got = now.map((m) => identity(m, false));
  let renumbered = 0;
  kept.forEach((m) => {
    const p = m.pointed;
    if (p.kind === 'target' && p.resolved.ref.list === deleted && movedAddress(p.resolved, p.target.address, slots) !== p.target.address) renumbered += 1;
  });
  const lines: string[] = [];
  let explained = true;
  const left = [...got];
  for (const e of expected) {
    const at = left.indexOf(e);
    if (at < 0) explained = false;
    else left.splice(at, 1);
  }
  was.forEach((m, i) => {
    if (!gone(m)) return;
    let becomes: string;
    if (!collection) {
      becomes = pointedText(now[0]?.pointed ?? { kind: 'none' });
    } else if (now.length === was.length && now[i]?.pointed.kind === 'none') {
      becomes = 'none';
    } else {
      // what the core holds beyond the surviving members replaces the deleted one (a fallback member)
      const extra = now.filter((n) => left.includes(identity(n, false)));
      becomes = extra.length > 0 ? `removed from the collection, which then holds ${extra.map((n) => pointedText(n.pointed)).join(', ')}` : 'removed from the collection';
    }
    lines.push(`${where}: ${pointedText(m.pointed)} → ${becomes}`);
  });
  // without a deleted target, any difference beyond the renumbering is not explained here
  if (lines.length === 0 && (!explained || left.length > 0)) return { lines: [], renumbered: 0, explained: false };
  return { lines, renumbered, explained: true };
}
