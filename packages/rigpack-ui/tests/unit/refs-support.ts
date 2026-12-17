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
