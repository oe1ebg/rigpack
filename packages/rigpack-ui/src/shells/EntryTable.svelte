<script lang="ts">
  import { cellText } from '../logic/channels.js';
  import type { Column } from '../logic/channels.js';
  import type { Match } from '../state/find.js';

  interface Props {
    listName: string;
    columns: Column[];
    /** The entries to show (after the find) with their positions in the list. */
    matches: Match[];
    /** The number of entries of the list before the find. */
    total: number;
    find: string;
    selected: number | null;
    onselect: (position: number) => void;
  }
  let { listName, columns, matches, total, find, selected, onselect }: Props = $props();
</script>

<section aria-label={`Entries of ${listName}`}>
  <h2>{listName}</h2>
  {#if total === 0}
    <p class="muted">This list is empty.</p>
  {:else if matches.length === 0}
    <p class="muted">No matching entries{find.trim() ? ` for "${find.trim()}"` : ''}.</p>
  {:else}
    <div class="tablewrap grid">
      <table>
        <thead>
          <tr>{#each columns as c (c.key)}<th>{c.key}</th>{/each}</tr>
        </thead>
        <tbody>
          {#each matches as m (m.index)}
            <tr
              class:selected={selected === m.index}
              onclick={() => onselect(m.index)}
              tabindex="0"
              onkeydown={(ev) => (ev.key === 'Enter' || ev.key === ' ') && (ev.preventDefault(), onselect(m.index))}
            >
              {#each columns as c (c.key)}<td>{cellText(m.entry, c)}</td>{/each}
            </tr>
          {/each}
        </tbody>
      </table>
    </div>
  {/if}
</section>
