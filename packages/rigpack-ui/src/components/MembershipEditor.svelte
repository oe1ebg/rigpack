<script lang="ts">
  // Add and remove members of a collection (SPEC R21). Each collection states its own semantics, from the core's data.
  import { tick } from 'svelte';
  import type { Snippet } from 'svelte';
  import { choosable, hasListTag, isEligible, isMember, nameNotes, pointedText, semanticsOf, withMember, withoutMember } from '../logic/refs.js';
  import type { Member, RefField, Resolved } from '../logic/refs.js';
  import TargetChoices from './TargetChoices.svelte';

  interface Props {
    field: RefField;
    resolved: readonly Resolved[];
    value: unknown;
    members: readonly Member[];
    name: string;
    id: string;
    editable: boolean;
    reason?: string | null;
    holder?: Record<string, unknown> | undefined;
    fixedTag?: boolean;
    /** Store the new collection; the text of a refusal, or `null`. */
    commit: (next: unknown[], tag?: Record<string, unknown>) => string | null;
    /** Further controls of a member row. */
    controls?: Snippet<[number, string]>;
  }
  let { field, resolved, value, members, name, id, editable, reason = null, holder, fixedTag = false, commit, controls }: Props = $props();

  let chosen = $state(0);
  let selected = $state('');
  let refusal = $state('');
  let root: HTMLElement | undefined = $state();
  const capacity = $derived(field.limits?.capacity);
  const full = $derived(capacity !== undefined && members.length >= capacity);
  const listTag = $derived(hasListTag(resolved));
  // the members of a list with one tag are all read by it, so another list is offered for an empty collection only
  const choices = $derived(choosable(resolved, holder, listTag && (fixedTag || members.length > 0)));
  const current = $derived(choices[chosen] ?? choices[0]);

  export function refused(text: string): void {
    refusal = text;
  }

  async function add(): Promise<void> {
    const r = current;
    const target = r?.targets.find((t) => String(t.address) === selected);
    if (!r || !target || full || !isEligible(r, target) || isMember(members, r, target)) return;
    const tag = listTag && !fixedTag && r.ref.tag ? { [r.ref.tag.key]: r.ref.tag.value } : undefined;
    const next = withMember(field, value, r, target);
    refusal = (tag ? commit(next, tag) : commit(next)) ?? '';
    if (refusal === '') selected = '';
    await tick();
    // the Add button is disabled now and loses the focus: it goes to the choices, or to the last member
    if (refusal !== '') return;
    const last = root?.querySelector<HTMLElement>(`[data-row="${members.length - 1}"] [data-remove]`);
    (full ? last : root?.querySelector<HTMLElement>('select.targets'))?.focus();
  }

  async function remove(index: number): Promise<void> {
    refusal = commit(withoutMember(value, index)) ?? '';
    if (refusal !== '') return;
    await tick();
    const at = (i: number): HTMLElement | null => root?.querySelector<HTMLElement>(`[data-row="${i}"] [data-remove]`) ?? null;
    (at(index) ?? at(index - 1) ?? root?.querySelector<HTMLElement>('select.targets'))?.focus();
  }

  const ineligible = (m: Member): boolean => m.pointed.kind === 'target' && !isEligible(m.pointed.resolved, m.pointed.target);
</script>

<div class="membership" role="group" aria-label={name} bind:this={root}>
  {#each semanticsOf(field, resolved, members.length) as line, i (i)}<span class="hint">{line}</span>{/each}
  {#each nameNotes(resolved) as note, i (i)}<span class="hint">{note}</span>{/each}
  <ol>
    {#each members as m, i (i)}
      {const text = $derived(pointedText(m.pointed))}
      <li data-row={i}>
        <span class="member">{text}{#if ineligible(m)} <span class="hint">(not eligible)</span>{/if}</span>
        {#if editable}
          {@render controls?.(i, `${text}, place ${i + 1}`)}
          <button type="button" data-remove aria-label={`Remove ${text}, place ${i + 1}, from ${name}`} onclick={() => remove(i)}>Remove</button>
        {/if}
      </li>
    {/each}
  </ol>
  {#if editable}
    <div class="add">
      <TargetChoices
        resolved={choices}
        name={`Add to ${name}`}
        {id}
        disabled={full || choices.length === 0}
        list={chosen}
        onlist={(i) => {
          chosen = i;
          selected = '';
        }}
        {selected}
        blank="Choose an entry"
        none={false}
        now={null}
        why={(r, t) => (isMember(members, r, t) ? 'already a member' : null)}
        onpick={(v) => (selected = v)}
      />
      <button type="button" aria-label={`Add to ${name}`} disabled={full || selected === ''} onclick={add}>Add</button>
      {#if choices.length === 0 && resolved.length > 0}<span class="hint">No member can be added: the stored tag names no target list.</span>{/if}
      {#if full}<span class="hint">No member can be added: the capacity of {capacity} is reached.</span>{/if}
    </div>
  {/if}
  {#if reason}<span class="hint reason">{reason}</span>{/if}
  {#if refusal}<span class="error-text" role="alert">{refusal}</span>{/if}
</div>

<style>
  .membership,
  .add {
    display: flex;
    flex-direction: column;
    gap: var(--rp-space-1);
    min-width: 0;
  }
  /* a line height that grows with the text: the controls inherit it, and a fixed one cuts their text at a large text size */
  .membership {
    line-height: 1.4;
  }
  ol {
    margin: 0;
    padding-left: var(--rp-space-4);
  }
  li {
    margin-bottom: var(--rp-space-1);
  }
  .member {
    display: inline-block;
    margin-right: var(--rp-space-2);
    overflow-wrap: anywhere;
  }
  li :global(button) {
    margin-right: var(--rp-space-1);
  }
  button {
    align-self: flex-start;
  }
  .error-text {
    color: var(--rp-color-error);
  }
</style>
