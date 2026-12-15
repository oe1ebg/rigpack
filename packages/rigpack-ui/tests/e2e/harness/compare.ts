// The comparison page of the harness (SPEC R15, ADR 0043 step 4): the synthetic channel grid of a toyclone fixture three times,
// on the kit's own widgets, on bits-ui and on melt, each with the same editable enum column and the same row action. The test
// queues a fixture through `window.rigpackCompare.load`. The candidates are devDependencies used here only; no file of the
// package's source tree imports them. This is test code only.
import { mount } from 'svelte';
import type { Component } from 'svelte';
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
  initRigpack,
  radios,
  read,
  regions,
  settingsGet,
  settingsSet,
} from 'rigpack-js';
import * as glue from '../../../../rigpack-js/wasm-pkg/rigpack_wasm.js';
import { columnsOf, createSession } from '../../../src/index.ts';
import type { RigpackApi } from '../../../src/index.ts';
import '../../../src/design/tokens.css';
import secondTheme from './second-theme.css?inline';
import Bits from './Bits.svelte';
import Melt from './Melt.svelte';
import Own from './Own.svelte';

await initRigpack(glue);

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

interface Row {
  id: number;
  label: string;
  value: string;
}
interface Candidate {
  title: string;
  component: Component<{ rows: Row[]; field: string; choices: string[] }>;
}
const candidates: Candidate[] = [
  { title: 'Own widgets', component: Own },
  { title: 'bits-ui', component: Bits },
  { title: 'melt', component: Melt },
];

declare global {
  interface Window {
    rigpackCompare: { load(name: string, bytes: number[]): void };
  }
}

const params = new URLSearchParams(window.location.search);
const root = document.documentElement;
const scheme = params.get('scheme');
if (scheme === 'dark' || scheme === 'light') root.dataset['rpScheme'] = scheme;
if (params.get('density') === 'compact') root.dataset['rpDensity'] = 'compact';
if (params.get('theme') === 'second') {
  root.dataset['rpTheme'] = 'second';
  const style = document.createElement('style');
  style.textContent = secondTheme;
  document.head.append(style);
}

const app = document.getElementById('app');
if (!app) throw new Error('the comparison page has no #app element');

window.rigpackCompare = {
  load(name, bytes) {
    const session = createSession(api);
    if (!session.open(name, Uint8Array.from(bytes))) throw new Error(session.state.error ?? 'the file was refused');
    const list = session.lists()[0];
    if (!list) throw new Error('the file has no editable list');
    const got = session.channels(list.list);
    if (!got.ok) throw new Error(got.error);
    const columns = columnsOf(got.value);
    const field = columns.find((c) => c.kind === 'choice' && c.editable);
    const label = columns.find((c) => c.kind === 'text');
    if (!field || !label) throw new Error('the list has no text column or no enum column');
    const rows: Row[] = (got.value.entries as Array<Record<string, unknown>>).slice(0, 5).map((e, id) => ({
      id,
      label: String(e[label.key]),
      value: String(e[field.key]),
    }));
    app.replaceChildren();
    const heading = document.createElement('h1');
    heading.textContent = 'Component base comparison';
    app.append(heading);
    for (const { title, component } of candidates) {
      const section = document.createElement('section');
      section.setAttribute('aria-label', title);
      section.dataset['choices'] = JSON.stringify(field.choices ?? []);
      section.dataset['rows'] = String(rows.length);
      const h2 = document.createElement('h2');
      h2.textContent = title;
      const target = document.createElement('div');
      section.append(h2, target);
      app.append(section);
      mount(component, { target, props: { rows, field: field.key, choices: field.choices ?? [] } });
    }
    root.dataset['compare'] = 'ready';
  },
};
