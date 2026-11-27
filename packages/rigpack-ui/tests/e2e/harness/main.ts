// The harness page of the end-to-end test (SPEC R15, ADR 0030 step 3): it mounts the App from the package source with the
// API object of rigpack-js (built from the test product) and an in-memory Platform. It loads no module itself: rigpack-js
// does that when it is imported. The page offers the test one hook, `window.rigpackHarness`, to queue the files that
// `openFile` hands out and to read back what was saved. This is test code only.
import {
  build,
  channelLists,
  channelsDelete,
  channelsGet,
  channelsSet,
  check,
  detect,
  diff,
  documentFromYaml,
  documentToYaml,
  dump,
  exportDocument,
  identify,
  info,
  radios,
  read,
  regions,
  settingsGet,
  settingsSet,
} from 'rigpack-js';
import { mount } from '../../../src/index.ts';
import type { OpenedFile, Platform, RigpackApi, SaveRequest } from '../../../src/index.ts';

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
  settingsGet,
  settingsSet,
  radios,
  identify,
  read,
};

const queued: OpenedFile[] = [];
const saved: SaveRequest[] = [];
let transports = 0;

const platform: Platform = {
  openFile: async () => queued.shift() ?? null,
  saveFile: async (request) => {
    saved.push(request);
  },
  requestTransport: async () => {
    transports += 1;
    return null;
  },
};

/** What the test sees of a recorded save: text stays text, bytes stay bytes (as a number array). */
export interface RecordedSave {
  suggestedName: string;
  text: string | null;
  bytes: number[] | null;
}

export interface RigpackHarness {
  /** Queue a file that the next `openFile` hands out. */
  queueFile(name: string, bytes: number[]): void;
  saves(): RecordedSave[];
  transportCount(): number;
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
};

const target = document.getElementById('app');
if (!target) throw new Error('the harness page has no #app element');
mount({ target, api, platform });
document.documentElement.dataset['harness'] = 'ready';
