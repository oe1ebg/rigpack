<script lang="ts">
  import FindingsTable from './FindingsTable.svelte';
  import { summarize } from '../logic/findings.js';
  import type { SessionState } from '../logic/session.js';

  interface Props {
    st: SessionState;
    /** Whether a finding of the check of the current document has a link. */
    canLink: (path: string) => boolean;
    onlink: (path: string) => void;
  }
  let { st, canLink, onlink }: Props = $props();

  const input = $derived(summarize(st.inputReport));
  const current = $derived(summarize(st.report));
</script>

{#if st.source}
  <section>
    <h2>Findings</h2>
    <p class={`verdict ${input.level}`}>
      {st.source.kind === 'file' ? 'The file' : 'The document'} <strong>{st.source.name}</strong>: {input.headline}.
    </p>
    {#if st.changed}
      <FindingsTable summary={input} />
      <h3>Check of the edited document</h3>
      <p class={`verdict ${current.level}`}>{current.headline}.</p>
      <FindingsTable summary={current} {canLink} {onlink} />
    {:else}
      <FindingsTable summary={input} {canLink} {onlink} />
    {/if}
  </section>
{/if}
