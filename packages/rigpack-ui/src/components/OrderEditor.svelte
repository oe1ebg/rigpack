<script lang="ts">
  // Move one member of a collection with a stored order to the neighbouring place.
  interface Props {
    index: number;
    count: number;
    /** The member and the field, part of the accessible names. */
    member: string;
    name: string;
    onmove: (from: number, to: number) => void;
  }
  let { index, count, member, name, onmove }: Props = $props();
</script>

<button type="button" data-move="up" aria-label={`Move up ${member} in ${name}`} disabled={index === 0} onclick={() => onmove(index, index - 1)}>Move up</button>
<button type="button" data-move="down" aria-label={`Move down ${member} in ${name}`} disabled={index >= count - 1} onclick={() => onmove(index, index + 1)}>Move down</button>
