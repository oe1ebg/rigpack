// View model of the findings of `check`: errors first, then warnings, in the order the core reports them within a severity.
import type { ChannelList, CheckReport, Finding, RigpackDocument } from 'rigpack-js';
import { slotOf } from './channels.js';
import { asRec, getPath, isRecord } from './doc.js';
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
 * Where a finding leads to: its document path must name a field of an entry of a list (`<list path>.<index>.<field>`). The entry
 * is found in the document, so a list addressed by slot, by position or by id gives the right address. Nothing else has a target.
 */
export function findingTarget(doc: RigpackDocument, lists: readonly ChannelList[], path: string): FindingTarget | null {
  if (path === '') return null;
  for (const list of lists) {
    const prefix = `${list.path}.`;
    if (!path.startsWith(prefix)) continue;
    const rest = path.slice(prefix.length).split('.');
    if (rest.length < 2) continue;
    const index = Number(rest[0]);
    const field = rest.slice(1).join('.');
    if (!Number.isInteger(index) || index < 0 || field === '') continue;
    const element = getPath(asRec(doc), `${list.path}.${index}`);
    if (!isRecord(element)) continue;
    const slot = slotOf(list, element, index);
    if (slot === undefined) continue;
    return { list: list.list, slot, field: rest[1] ?? field };
  }
  return null;
}
