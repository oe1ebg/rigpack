<script lang="ts">
  import { untrack } from 'svelte';

  interface Row {
    id: number;
    label: string;
    value: string;
  }
  interface Props {
    rows: Row[];
    field: string;
    choices: string[];
  }
  let { rows, field, choices }: Props = $props();

  // a local copy: the comparison page edits nothing of a document
  const initial = untrack(() => new Map(rows.map((r) => [r.id, r.value])));
  let items = $state(untrack(() => rows.map((r) => ({ ...r }))));
</script>

<table>
  <thead>
    <tr><th>Name</th><th>{field}</th><th>Actions</th></tr>
  </thead>
  <tbody>
    {#each items as r (r.id)}
      <tr>
        <td>{r.label}</td>
        <td>
          <select class="cmp-trigger" data-control={`enum-${r.id}`} aria-label={`${field} of ${r.label}`} bind:value={r.value}>
            {#each choices as c (c)}<option value={c}>{c}</option>{/each}
          </select>
        </td>
        <td><button type="button" aria-label={`Reset ${r.label}`} onclick={() => (r.value = initial.get(r.id) ?? r.value)}>Reset</button></td>
      </tr>
    {/each}
  </tbody>
</table>
