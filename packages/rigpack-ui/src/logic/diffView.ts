// View model of `diff`: the named values that differ, then the byte ranges no named value explains.
import type { DiffReport } from 'rigpack-js';
import { displayValue, hex, isRedacted, plural } from './format.js';

export interface DiffRowNamed {
  path: string;
  old: string;
  new: string;
  /** Only on a secret row: whether the secret changed. No value is shown for it. */
  change?: 'changed' | 'unchanged';
}

export interface DiffRowRange {
  offset: string;
  length: number;
  region: string;
}

export interface DiffView {
  headline: string;
  named: DiffRowNamed[];
  ranges: DiffRowRange[];
  /** The core's reason for not comparing bytes, when it skipped them. */
  skipped: string | null;
  differs: boolean;
}

const SECRET_PREFIX = 'settings.';

/** `secrets` are the keys of the settings that the field data of the working document reports as secret (`secretKeys`). */
export function describeDiff(report: DiffReport | null, secrets: ReadonlySet<string> = new Set()): DiffView {
  if (!report) return { headline: '', named: [], ranges: [], skipped: null, differs: false };
  const named = report.named.map((d): DiffRowNamed => {
    const marked = isRedacted(d.old) || isRedacted(d.new);
    const secret = marked || (d.path.startsWith(SECRET_PREFIX) && secrets.has(d.path.slice(SECRET_PREFIX.length)));
    const row: DiffRowNamed = { path: d.path, old: displayValue(d.old, secret, 80), new: displayValue(d.new, secret, 80) };
    if (secret) row.change = marked || JSON.stringify(d.old) !== JSON.stringify(d.new) ? 'changed' : 'unchanged';
    return row;
  });
  const ranges = report.ranges.map((r) => ({ offset: hex(r.offset), length: r.length, region: r.region }));
  const headline = report.differs
    ? [named.length ? plural(named.length, 'value') + ' differ' : '', ranges.length ? plural(ranges.length, 'byte range') + ' not explained by a value' : '']
        .filter(Boolean)
        .join('; ')
    : 'The two files are identical in every value and byte.';
  return { headline, named, ranges, skipped: report.bytes_skipped ?? null, differs: report.differs };
}
