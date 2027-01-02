<script lang="ts">
  // The choices of a reference: the target list (tagged references), a search field and the entries of that list.
  import { isEligible, matches, targetText } from '../logic/refs.js';
  import type { Resolved, Target } from '../logic/refs.js';

  interface Props {
    resolved: readonly Resolved[];
    /** The name of the field, part of every accessible name. */
    name: string;
    id: string;
    disabled?: boolean;
    /** The index of the chosen target list. */
    list: number;
    onlist: (list: number) => void;
    /** `''`, `none`, `now` or the address of a target. */
    selected: string;
    /** The text of the empty choice; `null` offers none. */
    blank: string | null;
    none: boolean;
    /** The text of a stored value that is no choice (a special or a missing one). */
    now: string | null;
    /** Why a target cannot be chosen, besides eligibility; `null` when it can. */
    why?: (r: Resolved, t: Target) => string | null;
    onpick: (value: string) => void;
  }
  let { resolved, name, id, disabled = false, list, onlist, selected, blank, none, now, why, onpick }: Props = $props();

  let query = $state('');
  const current = $derived(resolved[list] ?? resolved[0]);
  const tagged = $derived(resolved.length > 1);
  const ineligible = $derived(current ? current.targets.filter((t) => !isEligible(current, t)).length : 0);
  const shown = $derived(current ? current.targets.filter((t) => String(t.address) === selected || matches(current, t, query)) : []);
  const reasonOf = (t: Target): string | null => (current ? (isEligible(current, t) ? (why?.(current, t) ?? null) : 'not eligible') : null);
</script>

{#if tagged}
  <label class="choice">
    <span>Target list</span>
    <select aria-label={`Target list of ${name}`} {disabled} value={String(list)} onchange={(ev) => onlist(Number(ev.currentTarget.value))}>
      {#each resolved as r, i (i)}<option value={String(i)}>{r.ref.list}</option>{/each}
    </select>
  </label>
{/if}
<label class="choice">
  <span>Search</span>
  <input type="search" aria-label={`Search targets of ${name}`} {disabled} bind:value={query} />
</label>
<select {id} class="targets" data-primary aria-label={name} {disabled} value={selected} onchange={(ev) => onpick(ev.currentTarget.value)}>
  {#if blank !== null}<option value="">{blank}</option>{/if}
  {#if now !== null}<option value="now" disabled>{now}</option>{/if}
  {#if none}<option value="none">None</option>{/if}
  {#if current}
    {#each shown as t (t.address)}
      {const reason = $derived(reasonOf(t))}
      <option value={String(t.address)} disabled={reason !== null}>{targetText(current, t)}{reason === null ? '' : ` (${reason})`}</option>
    {/each}
  {/if}
</select>
{#if ineligible > 0}<span class="hint">{ineligible} {ineligible === 1 ? 'entry is' : 'entries are'} not eligible.</span>{/if}

<style>
  .choice {
    display: flex;
    flex-direction: column;
    gap: var(--rp-space-1);
    font-weight: normal;
  }
  select,
  input {
    box-sizing: border-box;
    min-height: var(--rp-control-height);
    max-width: 100%;
    min-width: 0;
    border: 1px solid var(--rp-color-line);
    border-radius: var(--rp-radius);
    background: var(--rp-color-bg);
    color: var(--rp-color-text);
    font: inherit;
    padding: 0 var(--rp-space-2);
  }
</style>
