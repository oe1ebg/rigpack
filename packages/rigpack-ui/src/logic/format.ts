// Small formatting helpers shared by the views.

export function hex(value: number, digits = 6): string {
  return `0x${value.toString(16).toUpperCase().padStart(digits, '0')}`;
}

export function hexByte(b: number): string {
  return b.toString(16).toUpperCase().padStart(2, '0');
}

export function formatBytes(n: number): string {
  if (n < 1024) return `${n} bytes`;
  if (n < 1024 * 1024) return `${(n / 1024).toFixed(1)} KiB`;
  return `${(n / 1024 / 1024).toFixed(2)} MiB`;
}

/** A value as one line of text for a table cell or a diff row; long text is cut. */
export function shortValue(v: unknown, max = 60): string {
  let text: string;
  if (v === undefined) text = '(absent)';
  else if (typeof v === 'string') text = JSON.stringify(v);
  else text = JSON.stringify(v) ?? String(v);
  return text.length > max ? `${text.slice(0, max - 1)}…` : text;
}

/** The redaction marker of a secret value (SPEC R20): an object with exactly one key, `redacted`, equal to `true`. */
export function isRedacted(v: unknown): boolean {
  if (typeof v !== 'object' || v === null || Array.isArray(v)) return false;
  const keys = Object.keys(v);
  return keys.length === 1 && keys[0] === 'redacted' && (v as Record<string, unknown>)['redacted'] === true;
}

/** The text shown in place of the value of a secret field: defined once, used by every view and history text. */
export const REDACTED_TEXT = 'redacted';

/**
 * A value as display text. A secret field (one the core reports as redacted) always shows the placeholder, whatever the value is:
 * the marker or a plain value. Any other field gives the text of `shortValue`.
 */
export function displayValue(v: unknown, secret: boolean, max = 60): string {
  return secret ? REDACTED_TEXT : shortValue(v, max);
}

/** "3 findings", "1 finding". */
export function plural(n: number, one: string, many = `${one}s`): string {
  return `${n} ${n === 1 ? one : many}`;
}
