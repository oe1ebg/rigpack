<script lang="ts">
  import { formatBytes } from '../logic/format.js';
  import type { Platform } from '../logic/platform.js';
  import type { Session, SessionState } from '../logic/session.js';

  interface Props {
    st: SessionState;
    session: Session;
    platform: Platform;
    onopened?: () => void;
  }
  let { st, session, platform, onopened }: Props = $props();

  let pasted = $state('');

  async function importFile(): Promise<void> {
    if (await session.importWith(platform)) onopened?.();
  }

  function importPasted(): void {
    if (session.importText(pasted, 'pasted document')) onopened?.();
  }
</script>

<section>
  <h2>Export the document</h2>
  <p>The radio document is the data of the file in the spec's own names, lossless, as JSON or YAML text.</p>
  <div class="row">
    <button type="button" class="primary" onclick={() => session.guardSave(session.saveDocument(platform, 'json'))}>Save as JSON…</button>
    <button type="button" onclick={() => session.guardSave(session.saveDocument(platform, 'yaml'))}>Save as YAML…</button>
  </div>
</section>

<section>
  <h2>Import a document</h2>
  <p>A JSON or YAML document is built into a file and opened like any file, with its findings first.</p>
  <div class="row">
    <button type="button" class="primary" disabled={st.pending.includes('import')} onclick={importFile}>Import a JSON or YAML file…</button>
  </div>
  <label>
    Or paste JSON or YAML
    <textarea rows="6" bind:value={pasted}></textarea>
  </label>
  <button type="button" onclick={importPasted} disabled={pasted.trim() === ''}>Import the pasted text</button>
</section>

<section>
  <h2>Build a file</h2>
  <p>The file you opened supplies what the document does not express. The built file is checked first; a file with errors is refused.</p>
  <div class="row">
    <button type="button" class="primary" onclick={() => session.build()} disabled={st.source?.kind !== 'file'}>Build</button>
    {#if st.built}<button type="button" onclick={() => session.guardSave(session.saveBuilt(platform))}>Save {st.built.name}…</button>{/if}
  </div>
  {#if st.built}
    <p class={`verdict ${st.built.result.errors ? 'error' : st.built.result.warnings ? 'warning' : 'ok'}`}>
      Built {formatBytes(st.built.result.bytes)}: {st.built.result.errors ?? 0} errors, {st.built.result.warnings ?? 0} warnings in the check of the built file.
    </p>
  {/if}
</section>
