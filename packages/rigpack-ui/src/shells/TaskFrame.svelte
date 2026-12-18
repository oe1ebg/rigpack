<script lang="ts">
  // The frame of a task: step number and title, Back, Next and Cancel, the editor of the step and the review at the end. The
  // task itself is in the shared UI state.
  import { tick, untrack } from 'svelte';
  import type { Snippet } from 'svelte';
  import { Willow } from '@svar-ui/svelte-grid';
  import FindingsSection from '../components/FindingsSection.svelte';
  import FindingsTable from '../components/FindingsTable.svelte';
  import SettingsForm from '../components/SettingsForm.svelte';
  import StatePanel from '../components/StatePanel.svelte';
  import { columnsOf } from '../logic/channels.js';
  import { describeDiff } from '../logic/diffView.js';
  import type { Rec } from '../logic/doc.js';
  import { attempt } from '../logic/errors.js';
  import { summarize } from '../logic/findings.js';
  import type { RigpackApi } from '../logic/platform.js';
  import type { Session, SessionState } from '../logic/session.js';
  import { secretKeys } from '../logic/settingsForm.js';
  import { imageOf, reachOf, returnTo, settingsSubset } from '../state/tasks.js';
  import type { ActiveTask, HistoryReach, TaskDefinition } from '../state/tasks.js';
  import type { UiState, UiStore } from '../state/ui.js';
  import EntryTable from './EntryTable.svelte';
  import Inspector from './Inspector.svelte';

  interface Props {
    api: RigpackApi;
    session: Session;
    store: UiStore;
    st: SessionState;
    ui: UiState;
    task: ActiveTask;
    taskIntro?: Snippet<[TaskDefinition]> | undefined;
  }
  let { api, session, store, st, ui, task, taskIntro }: Props = $props();

  const steps = $derived(task.definition.steps);
  const reviewing = $derived(task.step >= steps.length);
  const step = $derived(steps[task.step]);
  const count = $derived(steps.length + 1);

  const lists = $derived(st.document ? session.lists() : []);
  const chosen = $derived(
    step?.kind === 'edit-entries' ? (step.list ?? task.list ?? ui.list ?? lists[0]?.list ?? null) : null,
  );
  const list = $derived(lists.find((l) => l.list === chosen));
  const got = $derived(st.document && list ? session.channels(list.list) : null);
  const result = $derived(got && got.ok ? got.value : null);
  const columns = $derived(result ? columnsOf(result) : []);
  const entries: Rec[] = $derived(result ? (result.entries as Rec[]) : []);

  // the shared selection is that of the list the step edits
  $effect(() => {
    const name = chosen;
    if (name !== null && untrack(() => store.state.list) !== name) untrack(() => store.selectList(name));
  });

  // an editor that refused an input says so next to it: the step does not go on until the input is good. A notice of the
  // entry table about a command refuses no input and does not hold the step
  let body: HTMLElement | undefined = $state();
  let refused = $state(false);
  $effect(() => {
    const node = body;
    if (!node) return;
    const read = (): void =>
      void (refused = [...node.querySelectorAll('.error-text')].some((e) => !e.matches('.entries > section > .error-text')));
    const observer = new MutationObserver(read);
    observer.observe(node, { childList: true, subtree: true });
    read();
    return () => observer.disconnect();
  });

  let heading: HTMLElement | undefined = $state();
  const at = $derived(task.step);
  $effect(() => {
    void at;
    void tick().then(() => heading?.focus());
  });

  /** The question of Cancel, with how far the history goes. */
  let asking: HistoryReach | null = $state.raw(null);
  let stay: HTMLElement | undefined = $state();
  $effect(() => stay?.focus());

  const leave = (): void => store.setTask(null);
  const go = (to: number): void => {
    asking = null;
    refused = false;
    store.setTask({ ...task, step: to });
  };

  function cancel(): void {
    if (st.document === task.start) leave();
    else asking = reachOf(session, task.start);
  }

  function undoTask(): void {
    const reach = returnTo(session, task.start);
    if (reach.found) leave();
    else asking = reach;
  }

  const review = $derived.by(() => {
    if (!reviewing || task.kit) return null;
    void st.document;
    const now = imageOf(api, session);
    const before = task.startImage;
    if (!now || !before) return { ok: false as const, error: 'the file cannot be built' };
    const report = attempt(() => api.diff(before, now));
    if (!report.ok) return report;
    const settings = session.settings();
    return { ok: true as const, value: describeDiff(report.value, secretKeys(settings.ok ? settings.value : null)) };
  });
</script>

<section aria-label={task.definition.title}>
  <h2 bind:this={heading} tabindex="-1">
    {#if task.kit}
      {task.definition.title}
    {:else}
      {task.definition.title}: step {task.step + 1} of {count}, {step ? step.title : 'Review'}
    {/if}
  </h2>

  {#if task.step === 0 && !task.kit}
    {#if taskIntro}{@render taskIntro(task.definition)}{/if}
    {#if task.definition.intro}<p>{task.definition.intro}</p>{/if}
  {/if}

  {#key task.step}
    <div bind:this={body}>
      {#if step?.kind === 'choose-list'}
        <fieldset>
          <legend>{step.title}</legend>
          {#each lists.filter((l) => !step.lists || step.lists.includes(l.list)) as l (l.list)}
            <label>
              <input type="radio" name="rp-task-list" value={l.list} checked={task.list === l.list} onchange={() => store.setTask({ ...task, list: l.list })} />
              {l.list}
            </label>
          {/each}
        </fieldset>
      {:else if step?.kind === 'edit-entries'}
        {#if step.list === undefined && task.list === null && lists.length > 1}
          <div role="group" aria-label="Lists">
            {#each lists as l (l.list)}
              <button type="button" aria-pressed={chosen === l.list} onclick={() => store.selectList(l.list)}>{l.list}</button>
            {/each}
          </div>
        {/if}
        {#if got && !got.ok}
          <StatePanel kind="error" text={got.error} />
        {:else if list}
          <Willow fonts={false}>
            <div class="editor">
              <div class="entries">
                <EntryTable {session} {store} {list} {columns} {entries} {ui} />
              </div>
              <Inspector {st} {session} {ui} {list} {result} {columns} {entries} />
            </div>
          </Willow>
        {:else}
          <StatePanel kind="empty" text="This document has no editable lists." />
        {/if}
      {:else if step?.kind === 'edit-settings'}
        <SettingsForm {st} session={settingsSubset(session, step)} />
      {:else if step?.kind === 'check-findings'}
        <FindingsSection {st} canLink={() => false} onlink={() => {}} />
      {:else if review}
        <h3>Changes since the task started</h3>
        {#if !review.ok}
          <StatePanel kind="error" text={`The changes cannot be listed: ${review.error}`} />
        {:else if !review.value.differs}
          <p>No changes.</p>
        {:else}
          <p>{review.value.headline}</p>
          {#if review.value.named.length > 0}
            <table>
              <thead><tr><th>Value</th><th>Before</th><th>After</th><th>Secret</th></tr></thead>
              <tbody>
                {#each review.value.named as d, i (i)}
                  <tr><td><code>{d.path}</code></td><td>{d.old}</td><td>{d.new}</td><td>{d.change ?? ''}</td></tr>
                {/each}
              </tbody>
            </table>
          {/if}
        {/if}
        <h3>Findings</h3>
        <p class={`verdict ${summarize(st.report).level}`}>{summarize(st.report).headline}.</p>
        <FindingsTable summary={summarize(st.report)} />
      {/if}
    </div>
  {/key}

  {#if asking}
    <div class="banner" role="alertdialog" aria-label="Cancel the task">
      {#if asking.found}
        <span>Keep the edits of this task, or undo them?</span>
        <button type="button" onclick={undoTask}>Undo the edits</button>
      {:else}
        <span>
          The history goes back only {asking.steps} {asking.steps === 1 ? 'edit' : 'edits'} and does not reach the start of the task, so the
          edits are kept.
        </span>
      {/if}
      <button type="button" onclick={leave}>Keep the edits</button>
      <button type="button" bind:this={stay} onclick={() => (asking = null)}>Stay in the task</button>
    </div>
  {/if}

  <div class="nav">
    {#if task.kit}
      <button type="button" onclick={leave}>Back to start</button>
    {:else}
      {#if task.step > 0}<button type="button" onclick={() => go(task.step - 1)}>Back</button>{/if}
      {#if reviewing}
        <button type="button" class="primary" onclick={leave}>Finish</button>
      {:else}
        <button type="button" class="primary" disabled={refused || (step?.kind === 'choose-list' && task.list === null)} onclick={() => go(task.step + 1)}>Next</button>
      {/if}
      <button type="button" onclick={cancel}>Cancel</button>
    {/if}
  </div>
</section>

<style>
  .editor {
    display: grid;
    grid-template-columns: minmax(0, 1fr) minmax(14rem, min(22rem, 35%));
    grid-template-rows: minmax(0, 1fr);
    height: 60vh;
    min-height: 20rem;
    overflow: hidden;
  }
  /* each side scrolls in its own box, so nothing lies over the buttons of the frame */
  .editor > :global(*) {
    min-width: 0;
    min-height: 0;
    overflow: auto;
  }
  .nav {
    display: flex;
    flex-wrap: wrap;
    gap: var(--rp-space-2);
    margin-top: var(--rp-space-3);
  }
</style>
