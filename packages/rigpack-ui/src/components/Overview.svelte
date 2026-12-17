<script lang="ts">
  import { formatBytes, shortValue } from '../logic/format.js';
  import type { SessionState } from '../logic/session.js';
  import StatePanel from './StatePanel.svelte';

  interface Props {
    st: SessionState;
    /** Read the file facts again. */
    onretry?: () => void;
  }
  let { st, onretry }: Props = $props();

  const facts = $derived(Object.entries((st.info ?? {}) as Record<string, unknown>));
</script>

{#if st.source}
  <section>
    <h2>The file</h2>
    <dl class="facts">
      <dt>Name</dt>
      <dd>{st.source.name}</dd>
      <dt>Size</dt>
      <dd>{formatBytes(st.source.bytes.length)} ({st.source.bytes.length} bytes)</dd>
      {#if st.source.detected}
        <dt>Pack</dt>
        <dd>{st.source.detected.pack}</dd>
        <dt>Format</dt>
        <dd>{st.source.detected.format}</dd>
        <dt>Radio</dt>
        <dd>{st.source.detected.radio}</dd>
        <dt>Layout</dt>
        <dd>{st.source.detected.layout}</dd>
        {#if st.source.detected.model}<dt>Model</dt><dd>{st.source.detected.model}</dd>{/if}
      {/if}
      {#each facts as [key, value] (key)}
        <dt>{key}</dt>
        <dd>{typeof value === 'string' ? value : shortValue(value, 120)}</dd>
      {/each}
    </dl>
    {#if st.infoError}
      <StatePanel kind="error" text={`The file facts are missing: ${st.infoError}`} actions={onretry ? [{ label: 'Try again', run: onretry }] : []} />
    {/if}
    {#if st.source.detected && st.source.detected.notes.length > 0}
      <h3>Notes</h3>
      <ul>
        {#each st.source.detected.notes as note, i (i)}<li>{note}</li>{/each}
      </ul>
    {/if}
    {#if st.inputReport && st.inputReport.notes.length > 0}
      <ul>
        {#each st.inputReport.notes as note, i (i)}<li>{note}</li>{/each}
      </ul>
    {/if}
  </section>

  {#if st.dirty}
    <section>
      <h2>Edits</h2>
      <ol class="log">
        {#each st.log as line, i (i)}<li>{line}</li>{/each}
      </ol>
    </section>
  {/if}
{/if}
