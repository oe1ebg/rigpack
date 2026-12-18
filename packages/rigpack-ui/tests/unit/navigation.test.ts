import { describe, expect, it } from 'vitest';
import { buildNavigation, checkProductOptions } from '../../src/state/navigation.js';
import type { NavigationEntry, ProductView } from '../../src/state/navigation.js';
import Probe from './ProductViewProbe.svelte';

const view = (id: string, over: Partial<ProductView> = {}): ProductView => ({ id, label: `View ${id}`, component: Probe, needsDocument: true, ...over });
const lists = [{ list: 'tc.channels' }, { list: 'tc.zones' }];
const kit = (items: ReturnType<typeof buildNavigation>) => items.map((i) => i.label);

describe('buildNavigation', () => {
  it('is the kit navigation without product options', () => {
    expect(kit(buildNavigation({ lists, hasDocument: true, writer: false }))).toEqual([
      'Findings',
      'Overview',
      'tc.channels',
      'tc.zones',
      'Settings',
      'Bytes',
      'Diff',
      'Export / import',
      'Read',
    ]);
    expect(kit(buildNavigation({ lists: [], hasDocument: true, writer: true }))).toContain('Lists');
    expect(kit(buildNavigation({ lists: [], hasDocument: true, writer: true })).at(-1)).toBe('Write');
    expect(kit(buildNavigation({ lists: [], hasDocument: false, writer: false }))).not.toContain('Lists');
  });

  it('puts product entries in the place of the list entries, with their labels, and leaves out an unknown list', () => {
    const navigation: NavigationEntry[] = [
      { id: 'a', label: 'Zones', list: 'tc.zones' },
      { id: 'b', label: 'Gone', list: 'tc.none' },
      { id: 'c', label: 'Mine', view: 'mine' },
    ];
    const items = buildNavigation({ lists, hasDocument: true, navigation, views: [view('mine', { needsDocument: false })], writer: false });
    expect(kit(items)).toEqual(['Findings', 'Overview', 'Zones', 'Mine', 'Settings', 'Bytes', 'Diff', 'Export / import', 'Read']);
    expect(items[2]).toMatchObject({ view: 'list', list: 'tc.zones' });
    expect(items[3]).toMatchObject({ view: 'product', product: 'mine', needsFile: false });
  });

  it('lists a view that no entry names after the list entries', () => {
    const items = buildNavigation({ lists, hasDocument: true, views: [view('v1')], writer: false });
    expect(kit(items).slice(2, 5)).toEqual(['tc.channels', 'tc.zones', 'View v1']);
    expect(items[4]).toMatchObject({ product: 'v1', needsFile: true });
  });
});

describe('checkProductOptions', () => {
  it('accepts no options and good options', () => {
    expect(() => checkProductOptions(undefined, undefined)).not.toThrow();
    expect(() => checkProductOptions([{ id: 'n', label: 'N', view: 'v' }, { id: 'm', label: 'M', list: 'tc.channels' }], [view('v')])).not.toThrow();
  });

  it('names the offending id', () => {
    expect(() => checkProductOptions([{ id: 'n', label: 'N', list: 'a' }, { id: 'n', label: 'M', list: 'b' }], [])).toThrow(/"n"/);
    expect(() => checkProductOptions([], [view('v'), view('v')])).toThrow(/"v"/);
    expect(() => checkProductOptions([{ id: 'n', label: 'N', view: 'missing' }], [view('v')])).toThrow(/missing/);
    expect(() => checkProductOptions(undefined, [view('v', { label: '  ' })])).toThrow(/"v"/);
    expect(() => checkProductOptions(undefined, [{ id: 'v', label: 'V', needsDocument: false } as unknown as ProductView])).toThrow(/"v"/);
  });

  it('refuses an entry with both or neither of list and view', () => {
    expect(() => checkProductOptions([{ id: 'n', label: 'N', list: 'a', view: 'v' } as unknown as NavigationEntry], [view('v')])).toThrow(/"n"/);
    expect(() => checkProductOptions([{ id: 'n', label: 'N' } as unknown as NavigationEntry], [])).toThrow(/"n"/);
  });

  it('rejects at type-check time an entry with both or neither', () => {
    // @ts-expect-error both list and view
    const both: NavigationEntry = { id: 'n', label: 'N', list: 'a', view: 'v' };
    // @ts-expect-error neither list nor view
    const neither: NavigationEntry = { id: 'n', label: 'N' };
    expect([both, neither]).toHaveLength(2);
  });
});
