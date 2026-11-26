import type { RegionInfo as CoreRegion } from 'rigpack-js';
import { describe, expect, it } from 'vitest';
import {
  KINDS,
  PAGE_BYTES,
  byteMapOf,
  coverage,
  fileRegions,
  hexRows,
  kindCss,
  pageCount,
  segmentAt,
  segments,
  strip,
  tilingIssues,
} from '../../src/logic/bytemap.js';

const core = (key: string, kind: string, offset: number, size: number, parent: string | null = null, space = 'file'): CoreRegion =>
  ({ key, name: key.toUpperCase(), kind, format: 'f', offset, size, parent, space }) as unknown as CoreRegion;

describe('bytemap', () => {
  it('covers the image without gaps for a gap-free tiling', () => {
    const regions = fileRegions([core('a', 'structure', 0, 8), core('b', 'decoded', 8, 8)]);
    expect(tilingIssues(regions, 16)).toEqual([]);
    const segs = segments(regions, 16);
    expect(segs.map((s) => s.gap)).toEqual([false, false]);
    expect(coverage(segs).understood).toBe(100);
  });

  it('flags a gap and an overlap', () => {
    const gap = fileRegions([core('a', 'structure', 0, 4), core('b', 'decoded', 8, 4)]);
    expect(tilingIssues(gap, 16)).toEqual([
      { kind: 'gap', offset: 4, size: 4 },
      { kind: 'gap', offset: 12, size: 4 },
    ]);
    const overlap = fileRegions([core('a', 'structure', 0, 8), core('b', 'decoded', 6, 4)]);
    expect(tilingIssues(overlap, 10)).toEqual([{ kind: 'overlap', offset: 6, size: 2 }]);
  });

  it('keeps file regions only, maps unknown kinds to unknown, and nests sub-regions', () => {
    const regions = fileRegions([core('a', 'weird', 0, 8), core('d', 'decoded', 0, 4, 'a'), core('x', 'zero', 0, 4, null, 'derived')]);
    expect(regions.map((r) => r.key)).toEqual(['a', 'd']);
    expect(regions[0]?.kind).toBe('unknown');
    const segs = segments(regions, 10);
    expect(segs.map((s) => [s.key, s.kind, s.offset, s.size, s.gap])).toEqual([
      ['d', 'decoded', 0, 4, false],
      ['a', 'unknown', 4, 4, false],
      ['', 'unknown', 8, 2, true],
    ]);
  });

  it('finds the segment of a byte and tags the hex rows, a byte in no region being unknown', () => {
    const map = byteMapOf(new Uint8Array(20).fill(65), [core('a', 'structure', 0, 8)]);
    expect(segmentAt(map.segments, 3)?.key).toBe('a');
    expect(segmentAt(map.segments, 9)?.gap).toBe(true);
    expect(segmentAt(map.segments, 99)).toBeUndefined();
    const rows = hexRows(map.bytes, map.segments, 0, 20);
    expect(rows).toHaveLength(2);
    expect(rows[0]?.bytes[0]).toMatchObject({ hex: '41', char: 'A', kind: 'structure' });
    expect(rows[1]?.bytes[0]).toMatchObject({ offset: 16, kind: 'unknown' });
    expect(hexRows(new Uint8Array([0, 200]), [], 1, 5)[0]?.bytes[0]).toMatchObject({ char: '.', kind: 'unknown' });
  });

  it('draws a proportional strip, a legend and pages', () => {
    const cells = strip([
      { key: 'a', name: 'A', kind: 'structure', offset: 0, size: 99, gap: false },
      { key: 'b', name: 'B', kind: 'zero', offset: 99, size: 1, gap: false },
    ]);
    expect(cells[1]?.width).toBeGreaterThanOrEqual(0.4);
    expect(strip([])).toEqual([]);
    expect(coverage([]).rows).toEqual([]);
    expect(kindCss()).toContain('--c-structure');
    expect(KINDS).toHaveLength(5);
    expect(pageCount(0)).toBe(1);
    expect(pageCount(PAGE_BYTES + 1)).toBe(2);
  });
});
