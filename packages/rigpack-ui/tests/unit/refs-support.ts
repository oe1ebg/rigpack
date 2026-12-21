// Made-up reference data of the unit tests: two target lists and a name column.
import type { ChannelList, ChannelsGetResult, ColumnReference, FieldInfo } from 'rigpack-js';
import { resolveRefs } from '../../src/logic/refs.js';
import type { Resolved } from '../../src/logic/refs.js';

export const info = (key: string, type: string, over: Partial<FieldInfo> = {}): FieldInfo =>
  ({ key, type, choices: null, range: null, unit: null, read_only: false, editable: true, blocked_by: null, condition: null, effects: [], ...over }) as FieldInfo;

export const meta = (list: string, address: ChannelList['address'] = 'position'): ChannelList => ({ list, path: list, address, fixed_size: null, create: true, delete: true });

export const got = (list: string, entries: Record<string, unknown>[], columns: FieldInfo[] = [info('name', 'ascii')]): ChannelsGetResult => ({
  pack: 'made',
  list,
  count: entries.length,
  columns,
  entries,
  locked: [],
});

export const LISTS = [meta('aa'), meta('bb', 'id')];
export const DATA: Record<string, ChannelsGetResult> = {
  aa: got('aa', [{ name: 'One' }, { name: 'Two' }, { name: '' }, { name: 'Two' }]),
  bb: got('bb', [{ id: 5, name: 'Five', mode: 'x' }, { id: 7, name: 'Seven', mode: 'y' }], [info('name', 'ascii'), info('mode', 'u8', { choices: ['x', 'y'] })]),
};

export const ref = (list: string, over: Partial<ColumnReference> = {}): ColumnReference => ({ list, base: 0, none: [], ...over });

export const resolve = (...references: ColumnReference[]): Resolved[] => resolveRefs(references, LISTS, (l) => DATA[l] ?? null);

// A target list whose entries have a name, a numeric substitute (kHz, shown in MHz) and a text substitute: a present name,
// an empty name, a whitespace-only name, a missing name, and a zero substitute.
export const SUB_LISTS = [meta('ss')];
export const SUB_DATA: Record<string, ChannelsGetResult> = {
  ss: got(
    'ss',
    [
      { name: 'Alpha', freq: 145500, code: 'a1' },
      { name: '', freq: 433000, code: 'b2' },
      { name: '   ', freq: 0, code: '' },
      { freq: 1000, code: '  ' },
      { name: '', freq: 7, code: 'c3' },
    ],
    [info('name', 'ascii'), info('freq', 'u32', { display_unit: 'MHz', display_format: { divisor: 1000, decimals: 3 } }), info('code', 'ascii')],
  ),
};

/** The references to {@link SUB_DATA}, resolved. */
export const resolveSub = (...references: ColumnReference[]): Resolved[] => resolveRefs(references, SUB_LISTS, (l) => SUB_DATA[l] ?? null);
