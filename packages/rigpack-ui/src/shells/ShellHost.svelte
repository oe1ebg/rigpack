<script lang="ts">
  // Holds the one session and the one shared UI state while the user moves between the shells.
  import { onDestroy, tick, untrack } from 'svelte';
  import type { Snippet } from 'svelte';
  import App from '../App.svelte';
  import { readShellPreference, storeShellPreference } from '../logic/host.js';
  import type { HostStorage, RecentList, ShellChoice } from '../logic/host.js';
  import type { Platform, RigpackApi } from '../logic/platform.js';
  import type { Session } from '../logic/session.js';
  import { labelsOf } from '../state/tasks.js';
  import type { ShellLabels, TaskDefinition } from '../state/tasks.js';
  import type { NavigationEntry, ProductView } from '../state/navigation.js';
  import type { UiStore } from '../state/ui.js';
  import AdvancedShell from './AdvancedShell.svelte';
  import SimplifiedShell from './SimplifiedShell.svelte';

  interface Props {
    api: RigpackApi;
    platform: Platform;
    session: Session;
    ui: UiStore;
    recent: RecentList;
    /** `null`: the stored shell, or the App without one. */
    shell: 'app' | ShellChoice | null;
    host?: HostStorage | undefined;
    scheme?: 'light' | 'dark' | undefined;
    density?: 'comfortable' | 'compact' | undefined;
    header?: Snippet | undefined;
    tasks?: readonly TaskDefinition[] | undefined;
    taskIntro?: Snippet<[TaskDefinition]> | undefined;
    labels?: ShellLabels | undefined;
    /** Advanced shell only: product navigation entries. */
    navigation?: readonly NavigationEntry[] | undefined;
    /** Advanced shell only: product views. */
    views?: readonly ProductView[] | undefined;
  }
  let { api, platform, session, ui, recent, shell, host, scheme, density, header, tasks = [], taskIntro, labels, navigation, views }: Props = $props();

  const names = $derived(labelsOf(labels));
  let current: 'app' | ShellChoice | null = $state(untrack(() => shell));
  let root: HTMLElement | undefined = $state();

  untrack(() => {
    if (shell === null) void readShellPreference(host).then((stored) => (current = stored ?? 'app'));
  });

  // a file opened, replaced or closed starts the selection and the task again, whichever shell is shown; a step of the history
  // that brought or removed entries clears the selection
  let { source, restored } = untrack(() => session.state);
  onDestroy(
    untrack(() =>
      session.subscribe((st) => {
        if (st.source !== source) ui.reset();
        else if (st.restored !== restored && st.restored?.structural) ui.selectEntry(null);
        ({ source, restored } = st);
      }),
    ),
  );

  async function switchTo(next: ShellChoice): Promise<void> {
    current = next;
    void storeShellPreference(host, next);
    await tick();
    root?.querySelector<HTMLElement>('[data-rp-heading]')?.focus();
  }
</script>

<div bind:this={root}>
  {#if current === 'simplified'}
    <SimplifiedShell
      {api}
      {platform}
      {session}
      {ui}
      {recent}
      {scheme}
      {density}
      {header}
      {tasks}
      {taskIntro}
      labels={names}
      onswitch={() => switchTo('advanced')}
    />
  {:else if current === 'advanced'}
    <AdvancedShell {api} {platform} {session} {ui} {scheme} {density} {header} {navigation} {views} switchLabel={names.simplifiedView} onswitch={() => switchTo('simplified')} />
  {:else if current === 'app'}
    <App {api} {platform} {session} />
  {/if}
</div>
