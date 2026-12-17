<script lang="ts">
  import { describeDiff } from '../logic/diffView.js';
  import { secretKeys } from '../logic/settingsForm.js';
  import type { Platform } from '../logic/platform.js';
  import type { Session, SessionState } from '../logic/session.js';
  import StatePanel from './StatePanel.svelte';

  interface Props {
    st: SessionState;
    session: Session;
    platform: Platform;
    /** Offers "Open a file" for a document, which has no bytes. */
    onopen?: () => void;
  }
  let { st, session, platform, onopen }: Props = $props();
  const comparing = $derived(st.pending.includes('compare'));

  const got = $derived(st.document ? session.settings() : null);
  const view = $derived(describeDiff(st.diff, secretKeys(got?.ok ? got.value : null)));
</script>

<section>
  <h2>Compare</h2>
  {#if st.source?.kind !== 'file'}
    <StatePanel kind="empty" text="The comparison needs a codeplug file. Open one first." actions={onopen ? [{ label: 'Open a file…', run: onopen }] : []} />
  {:else}
    <div class="row">
      <button type="button" class="primary" disabled={comparing} onclick={() => session.openSecondWith(platform)}>Compare with another file…</button>
      <button type="button" onclick={() => session.diffWithBuilt(st.inputReport?.ok === false)} disabled={!st.dirty}>Compare with the file built from my edits</button>
    </div>

    {#if st.diff}
      <h3>{st.diffLabel}</h3>
      <p class={`verdict ${view.differs ? 'warning' : 'ok'}`}>{view.headline}</p>
      {#if view.skipped}<p class="muted">Bytes not compared: {view.skipped}</p>{/if}

      {#if view.named.length > 0}
        <h4>Values that differ</h4>
        <div class="tablewrap">
          <table>
            <thead><tr><th>Value</th><th>Old</th><th>New</th><th>Secret</th></tr></thead>
            <tbody>
              {#each view.named as d, i (i)}
                <tr><td><code>{d.path}</code></td><td>{d.old}</td><td>{d.new}</td><td class="secretchange">{d.change ?? ''}</td></tr>
              {/each}
            </tbody>
          </table>
        </div>
      {/if}

      {#if view.ranges.length > 0}
        <h4>Byte ranges no value explains</h4>
        <div class="tablewrap">
          <table>
            <thead><tr><th>Offset</th><th class="num">Length</th><th>Region</th></tr></thead>
            <tbody>
              {#each view.ranges as r, i (i)}
                <tr><td><code>{r.offset}</code></td><td class="num">{r.length}</td><td>{r.region}</td></tr>
              {/each}
            </tbody>
          </table>
        </div>
      {/if}
    {:else}
      <StatePanel kind="empty" text={`Pick a second file to compare with ${st.source.name}.`} actions={comparing ? [] : [{ label: 'Choose a file…', run: () => void session.openSecondWith(platform) }]} />
    {/if}
  {/if}
</section>
