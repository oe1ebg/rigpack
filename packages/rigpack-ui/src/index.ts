/// <reference types="vite/client" />
// `rigpack-ui`: the UI shell. `mount` starts the application in an element with the API object and the Platform the host
// provides. rigpack-js is not loaded here: the host imports it and hands the functions in.
import { mount as svelteMount } from 'svelte';
import type { Snippet } from 'svelte';
import App from './App.svelte';
import AdvancedShell from './shells/AdvancedShell.svelte';
import ShellHost from './shells/ShellHost.svelte';
import { createRecentList, recordingPlatform, recordOpens } from './logic/host.js';
import type { HostStorage } from './logic/host.js';
import { createUiState } from './state/ui.js';
import type { ShellLabels, TaskDefinition } from './state/tasks.js';
import { checkProductOptions } from './state/navigation.js';
import type { NavigationEntry, ProductView } from './state/navigation.js';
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
export * from './state/tasks.js';
export * from './state/navigation.js';
export { default as SimplifiedShell } from './shells/SimplifiedShell.svelte';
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
  /**
   * The shell to start: the existing `App`, the `advanced` shell or the `simplified` shell. Without it the stored shell of
   * `host` starts, and without one the `App`.
   */
  shell?: 'app' | 'advanced' | 'simplified';
  /** Advanced and simplified shell: the colour scheme (the system setting decides without it). */
  scheme?: 'light' | 'dark';
  /** Advanced and simplified shell: the density (comfortable by default). */
  density?: 'comfortable' | 'compact';
  /** Advanced and simplified shell: content of the named `header` layout slot. */
  header?: Snippet;
  /** Recent files and stored preferences. */
  host?: HostStorage;
  /** The guided tasks of the product, for the simplified shell. */
  tasks?: readonly TaskDefinition[];
  /** Simplified shell: content of the `taskIntro` layout slot, above the first step of a task. */
  taskIntro?: Snippet<[TaskDefinition]>;
  /** The product's terms for the kit's entries and the shell switch. */
  labels?: ShellLabels;
  /**
   * Advanced shell: navigation entries of the product, in the place of the derived list entries. The simplified shell and the
   * App ignore them.
   */
  navigation?: readonly NavigationEntry[];
  /** Advanced shell: views of the product, shown in the workspace. The simplified shell and the App ignore them. */
  views?: readonly ProductView[];
}

export function mount(options: MountOptions): Session {
  // a malformed option throws before anything is mounted
  checkProductOptions(options.navigation, options.views);
  const session = options.session ?? createSession(options.api);
  const { host, target } = options;
  const recent = createRecentList(host);
  const platform = host ? recordingPlatform(options.platform, (f) => void recent.record(f)) : options.platform;
  if (host) recordOpens(session, (f) => void recent.record(f));
  const base = { api: options.api, platform, session };
  const stored = options.shell === undefined && host?.getPreference !== undefined;
  if (!stored && (options.shell === undefined || options.shell === 'app')) {
    svelteMount(App, { target, props: base });
  } else {
    svelteMount(ShellHost, {
      target,
      props: {
        ...base,
        ui: createUiState(),
        shell: options.shell ?? null,
        host,
        recent,
        scheme: options.scheme,
        density: options.density,
        header: options.header,
        tasks: options.tasks,
        taskIntro: options.taskIntro,
        labels: options.labels,
        navigation: options.navigation,
        views: options.views,
      },
    });
  }
  return session;
}
