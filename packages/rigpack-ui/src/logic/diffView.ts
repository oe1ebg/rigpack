// View model of `diff`: the named values that differ, then the byte ranges no named value explains.
import type { DiffReport } from 'rigpack-js';
import { hex, plural, shortValue } from './format.js';

export interface DiffRowNamed {
  path: string;
  old: string;
  new: string;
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

export function describeDiff(report: DiffReport | null): DiffView {
  if (!report) return { headline: '', named: [], ranges: [], skipped: null, differs: false };
  const named = report.named.map((d) => ({ path: d.path, old: shortValue(d.old, 80), new: shortValue(d.new, 80) }));
  const ranges = report.ranges.map((r) => ({ offset: hex(r.offset), length: r.length, region: r.region }));
  const headline = report.differs
    ? [named.length ? plural(named.length, 'value') + ' differ' : '', ranges.length ? plural(ranges.length, 'byte range') + ' not explained by a value' : '']
        .filter(Boolean)
        .join('; ')
    : 'The two files are identical in every value and byte.';
  return { headline, named, ranges, skipped: report.bytes_skipped ?? null, differs: report.differs };
}
