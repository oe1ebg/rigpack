<script lang="ts">
  import type { FindingsSummary } from '../logic/findings.js';

  interface Props {
    summary: FindingsSummary;
  }
  let { summary }: Props = $props();
</script>

{#if summary.items.length > 0}
  <div class="tablewrap">
    <table class="findings">
      <thead>
        <tr><th>Severity</th><th>Code</th><th>Where</th><th>Message</th></tr>
      </thead>
      <tbody>
        {#each summary.items as f, i (i)}
          <tr class={f.severity}>
            <td>{f.severity}</td>
            <td><code>{f.code}</code></td>
            <td>{f.where}</td>
            <td>{f.message}</td>
          </tr>
        {/each}
      </tbody>
    </table>
  </div>
{/if}
