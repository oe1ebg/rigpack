// View model of the findings of `check`: errors first, then warnings, in the order the core reports them within a severity.
import type { CheckReport, Finding } from 'rigpack-js';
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
    .map(({ f }) => ({ severity: f.severity, code: f.code, rule: f.rule, where: whereOf(f), message: f.message }));
  const errors = findings.filter((f) => f.severity === 'error').length;
  const warnings = findings.length - errors;
  const headline =
    findings.length === 0
      ? 'no findings'
      : [errors ? plural(errors, 'error') : '', warnings ? plural(warnings, 'warning') : ''].filter(Boolean).join(', ');
  return { errors, warnings, headline, level: errors ? 'error' : warnings ? 'warning' : 'ok', items };
}
