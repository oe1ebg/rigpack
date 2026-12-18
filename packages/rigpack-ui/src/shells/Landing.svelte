<script lang="ts">
  import { untrack } from 'svelte';
  import { packOf } from '../logic/doc.js';
  import { summarize } from '../logic/findings.js';
  import type { RecentEntry, RecentList } from '../logic/host.js';
  import { plural } from '../logic/format.js';
  import type { Session, SessionState } from '../logic/session.js';
  import { factsOf, taskProblem } from '../state/tasks.js';
  import type { ShellLabels, TaskDefinition } from '../state/tasks.js';
  import type { RadioStatus } from '../state/ui.js';

  interface Props {
    st: SessionState;
    session: Session;
    tasks: readonly TaskDefinition[];
    labels: Required<ShellLabels>;
    recent: RecentList;
    radio: RadioStatus;
    onopen: () => void;
    onrecent: (entry: RecentEntry) => void;
    onstart: (definition: TaskDefinition, kit: boolean) => void;
  }
  let { st, session, tasks, labels, recent, radio, onopen, onrecent, onstart }: Props = $props();

  let entries: readonly RecentEntry[] | null = $state.raw(null);
  $effect(() => untrack(() => recent).subscribe((v) => (entries = v)));

  const summary = $derived(summarize(st.report));
  const facts = $derived(st.document ? factsOf(session) : null);
  const kit = $derived<TaskDefinition[]>([
    { id: 'kit:check', title: labels.checkFile, steps: [{ kind: 'check-findings', title: labels.checkFile }] },
    { id: 'kit:channels', title: labels.editChannels, steps: [{ kind: 'edit-entries', title: labels.editChannels }] },
    { id: 'kit:settings', title: labels.editSettings, steps: [{ kind: 'edit-settings', title: labels.editSettings }] },
  ]);
  const offered = $derived(
    [...tasks.map((t) => ({ task: t, kit: false })), ...kit.map((t) => ({ task: t, kit: true }))].map((o) => ({
      ...o,
      problem: !facts ? 'Open a file first.' : o.kit ? null : taskProblem(o.task, facts),
    })),
  );
</script>

<section aria-label="Open">
  <h2>Start</h2>
  {#if !st.source}<p>No file is open. Edits change the document, never a radio.</p>{/if}
  <button type="button" class="primary" onclick={onopen} disabled={st.pending.includes('open')}>Open a file…</button>
</section>

{#if entries}
  <section aria-label="Recent files">
    <h2>Recent files</h2>
    {#if entries.length === 0}
      <p class="muted">No recent files.</p>
    {:else}
      <ul>
        {#each entries as entry, i (i)}
          <li><button type="button" onclick={() => onrecent(entry)}>{entry.name}</button></li>
        {/each}
      </ul>
      {#if recent.canClear}<button type="button" onclick={() => recent.clear()}>Clear recent files</button>{/if}
    {/if}
  </section>
{/if}

<section aria-label="Tasks">
  <h2>Tasks</h2>
  <ul>
    {#each offered as o, i (i)}
      <li>
        <button type="button" disabled={o.problem !== null} aria-describedby={o.problem ? `rp-task-${i}` : undefined} onclick={() => onstart(o.task, o.kit)}>{o.task.title}</button>
        {#if o.problem}<span id={`rp-task-${i}`} class="muted">{facts ? `Not available: ${o.problem}` : o.problem}</span>{/if}
      </li>
    {/each}
  </ul>
</section>

{#if st.source && st.document}
  <section aria-label="File">
    <h2>File</h2>
    <dl>
      <dt>Name</dt>
      <dd>{st.source.name}</dd>
      <dt>Pack</dt>
      <dd>{packOf(st.document) ?? 'unknown'}</dd>
      <dt>Changes</dt>
      <dd>{st.dirty ? 'Edited' : 'Saved'}</dd>
      <dt>Errors</dt>
      <dd>{plural(summary.errors, 'error')}</dd>
      <dt>Warnings</dt>
      <dd>{plural(summary.warnings, 'warning')}</dd>
    </dl>
    <button type="button" onclick={() => onstart(kit[0]!, true)}>Show findings</button>
  </section>
{/if}

<section aria-label="Radio">
  <h2>Radio</h2>
  <p>{radio.text}</p>
</section>

<style>
  ul {
    list-style: none;
    padding: 0;
  }
  li {
    margin-block: var(--rp-space-2);
  }
  dl {
    display: grid;
    grid-template-columns: max-content 1fr;
    gap: var(--rp-space-1) var(--rp-space-3);
  }
  dd {
    margin: 0;
    overflow-wrap: anywhere;
  }
</style>
