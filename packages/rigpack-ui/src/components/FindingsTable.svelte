<script lang="ts">
  import type { FindingsSummary } from '../logic/findings.js';

  interface Props {
    summary: FindingsSummary;
    /** Whether the document path of a finding leads to a field of an entry; a finding without such a target has no link. */
    canLink?: (path: string) => boolean;
    /** Activate the link of a finding. */
    onlink?: (path: string) => void;
  }
  let { summary, canLink, onlink }: Props = $props();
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
            <td>
              {#if onlink && canLink?.(f.path)}
                <button type="button" class="linklike" onclick={() => onlink(f.path)}>{f.where}</button>
              {:else}{f.where}{/if}
            </td>
            <td>{f.message}</td>
          </tr>
        {/each}
      </tbody>
    </table>
  </div>
{/if}
