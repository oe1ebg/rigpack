<script lang="ts">
  // The task-oriented shell (ADR 0043): a landing page and guided tasks over the same session as the advanced shell. It edits
  // offline and has no control that changes a radio.
  import { untrack } from 'svelte';
  import type { Snippet } from 'svelte';
  import StatePanel from '../components/StatePanel.svelte';
  import type { RecentEntry, RecentList } from '../logic/host.js';
  import type { Platform, RigpackApi } from '../logic/platform.js';
  import type { PendingKind, Session, SessionState } from '../logic/session.js';
  import { DEFAULT_LABELS, startTask } from '../state/tasks.js';
  import type { ShellLabels, TaskDefinition } from '../state/tasks.js';
  import { createUiState } from '../state/ui.js';
  import type { UiState, UiStore } from '../state/ui.js';
  import Landing from './Landing.svelte';
  import ShellSwitch from './ShellSwitch.svelte';
  import TaskFrame from './TaskFrame.svelte';
  import '../app.css';
  import '../design/tokens.css';
  import './svar.css';

  interface Props {
    api: RigpackApi;
    platform: Platform;
    session: Session;
    recent: RecentList;
    ui?: UiStore | undefined;
    scheme?: 'light' | 'dark' | undefined;
    density?: 'comfortable' | 'compact' | undefined;
    header?: Snippet | undefined;
    tasks?: readonly TaskDefinition[] | undefined;
    taskIntro?: Snippet<[TaskDefinition]> | undefined;
    labels?: Required<ShellLabels> | undefined;
    onswitch?: (() => void) | undefined;
  }
  let { api, platform, session, recent, ui: shared, scheme, density, header, tasks = [], taskIntro, labels = DEFAULT_LABELS, onswitch }: Props = $props();

  const store = untrack(() => shared ?? createUiState());
  let st: SessionState = $state.raw(untrack(() => session.state));
  let ui: UiState = $state.raw(store.state);
  $effect(() => session.subscribe((v) => (st = v)));
  $effect(() => store.subscribe((v) => (ui = v)));
  untrack(() => void recent.refresh());

  /** What waits for the answer of the user because it would drop unsaved edits. */
  let guard: { run: () => unknown } | null = $state.raw(null);
  let recentError: string | null = $state(null);
  let cancelGuard: HTMLElement | undefined = $state();
  $effect(() => cancelGuard?.focus());

  /** The close guard: ask before unsaved edits are dropped. */
  function guarded(run: () => unknown): void {
    recentError = null;
    if (st.dirty) guard = { run };
    else void run();
  }

  function proceed(): void {
    const run = guard?.run;
    guard = null;
    void run?.();
  }

  const openFile = (): void => guarded(() => session.openWith(platform));

  async function reopen(entry: RecentEntry): Promise<void> {
    try {
      const file = await recent.open(entry);
      if (file) session.open(file.name, file.bytes);
      else recentError = `${entry.name} cannot be opened`;
    } catch (e) {
      recentError = `${entry.name} cannot be opened: ${e instanceof Error ? e.message : String(e)}`;
    }
  }

  function start(definition: TaskDefinition, kit: boolean): void {
    store.setTask(startTask(api, session, definition, kit));
  }

  const WAITING: Record<PendingKind, string> = {
    open: 'Waiting for a file to open…',
    import: 'Waiting for a document to import…',
    compare: 'Waiting for a file to compare…',
  };
</script>

<div class="rp-shell rp-simple" data-rp-scheme={scheme} data-rp-density={density}>
  <header class="top">
    {#if header}
      <div data-rp-heading tabindex="-1">{@render header()}</div>
    {:else}
      <h1 data-rp-heading tabindex="-1">rigpack</h1>
      <span class="muted">codeplug files and radio documents</span>
    {/if}
  </header>

  <div class="toolbar" role="toolbar" aria-label="Actions">
    <button type="button" onclick={openFile} disabled={st.pending.includes('open')}>Open</button>
    {#if st.source}
      <button type="button" onclick={() => session.undo()} disabled={!st.canUndo}>Undo</button>
      <button type="button" onclick={() => session.redo()} disabled={!st.canRedo}>Redo</button>
      <button type="button" onclick={() => session.guardSave(session.saveEdited(platform))}>Save edited file</button>
      {#if st.forceSave}<button type="button" onclick={() => session.guardSave(session.saveWithErrors(platform))}>Save with errors</button>{/if}
      <button type="button" onclick={() => guarded(() => session.close())}>Close file</button>
    {/if}
    {#if onswitch}<ShellSwitch label={labels.advancedView} {onswitch} />{/if}
  </div>

  <main>
    {#if guard}
      <div class="banner" role="alertdialog" aria-label="Unsaved edits">
        <span>The file has edits that are not saved. Discard them?</span>
        <button type="button" onclick={proceed}>Discard the edits</button>
        <button type="button" bind:this={cancelGuard} onclick={() => (guard = null)}>Keep the file open</button>
      </div>
    {/if}
    {#if st.error}
      <div class="banner error" role="alert">
        <span>{st.error}</span>
        <button type="button" onclick={() => session.clearError()}>Dismiss</button>
      </div>
    {/if}
    {#if recentError}
      <div class="banner error" role="alert">
        <span>{recentError}</span>
        <button type="button" onclick={() => (recentError = null)}>Dismiss</button>
      </div>
    {/if}
    {#each st.pending as kind (kind)}
      <StatePanel kind="loading" text={WAITING[kind]} actions={[{ label: 'Cancel', run: () => session.cancel(kind) }]} />
    {/each}
    {#if st.staleCheck !== null}
      <StatePanel
        kind="error"
        text={`The check failed (${st.staleCheck}). The findings shown belong to an earlier state of the document.`}
        actions={[{ label: 'Check again', run: () => session.recheck() }]}
      />
    {/if}

    {#if ui.task && st.document}
      <TaskFrame {api} {session} {store} {st} {ui} task={ui.task} {taskIntro} />
    {:else}
      <Landing {st} {session} {tasks} {labels} {recent} radio={ui.radio} onopen={openFile} onrecent={(e) => guarded(() => reopen(e))} onstart={start} />
    {/if}
  </main>
</div>

<style>
  .rp-shell {
    --bg: var(--rp-color-bg);
    --panel: var(--rp-color-surface);
    --text: var(--rp-color-text);
    --muted: var(--rp-color-muted);
    --line: var(--rp-color-line);
    --accent: var(--rp-color-accent);
    --accent-text: var(--rp-color-accent-text);
    --err: var(--rp-color-error);
    --warn: var(--rp-color-warn);
    --ok: var(--rp-color-ok);
    --sel: var(--rp-color-selected);
    --stroke: var(--rp-color-bg);
    min-height: 100vh;
    background: var(--rp-color-bg);
    color: var(--rp-color-text);
    font-family: var(--rp-font-family);
    font-size: var(--rp-text-md);
  }
  .rp-shell[data-rp-scheme='light'] {
    color-scheme: light;
  }
  .rp-shell[data-rp-scheme='dark'] {
    color-scheme: dark;
  }
  .rp-shell :global(:focus-visible) {
    outline: var(--rp-focus-width) solid var(--rp-focus-color);
    outline-offset: var(--rp-focus-offset);
  }
  .rp-shell :global(button),
  .rp-shell :global(input),
  .rp-shell :global(select) {
    font-family: inherit;
    border-radius: var(--rp-radius);
  }
  .rp-shell :global(:is(button, select, input:not([type='checkbox'], [type='radio'])):not(.wx-willow-theme *)) {
    box-sizing: border-box;
    min-height: var(--rp-control-height);
    padding-block: 0;
  }
  .top,
  .toolbar {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--rp-space-2);
    padding: var(--rp-space-2) var(--rp-space-4);
  }
  .top h1 {
    margin: 0;
    font-size: var(--rp-text-lg);
  }
  .toolbar {
    border-block: 1px solid var(--rp-color-line);
    background: var(--rp-color-surface);
  }
  main {
    padding: var(--rp-space-3) var(--rp-space-4);
    overflow-wrap: break-word;
  }
</style>
