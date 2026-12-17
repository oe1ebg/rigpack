// View model of the findings of `check`: errors first, then warnings, in the order the core reports them within a severity.
import type { ChannelList, CheckReport, Finding } from 'rigpack-js';
import { slotOf } from './channels.js';
import type { Rec } from './doc.js';
import { plural } from './format.js';

export interface FindingsSummary {
  errors: number;
  warnings: number;
  /** One line for a header: "2 errors, 1 warning" or "no findings". */
  headline: string;
  /** `error` when there is any error, `warning`, or `ok`. */
  level: 'error' | 'warning' | 'ok';
  items: FindingRow[];
}

export interface FindingRow {
  severity: Finding['severity'];
  code: string;
  rule: string;
  /** Where: "region at offset 0x..." for a file, the JSON path for a document. */
  where: string;
  message: string;
  /** The document path of the finding; empty when it has none. */
  path: string;
}

export function whereOf(f: Finding): string {
  const parts: string[] = [];
  if (f.path) parts.push(f.path);
  if (f.region) parts.push(f.region);
  if (f.offset !== null && f.offset !== undefined) parts.push(`offset 0x${f.offset.toString(16).toUpperCase()}`);
  return parts.join(' · ');
}

export function summarize(report: CheckReport | null): FindingsSummary {
  const findings = report?.findings ?? [];
  const rank = (f: Finding) => (f.severity === 'error' ? 0 : 1);
  const items = findings
    .map((f, i) => ({ f, i }))
    .sort((a, b) => rank(a.f) - rank(b.f) || a.i - b.i)
    .map(({ f }) => ({ severity: f.severity, code: f.code, rule: f.rule, where: whereOf(f), message: f.message, path: f.path ?? '' }));
  const errors = findings.filter((f) => f.severity === 'error').length;
  const warnings = findings.length - errors;
  const headline =
    findings.length === 0
      ? 'no findings'
      : [errors ? plural(errors, 'error') : '', warnings ? plural(warnings, 'warning') : ''].filter(Boolean).join(', ');
  return { errors, warnings, headline, level: errors ? 'error' : warnings ? 'warning' : 'ok', items };
}

/** The field of a list entry that a finding names: the list, the slot the entry is addressed by, and the field key. */
export interface FindingTarget {
  list: string;
  /** The address of the entry, as `channelsSet` takes it. */
  slot: number;
  field: string;
}

/**
 * Where a finding leads to: its document path must name a field of an entry of a list (`<list path>.<index>.<field>`). The
 * entries are those the core returns for the list. In a list addressed by slot the index of the path is the slot; else it is
 * the position. A slot that is not in use has no target, and nothing else has one.
 */
export function findingTarget(lists: readonly ChannelList[], path: string, entriesOf: (list: ChannelList) => readonly Rec[]): FindingTarget | null {
  if (path === '') return null;
  for (const list of lists) {
    const prefix = `${list.path}.`;
    if (!path.startsWith(prefix)) continue;
    const [first = '', field = ''] = path.slice(prefix.length).split('.');
    const index = Number(first);
    if (first === '' || !Number.isInteger(index) || index < 0 || field === '') continue;
    const entries = entriesOf(list);
    if (list.address === 'slot') {
      if (entries.some((e, i) => slotOf(list, e, i) === index)) return { list: list.list, slot: index, field };
      continue;
    }
    const entry = entries[index];
    const slot = entry ? slotOf(list, entry, index) : undefined;
    if (slot !== undefined) return { list: list.list, slot, field };
  }
  return null;
}

/** The setting a finding leads to: its document path must be `settings.<key>` (or below it) with a key of `keys`. */
export function settingTarget(path: string, keys: ReadonlySet<string>): string | null {
  const [root, key] = path.split('.');
  return root === 'settings' && key !== undefined && keys.has(key) ? key : null;
}
