// The byte map: the regions of a file as a tiling coloured by kind, with the coverage legend, and the hex rows of a page of the
// file. The five kinds and their colours are those of the format documentation; `unknown` is hatched.
import type { RegionInfo as CoreRegionInfo } from 'rigpack-js';
import { hexByte } from './format.js';

export const KINDS = ['structure', 'decoded', 'unused', 'zero', 'unknown'] as const;
export type Kind = (typeof KINDS)[number];

/** The colours of the documentation's byte map, for light and dark themes. */
export const KIND_COLOURS: Record<'light' | 'dark', Record<Kind, string> & { hatch: string }> = {
  light: { structure: '#a8c4f5', decoded: '#9bd8c6', unused: '#c4c9d2', zero: '#eceef2', unknown: '#e6ddcc', hatch: '#b3a78f' },
  dark: { structure: '#2f4f86', decoded: '#1f6f5c', unused: '#4a505b', zero: '#2c3038', unknown: '#40392d', hatch: '#7a6e58' },
};

export const KIND_LABELS: Record<Kind, string> = {
  structure: 'structure (container, headers, checksums)',
  decoded: 'decoded (values the spec names)',
  unused: 'unused (padding, reserved)',
  zero: 'zero (always zero)',
  unknown: 'unknown (not decoded)',
};

/** The CSS that defines the colours as custom properties; the components use `var(--c-<kind>)`. */
export function kindCss(): string {
  const vars = (c: Record<Kind, string> & { hatch: string }) => `${KINDS.map((k) => `--c-${k}:${c[k]};`).join('')}--hatch:${c.hatch};`;
  return (
    `:root{${vars(KIND_COLOURS.light)}}` +
    `@media (prefers-color-scheme: dark){:root:not([data-theme="light"]){${vars(KIND_COLOURS.dark)}}}` +
    `:root[data-theme="dark"]{${vars(KIND_COLOURS.dark)}}` +
    // a scheme forced by the shell's `data-rp-scheme` wins over the system setting and `data-theme`
    `:root[data-rp-scheme="light"],[data-rp-scheme="light"]{${vars(KIND_COLOURS.light)}}` +
    `:root[data-rp-scheme="dark"],[data-rp-scheme="dark"]{${vars(KIND_COLOURS.dark)}}`
  );
}

export interface RegionInfo {
  /** The region key of the pack's fields. */
  key: string;
  name: string;
  kind: Kind;
  offset: number;
  size: number;
  /** The key of the region that contains this one, as the spec nests them. */
  parent?: string;
}

function asKind(k: string): Kind {
  return (KINDS as readonly string[]).includes(k) ? (k as Kind) : 'unknown';
}

/** The regions of the file's own bytes, from the core's `regions`; the regions of a derived byte string are left out. */
export function fileRegions(list: readonly CoreRegionInfo[]): RegionInfo[] {
  return list
    .filter((r) => r.space === 'file')
    .map((r) => {
      const info: RegionInfo = { key: r.key, name: r.name, kind: asKind(r.kind), offset: r.offset, size: r.size };
      if (r.parent) info.parent = r.parent;
      return info;
    });
}

/** A piece of the map: a leaf region (one that has no sub-regions), or a gap between regions. */
export interface Segment {
  key: string;
  name: string;
  kind: Kind;
  offset: number;
  size: number;
  /** True for a stretch of the file that no region covers (a hole in the tiling). */
  gap: boolean;
}

/**
 * The tiling of a map: the leaf regions in offset order. A stretch of a region that its sub-regions do not cover is a
 * segment of that region's own kind (named "(rest)"); a stretch that no region covers at all is a `gap`.
 */
export function segments(regions: RegionInfo[], fileSize: number): Segment[] {
  const kids = new Map<string | undefined, RegionInfo[]>();
  for (const r of regions) {
    if (r.size <= 0) continue;
    const list = kids.get(r.parent) ?? [];
    list.push(r);
    kids.set(r.parent, list);
  }
  for (const list of kids.values()) list.sort((a, b) => a.offset - b.offset || a.key.localeCompare(b.key));
  const out: Segment[] = [];
  const fill = (start: number, end: number, owner: RegionInfo | undefined) => {
    if (end <= start) return;
    if (owner) out.push({ key: owner.key, name: `${owner.name} (rest)`, kind: owner.kind, offset: start, size: end - start, gap: false });
    else out.push({ key: '', name: '(not in a region)', kind: 'unknown', offset: start, size: end - start, gap: true });
  };
  const walk = (list: RegionInfo[], start: number, end: number, owner: RegionInfo | undefined) => {
    let at = start;
    for (const r of list) {
      fill(at, r.offset, owner);
      const sub = kids.get(r.key);
      if (sub) walk(sub, r.offset, r.offset + r.size, r);
      else out.push({ key: r.key, name: r.name, kind: r.kind, offset: r.offset, size: r.size, gap: false });
      at = Math.max(at, r.offset + r.size);
    }
    fill(at, end, owner);
  };
  walk(kids.get(undefined) ?? [], 0, fileSize, undefined);
  return out;
}

export interface TilingIssue {
  kind: 'gap' | 'overlap';
  offset: number;
  size: number;
}

/** The gaps and overlaps of the top-level regions of a file of `fileSize` bytes: empty for a gap-free tiling. */
export function tilingIssues(regions: RegionInfo[], fileSize: number): TilingIssue[] {
  const top = regions.filter((r) => r.parent === undefined && r.size > 0).sort((a, b) => a.offset - b.offset);
  const issues: TilingIssue[] = [];
  let at = 0;
  for (const r of top) {
    if (r.offset > at) issues.push({ kind: 'gap', offset: at, size: r.offset - at });
    else if (r.offset < at) issues.push({ kind: 'overlap', offset: r.offset, size: Math.min(at, r.offset + r.size) - r.offset });
    at = Math.max(at, r.offset + r.size);
  }
  if (at < fileSize) issues.push({ kind: 'gap', offset: at, size: fileSize - at });
  return issues;
}

export interface CoverageRow {
  kind: Kind;
  bytes: number;
  /** Share of the file, in percent. */
  share: number;
}

export interface Coverage {
  total: number;
  rows: CoverageRow[];
  /** Percent of bytes that are not `unknown`: what the spec understands. */
  understood: number;
}

/** The coverage legend: bytes and share per kind, counted on the segments (gaps count as unknown). */
export function coverage(segs: Segment[]): Coverage {
  const by: Record<Kind, number> = { structure: 0, decoded: 0, unused: 0, zero: 0, unknown: 0 };
  for (const s of segs) by[s.kind] += s.size;
  const total = KINDS.reduce((n, k) => n + by[k], 0);
  const rows = KINDS.filter((k) => by[k] > 0).map((kind) => ({ kind, bytes: by[kind], share: total ? (100 * by[kind]) / total : 0 }));
  return { total, rows, understood: total ? (100 * (total - by.unknown)) / total : 0 };
}

/** The map of a file: its regions, their segments and the coverage. */
export interface ByteMap {
  size: number;
  regions: RegionInfo[];
  segments: Segment[];
  coverage: Coverage;
  issues: TilingIssue[];
  bytes: Uint8Array;
}

export function byteMapOf(bytes: Uint8Array, list: readonly CoreRegionInfo[]): ByteMap {
  const regions = fileRegions(list);
  const segs = segments(regions, bytes.length);
  return { size: bytes.length, regions, segments: segs, coverage: coverage(segs), issues: tilingIssues(regions, bytes.length), bytes };
}

/** The strictly proportional strip of the map: each segment's share of the width, in percent, with a minimum so that none vanishes. */
export function strip(segs: Segment[], minPercent = 0.4): Array<{ segment: Segment; left: number; width: number }> {
  const total = segs.reduce((n, s) => n + s.size, 0) || 1;
  let left = 0;
  return segs.map((segment) => {
    const width = Math.max((100 * segment.size) / total, minPercent);
    const cell = { segment, left, width };
    left += width;
    return cell;
  });
}

/** The segment that contains a byte offset (binary search), or `undefined` past the end. */
export function segmentAt(segs: Segment[], offset: number): Segment | undefined {
  let lo = 0;
  let hi = segs.length - 1;
  while (lo <= hi) {
    const mid = (lo + hi) >> 1;
    const s = segs[mid];
    if (!s) return undefined;
    if (offset < s.offset) hi = mid - 1;
    else if (offset >= s.offset + s.size) lo = mid + 1;
    else return s;
  }
  return undefined;
}

export interface HexByte {
  offset: number;
  hex: string;
  char: string;
  kind: Kind;
}

export interface HexRow {
  offset: number;
  bytes: HexByte[];
}

export const BYTES_PER_ROW = 16;
export const PAGE_BYTES = 4096;

function printable(b: number): string {
  return b >= 0x20 && b < 0x7f ? String.fromCharCode(b) : '.';
}

/** Rows of hex for `[start, start + length)` of a file, each byte tagged with the kind of the segment it lies in (unknown outside any). */
export function hexRows(bytes: Uint8Array, segs: Segment[], start: number, length: number): HexRow[] {
  const end = Math.min(bytes.length, start + length);
  const rows: HexRow[] = [];
  for (let rowStart = start - (start % BYTES_PER_ROW); rowStart < end; rowStart += BYTES_PER_ROW) {
    const row: HexByte[] = [];
    for (let o = Math.max(rowStart, start); o < Math.min(rowStart + BYTES_PER_ROW, end); o++) {
      const b = bytes[o] ?? 0;
      row.push({ offset: o, hex: hexByte(b), char: printable(b), kind: segmentAt(segs, o)?.kind ?? 'unknown' });
    }
    rows.push({ offset: rowStart, bytes: row });
  }
  return rows;
}

export function pageCount(size: number, pageBytes = PAGE_BYTES): number {
  return Math.max(1, Math.ceil(size / pageBytes));
}
