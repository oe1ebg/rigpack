<script lang="ts">
  // A collection: the membership editor, with the order editor in each row when the order is stored.
  import { tick } from 'svelte';
  import { membersOf, pointedText, swapped } from '../logic/refs.js';
  import type { RefField, Resolved } from '../logic/refs.js';
  import MembershipEditor from './MembershipEditor.svelte';
  import OrderEditor from './OrderEditor.svelte';

  interface Props {
    field: RefField;
    resolved: readonly Resolved[];
    value: unknown;
    name: string;
    id: string;
    editable?: boolean;
    reason?: string | null;
    /** The entry or settings that hold the value: a tag for the whole list is read there. */
    holder?: Record<string, unknown> | undefined;
    /** The edit cannot send a tag, so the target list of the stored tag stays. */
    fixedTag?: boolean;
    /** `tag` is given when an added member needs the tag of its list in the same edit. */
    commit: (next: unknown[], tag?: Record<string, unknown>) => string | null;
  }
  let { field, resolved, value, name, id, editable = true, reason = null, holder, fixedTag = false, commit }: Props = $props();

  const members = $derived(membersOf(resolved, value, holder));
  let announced = $state('');
  let editor: MembershipEditor | undefined = $state();
  let root: HTMLElement | undefined = $state();

  async function move(from: number, to: number): Promise<void> {
    const moved = members[from];
    if (!moved) return;
    const text = pointedText(moved.pointed);
    const refusal = commit(swapped(value, from, to));
    editor?.refused(refusal ?? '');
    if (refusal !== null) return;
    announced = `${text} moved to place ${to + 1} of ${members.length}.`;
    await tick();
    // the focus stays on a control of the moved member
    const row = root?.querySelector<HTMLElement>(`[data-row="${to}"]`);
    const way = to < from ? 'up' : 'down';
    (row?.querySelector<HTMLElement>(`[data-move="${way}"]:not(:disabled)`) ?? row?.querySelector<HTMLElement>('[data-move]:not(:disabled)'))?.focus();
  }
</script>

<div bind:this={root}>
  <MembershipEditor bind:this={editor} {field} {resolved} {value} {members} {name} {id} {editable} {reason} {holder} {fixedTag} {commit}>
    {#snippet controls(index, member)}
      {#if field.type !== 'bitmap'}<OrderEditor {index} count={members.length} {member} {name} onmove={move} />{/if}
    {/snippet}
  </MembershipEditor>
  <p class="announce" role="status">{announced}</p>
</div>

<style>
  .announce {
    margin: 0;
    color: var(--rp-color-muted);
  }
</style>
