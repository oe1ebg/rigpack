<script lang="ts">
  import { untrack } from 'svelte';
  import { Select } from 'melt/builders';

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

  const start = untrack(() => rows.map((r) => ({ ...r })));
  // one builder per row, made once when the component starts
  const selects = start.map((r) => new Select<string>({ value: r.value }));
</script>

<table>
  <thead>
    <tr><th>Name</th><th>{field}</th><th>Actions</th></tr>
  </thead>
  <tbody>
    {#each start as r, i (r.id)}
      {const select = $derived(selects[i]!)}
      <tr>
        <td>{r.label}</td>
        <td>
          <button {...select.trigger} class="cmp-trigger" data-control={`enum-${r.id}`} aria-label={`${field} of ${r.label}`}>{select.value ?? r.value}</button>
          <div {...select.content} class="cmp-content">
            {#each choices as c (c)}
              <div {...select.getOption(c)} class="cmp-item">{c}</div>
            {/each}
          </div>
        </td>
        <td><button type="button" aria-label={`Reset ${r.label}`} onclick={() => (select.value = r.value)}>Reset</button></td>
      </tr>
    {/each}
  </tbody>
</table>
