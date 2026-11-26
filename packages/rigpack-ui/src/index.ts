/// <reference types="vite/client" />
// `rigpack-ui`: the UI shell. `mount` starts the application in an element with the API object and the Platform the host
// provides. rigpack-js is not loaded here: the host imports it and hands the functions in.
import { mount as svelteMount } from 'svelte';
import App from './App.svelte';
import { createSession } from './logic/session.js';
import type { Session } from './logic/session.js';
import type { Platform, RigpackApi } from './logic/platform.js';

export * from './logic/index.js';
export { App };
export { default as BytesView } from './components/BytesView.svelte';
export { default as ChannelGrid } from './components/ChannelGrid.svelte';
export { default as DiffView } from './components/DiffView.svelte';
export { default as ExportImport } from './components/ExportImport.svelte';
export { default as FileBar } from './components/FileBar.svelte';
export { default as FindingsTable } from './components/FindingsTable.svelte';
export { default as Overview } from './components/Overview.svelte';
export { default as RadioPanel } from './components/RadioPanel.svelte';
export { default as SettingsForm } from './components/SettingsForm.svelte';

export interface MountOptions {
  target: HTMLElement;
  api: RigpackApi;
  platform: Platform;
  /** A session to use (tests, or a host that opens a file before the UI starts); a new one over `api` by default. */
  session?: Session;
}

export function mount(options: MountOptions): Session {
  const session = options.session ?? createSession(options.api);
  svelteMount(App, { target: options.target, props: { api: options.api, platform: options.platform, session } });
  return session;
}
