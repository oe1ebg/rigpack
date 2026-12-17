<script lang="ts">
  import { BYTES_PER_ROW, KINDS, KIND_LABELS, PAGE_BYTES, hexRows, pageCount, strip } from '../logic/bytemap.js';
  import { formatBytes, hex } from '../logic/format.js';
  import type { Session, SessionState } from '../logic/session.js';
  import { tick } from 'svelte';
  import StatePanel from './StatePanel.svelte';

  interface Props {
    st: SessionState;
    session: Session;
    /** Offers "Open a file" for a document, which has no bytes. */
    onopen?: () => void;
  }
  let { st, session, onopen }: Props = $props();
  let tries = $state(0);
  let hexView: HTMLElement | undefined = $state();

  // the map is computed from the opened file (st.source), not from the edits
  const mapResult = $derived.by(() => {
    void tries;
    return st.source ? session.byteMap() : null;
  });
  const map = $derived(mapResult && mapResult.ok ? mapResult.value : null);
  let page = $state(0);

  const pages = $derived(map ? pageCount(map.size) : 1);
  const rows = $derived(map ? hexRows(map.bytes, map.segments, page * PAGE_BYTES, PAGE_BYTES) : []);
  const cells = $derived(map ? strip(map.segments) : []);

  function jump(offset: number): void {
    page = Math.floor(offset / PAGE_BYTES);
    void tick().then(() => hexView?.querySelector(`[data-offset="${offset}"]`)?.scrollIntoView?.({ block: 'nearest', inline: 'nearest' }));
  }
</script>

<section>
  <h2>Bytes</h2>
  {#if !st.source || st.source.kind !== 'file'}
    <StatePanel kind="empty" text="A radio document has no bytes. Open a file to see its byte map." actions={onopen ? [{ label: 'Open a file…', run: onopen }] : []} />
  {:else if !map}
    <StatePanel kind="error" text={`The regions of this file could not be listed${mapResult && !mapResult.ok ? `: ${mapResult.error}` : ''}.`} actions={[{ label: 'Try again', run: () => (tries += 1) }]} />
  {:else}
    <p>
      {formatBytes(map.coverage.total)}; <strong>{map.coverage.understood.toFixed(1)} %</strong> of the bytes are understood. This is
      the file as opened; edits are not applied until you build a file.
    </p>
    {#if map.issues.length > 0}
      <p class="verdict warning">
        The regions do not tile the file: {map.issues.map((i) => `${i.kind} at ${hex(i.offset)} (${i.size} bytes)`).join(', ')}.
      </p>
    {/if}

    <svg class="strip" viewBox="0 0 100 12" preserveAspectRatio="none" role="img" aria-label="Byte map of the file, to scale">
      <defs>
        <pattern id="hatch-unknown" width="1.6" height="1.6" patternUnits="userSpaceOnUse" patternTransform="rotate(45)">
          <rect width="1.6" height="1.6" fill="var(--c-unknown)" />
          <line x1="0" y1="0" x2="0" y2="1.6" stroke="var(--hatch)" stroke-width="0.5" />
        </pattern>
      </defs>
      {#each cells as c, i (i)}
        <rect
          x={c.left}
          y="0"
          width={c.width}
          height="12"
          fill={c.segment.kind === 'unknown' ? 'url(#hatch-unknown)' : `var(--c-${c.segment.kind})`}
          stroke="var(--stroke)"
          stroke-width="0.12"
          role="button"
          tabindex="-1"
          aria-label={`${c.segment.name}, ${c.segment.kind}`}
          onclick={() => jump(c.segment.offset)}
          onkeydown={() => undefined}
        >
          <title>{c.segment.name} ({c.segment.kind}), {hex(c.segment.offset)}, {c.segment.size} bytes</title>
        </rect>
      {/each}
    </svg>

    <table class="coverage">
      <caption>Coverage</caption>
      <thead><tr><th>Kind</th><th class="num">Bytes</th><th class="num">Share</th></tr></thead>
      <tbody>
        {#each map.coverage.rows as r (r.kind)}
          <tr>
            <td><span class={`swatch k-${r.kind}`}></span> {r.kind}</td>
            <td class="num">{r.bytes.toLocaleString('en')}</td>
            <td class="num">{r.share.toFixed(1)} %</td>
          </tr>
        {/each}
      </tbody>
    </table>
    <ul class="legend">
      {#each KINDS as k (k)}<li><span class={`swatch k-${k}`}></span> {KIND_LABELS[k]}</li>{/each}
    </ul>

    <div class="split">
      <div class="tablewrap regions">
        <table>
          <thead><tr><th>Region</th><th>Kind</th><th class="num">Offset</th><th class="num">Size</th></tr></thead>
          <tbody>
            {#each map.segments as s, i (i)}
              <tr onclick={() => jump(s.offset)} tabindex="0" onkeydown={(e) => (e.key === 'Enter' || e.key === ' ') && jump(s.offset)}>
                <td><span class={`swatch k-${s.kind}`}></span> {s.gap ? s.name : s.key}</td>
                <td>{s.kind}</td>
                <td class="num">{hex(s.offset)}</td>
                <td class="num">{s.size.toLocaleString('en')}</td>
              </tr>
            {/each}
          </tbody>
        </table>
      </div>

      <div class="hexwrap" bind:this={hexView}>
        {#if pages > 1}
          <div class="row">
            <button type="button" onclick={() => (page = Math.max(0, page - 1))} disabled={page === 0}>Previous</button>
            <span>page {page + 1} of {pages}</span>
            <button type="button" onclick={() => (page = Math.min(pages - 1, page + 1))} disabled={page >= pages - 1}>Next</button>
          </div>
        {/if}
        <!-- eslint-disable-next-line svelte/no-useless-mustaches -- {' '} keeps the space between bytes; Svelte trims literal whitespace at the end of an each block, which would change the hex dump -->
        <pre class="hex" aria-label="Hex dump of the file">{#each rows as r (r.offset)}<span class="off">{r.offset.toString(16).toUpperCase().padStart(6, '0')}</span>  {#each r.bytes as b (b.offset)}<span class={`byte k-${b.kind}-bg`} data-kind={b.kind} data-offset={b.offset}>{b.hex}</span>{' '}{/each}{'   '.repeat(BYTES_PER_ROW - r.bytes.length)} <span class="chars">{r.bytes.map((b) => b.char).join('')}</span>
{/each}</pre>
      </div>
    </div>
  {/if}
</section>
