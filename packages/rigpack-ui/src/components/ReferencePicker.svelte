<script lang="ts">
  // The picker of one reference (SPEC R21): it shows the target by name and writes the stored value the core expects.
  import { tick } from 'svelte';
  import { isEligible, nameNotes, pointAt, pointedText, refFor, storedOf, writtenValue } from '../logic/refs.js';
  import type { Resolved } from '../logic/refs.js';
  import TargetChoices from './TargetChoices.svelte';

  interface Props {
    resolved: readonly Resolved[];
    name: string;
    id: string;
    /** The stored value; `undefined` for a value that is not set or differs between entries. */
    value: unknown;
    /** The entry or settings that hold the value: their tag chooses the target list. */
    holder?: Record<string, unknown> | undefined;
    blank?: string;
    /** Take the choice back: with it the empty choice is always offered and calls this. */
    unset?: () => void;
    disabled?: boolean;
    reason?: string | null;
    /** Store the values of the choice; the text of a refusal, or `null`. */
    commit: (value: unknown, tag: Record<string, unknown>) => string | null;
  }
  let { resolved, name, id, value, holder, blank = 'Not set', unset, disabled = false, reason = null, commit }: Props = $props();

  // the list of the holder's tag, also while the value is not set or differs
  const own = $derived(refFor(resolved, holder ?? {}));
  const pointed = $derived(value === undefined ? null : pointAt(own, storedOf(value), value));
  let chosen: number | null = $state(null);
  let refusal = $state('');
  let root: HTMLElement | undefined = $state();
  const list = $derived(chosen ?? Math.max(0, own ? resolved.indexOf(own) : 0));
  const current = $derived(resolved[list] ?? resolved[0]);
  const selected = $derived.by(() => {
    if (!pointed) return '';
    if (current !== own && own !== null) return '';
    if (pointed.kind === 'target') return String(pointed.target.address);
    return pointed.kind === 'none' && current?.ref.none.length ? 'none' : 'now';
  });
  const now = $derived(selected === 'now' && pointed ? pointedText(pointed) : null);

  function choose(i: number): void {
    chosen = i;
    // a choice that can be taken back does not outlive its target list: the empty choice is then what is shown and sent
    if (unset && value !== undefined && resolved[i] !== own) unset();
  }

  async function pick(choice: string): Promise<void> {
    const r = current;
    if (choice === '' && unset) {
      unset();
      refusal = '';
      chosen = null;
      return;
    }
    if (!r || choice === '' || choice === 'now') return;
    const target = choice === 'none' ? null : (r.targets.find((t) => String(t.address) === choice) ?? null);
    if (choice !== 'none' && !target) return;
    const tag = r.ref.tag ? { [r.ref.tag.key]: r.ref.tag.value } : {};
    refusal = commit(writtenValue(r, target, value), tag) ?? '';
    if (refusal === '') chosen = null;
    await tick();
    // the select shows what the document holds, also after a refusal
    const select = root?.querySelector<HTMLSelectElement>('select.targets');
    if (select) select.value = selected;
  }
</script>

<div class="ref-picker" bind:this={root}>
  <TargetChoices
    {resolved}
    {name}
    {id}
    {disabled}
    {list}
    onlist={choose}
    {selected}
    blank={unset || pointed === null || (selected === '' && own !== current) ? blank : null}
    none={(current?.ref.none.length ?? 0) > 0}
    {now}
    onpick={pick}
  />
  {#if pointed}<span class="hint">Current: {pointedText(pointed)}</span>{/if}
  {#if pointed?.kind === 'target' && !isEligible(pointed.resolved, pointed.target)}<span class="hint">The stored target is not eligible.</span>{/if}
  {#if pointed?.kind === 'missing'}<span class="hint">The entry does not exist. The value stays until you pick another one.</span>{/if}
  {#each nameNotes(resolved) as note, i (i)}<span class="hint">{note}</span>{/each}
  {#if reason}<span class="hint reason">{reason}</span>{/if}
  {#if refusal}<span class="error-text" role="alert">{refusal}</span>{/if}
</div>

<style>
  .ref-picker {
    display: flex;
    flex-direction: column;
    gap: var(--rp-space-1);
    min-width: 0;
    /* grows with the text: the controls inherit it */
    line-height: 1.4;
  }
  .error-text {
    color: var(--rp-color-error);
  }
</style>
