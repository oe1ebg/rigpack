<script lang="ts">
  // The product view of the harness page (`?product=view`): one button that renames slot 1 of the toyclone channel list through
  // the session's edit function, so Undo and Redo of the shell cover it. Test code only.
  import type { ProductViewProps } from '../../../src/index.ts';

  let { session }: ProductViewProps = $props();
</script>

<div>
  <h2>Product rename</h2>
  <button type="button" onclick={() => session.setChannel('tc.channels', 1, { name: 'Prod1' })}>Rename slot 1</button>
</div>
