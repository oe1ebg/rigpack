<script lang="ts">
  import { untrack } from 'svelte';
  import { Select } from 'bits-ui';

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

  const initial = untrack(() => new Map(rows.map((r) => [r.id, r.value])));
  let items = $state(untrack(() => rows.map((r) => ({ ...r }))));
  const options = $derived(choices.map((c) => ({ value: c, label: c })));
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
          <Select.Root type="single" items={options} value={r.value} onValueChange={(v: string) => (r.value = v)}>
            <Select.Trigger class="cmp-trigger" data-control={`enum-${r.id}`} aria-label={`${field} of ${r.label}`}>{r.value}</Select.Trigger>
            <Select.Portal>
              <Select.Content class="cmp-content" sideOffset={4}>
                <Select.Viewport>
                  {#each options as o (o.value)}
                    <Select.Item class="cmp-item" value={o.value} label={o.label}>{o.label}</Select.Item>
                  {/each}
                </Select.Viewport>
              </Select.Content>
            </Select.Portal>
          </Select.Root>
        </td>
        <td><button type="button" aria-label={`Reset ${r.label}`} onclick={() => (r.value = initial.get(r.id) ?? r.value)}>Reset</button></td>
      </tr>
    {/each}
  </tbody>
</table>
