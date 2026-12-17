<script lang="ts">
  import { formatBytes } from '../logic/format.js';
  import type { Platform } from '../logic/platform.js';
  import type { Session, SessionState } from '../logic/session.js';

  interface Props {
    st: SessionState;
    session: Session;
    platform?: Platform;
    onopen: () => void;
  }
  let { st, session, platform, onopen }: Props = $props();
</script>

<div class="filebar">
  <button type="button" class="primary" onclick={onopen} disabled={st.pending.includes('open')}>Open…</button>
  {#if st.source}
    <span class="filename" title={st.source.name}>{st.source.name}</span>
    <span class="chip">{st.source.kind === 'file' ? (st.source.detected?.format ?? '') : 'radio document'}</span>
    <span class="chip">{st.source.detected?.radio ?? ''}</span>
    <span class="muted">{formatBytes(st.source.bytes.length)}</span>
    {#if st.dirty}<span class="chip dirty">edited</span>{/if}
    <span class="spacer"></span>
    <button type="button" onclick={() => session.undo()} disabled={!st.canUndo}>Undo</button>
    <button type="button" onclick={() => session.redo()} disabled={!st.canRedo}>Redo</button>
    <button type="button" onclick={() => session.revert()} disabled={!st.dirty}>Revert</button>
    {#if platform}<button type="button" onclick={() => session.guardSave(session.saveEdited(platform))} disabled={!st.dirty}>Save edited file…</button>{/if}
    <button type="button" onclick={() => session.close()}>Close</button>
  {/if}
</div>
