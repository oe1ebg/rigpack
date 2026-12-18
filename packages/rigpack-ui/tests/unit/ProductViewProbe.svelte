<script lang="ts">
  // A product view for the tests: it records the props it got and edits only through the session's edit functions.
  import type { Platform, RigpackApi } from '../../src/logic/platform.js';
  import type { Session } from '../../src/logic/session.js';
  import { seen } from './component-support.js';

  interface Props {
    session: Session;
    api: RigpackApi;
    platform: Platform;
  }
  let { session, api, platform }: Props = $props();
  $effect.pre(() => {
    seen.push({ session, api, platform });
  });
</script>

<div data-testid="probe">
  <p>Probe view</p>
  <button type="button" onclick={() => session.setChannel('madeup.list_a', 1, { label: 'Probed' })}>Probe edit</button>
</div>
