// The harness page of the end-to-end test (SPEC R15, ADR 0030 step 3): it mounts the App from the package source with the
// API object of rigpack-js (built from the test product) and an in-memory Platform. The page binds the test product's module
// through `initRigpack` (the glue finds its own module next to it) before it hands the API object over. The page offers the test one hook, `window.rigpackHarness`, to queue the files that
// `openFile` hands out and to read back what was saved. This is test code only.
import {
  build,
  channelLists,
  channelsAdd,
  channelsDelete,
  channelsDuplicate,
  channelsGet,
  channelsMove,
  channelsSet,
  channelsSetMany,
  check,
  detect,
  diff,
  documentFromYaml,
  documentToYaml,
  dump,
  exportDocument,
  identify,
  info,
  initRigpack,
  radios,
  read,
  regions,
  requestBluetoothDevice,
  settingsGet,
  settingsSet,
  webBluetooth,
} from 'rigpack-js';
import { createRawSnippet } from 'svelte';
import * as glue from '../../../../rigpack-js/wasm-pkg/rigpack_wasm.js';
import { mount } from '../../../src/index.ts';
import ProductView from './ProductView.svelte';
import secondTheme from './second-theme.css?inline';
import type { HostStorage, OpenedFile, Platform, RigpackApi, SaveRequest, TaskDefinition } from '../../../src/index.ts';
import type { RadioLog } from './fakeRadio.ts';

await initRigpack(glue);

// `?radio=fake` (opt-in): the radio functions of the browser form over the test module's fake radios and an in-memory granted
// folder. Without it the page is as before.
const params = new URLSearchParams(window.location.search);
const fakeRadio = params.get('radio') === 'fake' ? (await import('./fakeRadio.ts')).createFakeRadio() : null;
const write = fakeRadio?.writeImage;

const api: RigpackApi = {
  detect,
  check,
  info,
  exportDocument,
  build,
  diff,
  dump,
  regions,
  documentToYaml,
  documentFromYaml,
  channelLists,
  channelsGet,
  channelsSet,
  channelsDelete,
  channelsAdd,
  channelsDuplicate,
  channelsMove,
  channelsSetMany,
  settingsGet,
  settingsSet,
  radios: fakeRadio?.radios ?? radios,
  identify: fakeRadio?.identify ?? identify,
  read: fakeRadio?.read ?? read,
  ...(write ? { write } : {}),
};

const queued: OpenedFile[] = [];
const saved: SaveRequest[] = [];
let transports = 0;

const platform: Platform = {
  openFile: async () => queued.shift() ?? null,
  saveFile: async (request) => {
    saved.push(request);
  },
  requestTransport: async (radio, way) => {
    transports += 1;
    if (fakeRadio) return fakeRadio.requestTransport(radio);
    // the first awaited call, so the browser's chooser opens within the user gesture
    if (way === 'bluetooth') return webBluetooth(await requestBluetoothDevice(radio.id));
    return null;
  },
  ...(fakeRadio ? { requestBackup: () => fakeRadio.requestBackup() } : {}),
};

/** What the test sees of a recorded save: text stays text, bytes stay bytes (as a number array). */
export interface RecordedSave {
  suggestedName: string;
  text: string | null;
  bytes: number[] | null;
}

export type EditOp =
  | { fn: 'set'; slot: number | 'last'; values: Record<string, unknown> }
  | { fn: 'duplicate'; slot: number | 'last' }
  | { fn: 'add'; values: Record<string, unknown>; at?: number }
  | { fn: 'move'; slot: number | 'last'; to: number }
  | { fn: 'delete'; slots: Array<number | 'last'> };

export interface RigpackHarness {
  /** Queue a file that the next `openFile` hands out. */
  queueFile(name: string, bytes: number[]): void;
  saves(): RecordedSave[];
  transportCount(): number;
  /** The file that the core builds from a base file and one channel edit: what a save of the same edit must hold. */
  buildEdit(bytes: number[], list: string, slot: number, values: Record<string, unknown>): number[];
  /** The file that the core builds from a base file and a chain of edits; `slot: 'last'` is the entry the step before made. */
  buildOps(bytes: number[], list: string, ops: EditOp[]): number[];
  /** Fake radio mode only: arm the fake radio with the recorded sessions of a scenario for the next transport request. */
  armRadio(kind: 'stream' | 'packet', sessions: unknown[]): void;
  /** Fake radio mode only: what the fake radio and the granted folder saw. */
  radioLog(): RadioLog | null;
}

declare global {
  interface Window {
    rigpackHarness: RigpackHarness;
  }
}

window.rigpackHarness = {
  queueFile: (name, bytes) => {
    queued.push({ name, bytes: Uint8Array.from(bytes) });
  },
  saves: () =>
    saved.map((s) => ({
      suggestedName: s.suggestedName,
      text: typeof s.data === 'string' ? s.data : null,
      bytes: typeof s.data === 'string' ? null : Array.from(s.data),
    })),
  transportCount: () => transports,
  armRadio: (kind, sessions) => fakeRadio?.arm(kind, sessions),
  radioLog: () => fakeRadio?.log() ?? null,
  buildEdit: (bytes, list, slot, values) => {
    const base = Uint8Array.from(bytes);
    const doc = exportDocument(base, { lossless: true });
    const edited = channelsSet(doc, list, slot, values, { template: base });
    return Array.from(edited.data ?? []);
  },
  buildOps: (bytes, list, ops) => {
    let data = Uint8Array.from(bytes);
    let doc = exportDocument(data, { lossless: true });
    let last = -1;
    const at = (slot: number | 'last'): number => (slot === 'last' ? last : slot);
    for (const op of ops) {
      const edited =
        op.fn === 'set'
          ? channelsSet(doc, list, at(op.slot), op.values, { template: data })
          : op.fn === 'duplicate'
            ? channelsDuplicate(doc, list, at(op.slot), { template: data })
            : op.fn === 'add'
              ? channelsAdd(doc, list, op.values, op.at === undefined ? { template: data } : { template: data, at: op.at })
              : op.fn === 'move'
                ? channelsMove(doc, list, at(op.slot), op.to, { template: data })
                : channelsDelete(doc, list, op.slots.map(at), { template: data });
      if ((op.fn === 'duplicate' || op.fn === 'add') && 'slot' in edited && typeof edited.slot === 'number') last = edited.slot;
      if (op.fn === 'move') last = op.to;
      if (!edited.document || !edited.data) throw new Error(`the edit ${op.fn} was refused`);
      doc = edited.document;
      data = Uint8Array.from(edited.data);
    }
    return Array.from(data);
  },
};

// `shell=simplified`: synthetic tasks over the synthetic packs, and recent files and preferences kept in memory
const tasks: TaskDefinition[] = [
  {
    id: 'tc-rename',
    title: 'Rename a channel and set the squelch',
    intro: 'A made-up task of the toyclone pack.',
    steps: [
      { kind: 'edit-entries', title: 'Channel name', list: 'tc.channels' },
      { kind: 'edit-settings', title: 'Squelch', keys: ['squelch'] },
    ],
  },
  {
    id: 'tp-volume',
    title: 'Set the volume',
    steps: [
      { kind: 'edit-entries', title: 'Channels', list: 'tp.channels' },
      { kind: 'edit-settings', title: 'Volume', keys: ['volume'] },
    ],
  },
];
const recentFiles: OpenedFile[] = [];
const preferences = new Map<string, unknown>();
const host: HostStorage = {
  listRecent: async () => recentFiles.map((f) => ({ name: f.name, ref: f })),
  openRecent: async (entry) => entry.ref as OpenedFile,
  recordRecent: async (file) => {
    const at = recentFiles.findIndex((f) => f.name === file.name);
    if (at >= 0) recentFiles.splice(at, 1);
    recentFiles.unshift(file);
  },
  clearRecent: async () => {
    recentFiles.length = 0;
  },
  getPreference: async (key) => preferences.get(key),
  setPreference: async (key, value) => {
    preferences.set(key, value);
  },
};

const target = document.getElementById('app');
if (!target) throw new Error('the harness page has no #app element');
// URL parameters: shell=advanced|simplified, product=view, theme=second, scheme=dark|light, density=compact, radio=fake. Without them the page is as before.
const root = document.documentElement;
const scheme = params.get('scheme') === 'dark' ? 'dark' : params.get('scheme') === 'light' ? 'light' : undefined;
const density = params.get('density') === 'compact' ? 'compact' : undefined;
if (scheme) root.dataset['rpScheme'] = scheme;
if (density) root.dataset['rpDensity'] = density;
if (params.get('theme') === 'second') {
  root.dataset['rpTheme'] = 'second';
  const style = document.createElement('style');
  style.textContent = secondTheme;
  document.head.append(style);
}
const header =
  params.get('theme') === 'second' ? createRawSnippet(() => ({ render: () => '<span data-product-header>Product header of the second theme</span>' })) : undefined;
// `product=view`: one navigation entry and one product view over toyclone, for the advanced shell
const product =
  params.get('product') === 'view'
    ? {
        navigation: [{ id: 'rename', label: 'Product rename', view: 'rename' }],
        views: [{ id: 'rename', label: 'Product rename', component: ProductView, needsDocument: true }],
      }
    : {};
mount({
  target,
  api,
  platform,
  ...product,
  ...(params.get('shell') === 'advanced' ? { shell: 'advanced' as const } : {}),
  ...(params.get('shell') === 'simplified' ? { shell: 'simplified' as const, host, tasks } : {}),
  ...(scheme ? { scheme } : {}),
  ...(density ? { density } : {}),
  ...(header ? { header } : {}),
});
document.documentElement.dataset['harness'] = 'ready';
