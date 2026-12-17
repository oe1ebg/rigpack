<script lang="ts">
  /** One form for the loading, empty and error states: a text and the actions that recover. */
  interface Props {
    kind: 'loading' | 'empty' | 'error';
    text: string;
    actions?: ReadonlyArray<{ label: string; run: () => void }>;
  }
  let { kind, text, actions = [] }: Props = $props();
</script>

<div class={`rp-state ${kind}`}>
  <p role={kind === 'loading' ? 'status' : kind === 'error' ? 'alert' : undefined} class={kind === 'error' ? 'error-text' : 'muted'}>{text}</p>
  {#each actions as a (a.label)}
    <button type="button" onclick={a.run}>{a.label}</button>
  {/each}
</div>
