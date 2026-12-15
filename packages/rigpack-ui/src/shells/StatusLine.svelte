<script lang="ts">
  import { plural } from '../logic/format.js';
  import type { SessionState } from '../logic/session.js';
  import type { RadioStatus, WriteStatus } from '../state/ui.js';

  interface Props {
    st: SessionState;
    radio: RadioStatus;
    /** The phase of a write run; the item shows only while there is one. */
    write?: WriteStatus | undefined;
  }
  let { st, radio, write }: Props = $props();

  const file = $derived(st.source ? st.source.name : 'No file');
  const changes = $derived(!st.source ? 'No changes' : st.dirty ? 'Edited' : 'Saved');
  const check = $derived(!st.report ? 'Not checked' : st.report.findings.length === 0 ? 'No findings' : plural(st.report.findings.length, 'finding'));
</script>

<div class="status" role="status" aria-label="Status">
  <span class="item" data-item="file"><span class="label">File</span> <span class="value">{file}</span></span>
  <span class="item" data-item="changes"><span class="label">Changes</span> <span class="value">{changes}</span></span>
  <span class="item" data-item="check"><span class="label">Check</span> <span class="value">{check}</span></span>
  <span class="item" data-item="radio"><span class="label">Radio</span> <span class="value">{radio.text}</span></span>
  {#if write && write.phase !== 'none'}
    <span class="item" data-item="write"><span class="label">Write</span> <span class="value">{write.text}</span></span>
  {/if}
</div>

<style>
  .status {
    display: flex;
    flex-wrap: wrap;
    gap: var(--rp-space-2) var(--rp-space-4);
    padding: var(--rp-space-2) var(--rp-space-4);
    border-top: 1px solid var(--rp-color-line);
    background: var(--rp-color-surface);
    font-size: var(--rp-text-sm);
  }
  .label {
    color: var(--rp-color-muted);
  }
  .label::after {
    content: ':';
  }
  .value {
    font-weight: var(--rp-weight-strong);
    overflow-wrap: anywhere;
  }
</style>
