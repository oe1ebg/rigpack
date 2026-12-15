/// <reference types="vite/client" />
// `rigpack-ui`: the UI shell. `mount` starts the application in an element with the API object and the Platform the host
// provides. rigpack-js is not loaded here: the host imports it and hands the functions in.
import { mount as svelteMount } from 'svelte';
import type { Snippet } from 'svelte';
import App from './App.svelte';
import AdvancedShell from './shells/AdvancedShell.svelte';
import { createSession } from './logic/session.js';
import type { Session } from './logic/session.js';
import type { Platform, RigpackApi } from './logic/platform.js';

export * from './logic/index.js';
export { App, AdvancedShell };
export { default as EntryTable } from './shells/EntryTable.svelte';
export { default as Inspector } from './shells/Inspector.svelte';
export { default as StatusLine } from './shells/StatusLine.svelte';
export * from './state/find.js';
export * from './state/ui.js';
export { default as BytesView } from './components/BytesView.svelte';
export { default as ChannelGrid } from './components/ChannelGrid.svelte';
export { default as DiffView } from './components/DiffView.svelte';
export { default as ExportImport } from './components/ExportImport.svelte';
export { default as FileBar } from './components/FileBar.svelte';
export { default as FindingsTable } from './components/FindingsTable.svelte';
export { default as Overview } from './components/Overview.svelte';
export { default as RadioPanel } from './components/RadioPanel.svelte';
export { default as SettingsForm } from './components/SettingsForm.svelte';
export { default as WritePanel } from './components/WritePanel.svelte';

export interface MountOptions {
  target: HTMLElement;
  api: RigpackApi;
  platform: Platform;
  /** A session to use (tests, or a host that opens a file before the UI starts); a new one over `api` by default. */
  session?: Session;
  /** The shell to start: the existing `App` (the default) or the `advanced` shell over the same session. */
  shell?: 'app' | 'advanced';
  /** Advanced shell only: the colour scheme (the system setting decides without it). */
  scheme?: 'light' | 'dark';
  /** Advanced shell only: the density (comfortable by default). */
  density?: 'comfortable' | 'compact';
  /** Advanced shell only: content of the named `header` layout slot. */
  header?: Snippet;
}

export function mount(options: MountOptions): Session {
  const session = options.session ?? createSession(options.api);
  const base = { api: options.api, platform: options.platform, session };
  if (options.shell === 'advanced') {
    svelteMount(AdvancedShell, { target: options.target, props: { ...base, scheme: options.scheme, density: options.density, header: options.header } });
  } else {
    svelteMount(App, { target: options.target, props: base });
  }
  return session;
}
