<script lang="ts">
  import { cellText, changedValues, columnsOf, lockedKeys, parseCell, rangeText, slotOf } from '../logic/channels.js';
  import type { Column } from '../logic/channels.js';
  import { isRedacted } from '../logic/format.js';
  import type { Rec } from '../logic/doc.js';
  import type { Session, SessionState } from '../logic/session.js';

  interface Props {
    st: SessionState;
    session: Session;
  }
  let { st, session }: Props = $props();

  const lists = $derived(st.document ? session.lists() : []);
  let listId = $state('');
  const list = $derived(lists.find((l) => l.list === listId) ?? lists[0]);
  // the columns, their types and choices come from `channelsGet`; nothing about a list is known here
  const got = $derived(st.document && list ? session.channels(list.list) : null);
  const result = $derived(got && got.ok ? got.value : null);
  const columns: Column[] = $derived(result ? columnsOf(result) : []);
  const entries: Rec[] = $derived(result ? (result.entries as Rec[]) : []);

  let selected: number | null = $state(null);
  let draft: Record<string, string | boolean> = $state({});
  // what the form showed when the entry was selected: an input left as it was is not parsed and not sent
  let shown: Record<string, string | boolean> = {};
  let formError = $state('');
  let newSlot = $state('');
  let newSlotError = $state('');

  const entry = $derived(selected !== null ? entries[selected] : undefined);
  // the fields of the selected entry that their condition locks (key -> reason), from the `locked` list of `channelsGet`
  const locks = $derived(list && entry && selected !== null ? lockedKeys(result, slotOf(list, entry, selected)) : new Map<string, string>());
  const isLocked = (c: Column): boolean => c.readOnly || !c.editable || locks.has(c.key);
  const whyLocked = (c: Column): string | null => (c.readOnly ? null : (locks.get(c.key) ?? c.reason));

  function select(i: number): void {
    selected = i;
    formError = '';
    const e = entries[i];
    const d: Record<string, string | boolean> = {};
    if (e) for (const c of columns) {
      const v = e[c.key];
      if (c.kind === 'redacted' || isRedacted(v)) continue;
      if (c.kind === 'boolean') d[c.key] = Boolean(v);
      else if (c.kind !== 'complex') d[c.key] = v === undefined ? '' : String(v);
    }
    draft = d;
    shown = { ...d };
  }

  function chooseList(id: string): void {
    listId = id;
    selected = null;
    draft = {};
    formError = '';
    newSlotError = '';
  }

  function apply(): void {
    if (!list || !entry || selected === null) return;
    const slot = slotOf(list, entry, selected);
    if (slot === undefined) {
      formError = `this entry has no ${list.address}`;
      return;
    }
    const edited: Record<string, string | number | boolean> = {};
    for (const c of columns) {
      if (c.kind === 'complex' || c.kind === 'redacted' || c.readOnly || isRedacted(entry[c.key])) continue;
      const raw = draft[c.key];
      if (raw === undefined || raw === shown[c.key]) continue;
      const parsed = parseCell(c, raw, locks.get(c.key));
      if (!parsed.ok) {
        formError = `${c.key}: ${parsed.error}`;
        return;
      }
      edited[c.key] = parsed.value;
    }
    const changes = changedValues(entry, edited);
    formError = '';
    if (Object.keys(changes).length === 0) return;
    const pos = selected;
    if (session.setChannel(list.list, slot, changes)) select(pos);
    else formError = session.state.error ?? 'refused';
  }

  function remove(): void {
    if (!list || !list.delete || !entry || selected === null) return;
    const slot = slotOf(list, entry, selected);
    if (slot === undefined) return;
    if (session.deleteChannels(list.list, [slot])) selected = null;
    else formError = session.state.error ?? 'refused';
  }

  function create(): void {
    if (!list || !list.create) return;
    const n = Number(newSlot);
    if (newSlot.trim() === '' || !Number.isInteger(n) || n < 0) {
      newSlotError = 'enter a slot number (a whole number)';
      return;
    }
    newSlotError = '';
    if (session.setChannel(list.list, n, {})) newSlot = '';
    else newSlotError = session.state.error ?? 'refused';
  }
</script>

<section>
  <h2>Channels</h2>
  {#if lists.length === 0}
    <p class="muted">This document has no editable lists.</p>
  {:else}
    <div class="row">
      <label>
        List
        <select value={list?.list ?? ''} onchange={(e) => chooseList(e.currentTarget.value)}>
          {#each lists as l (l.list)}
            <option value={l.list}>{l.list}</option>
          {/each}
        </select>
      </label>
      {#if list && !list.delete}
        <span class="muted">
          {list.fixed_size !== null ? `${list.fixed_size} fixed entries` : 'Fixed entries'}, addressed by {list.address}: they can be changed, not removed.
        </span>
      {/if}
    </div>
    {#if got && !got.ok}<p class="error-text" role="alert">{got.error}</p>{/if}

    {#if result && entries.length === 0}
      <p class="muted">This list is empty.</p>
    {/if}

    <div class="split">
      {#if entries.length > 0}
        <div class="tablewrap grid">
          <table>
            <thead>
              <tr>{#each columns as c (c.key)}<th>{c.key}</th>{/each}</tr>
            </thead>
            <tbody>
              {#each entries as e, i (i)}
                <tr class={{ selected: selected === i }} onclick={() => select(i)} tabindex="0" onkeydown={(ev) => (ev.key === 'Enter' || ev.key === ' ') && select(i)}>
                  {#each columns as c (c.key)}<td>{cellText(e, c)}</td>{/each}
                </tr>
              {/each}
            </tbody>
          </table>
        </div>
      {/if}

      {#if entry && list}
        <aside class="detail">
          <h3>{list.list}, entry {selected}</h3>
          <form
            onsubmit={(ev) => {
              ev.preventDefault();
              apply();
            }}
          >
            {#if st.effects.length > 0}
              <ul class="effects" role="status" aria-label="Side effects">
                {#each st.effects as text (text)}<li>{text}</li>{/each}
              </ul>
            {/if}
            {#each columns as c (c.key)}
              {#if c.kind === 'complex' || c.kind === 'redacted' || isRedacted(entry[c.key])}
                <div class="field">
                  <span class="label">{c.key}</span>
                  <code class="json">{cellText(entry, c)}</code>
                </div>
              {:else if c.kind === 'boolean'}
                <label class="field check">
                  <input type="checkbox" disabled={isLocked(c)} checked={Boolean(draft[c.key])} onchange={(ev) => (draft[c.key] = ev.currentTarget.checked)} />
                  {c.key}
                </label>
              {:else if c.kind === 'choice'}
                <label class="field">
                  <span class="label">{c.key}</span>
                  <select disabled={isLocked(c)} value={String(draft[c.key] ?? '')} onchange={(ev) => (draft[c.key] = ev.currentTarget.value)}>
                    {#each c.choices ?? [] as choice (choice)}<option value={choice}>{choice}</option>{/each}
                  </select>
                </label>
              {:else}
                <label class="field">
                  <span class="label">{c.key}</span>
                  <input
                    type="text"
                    inputmode={c.kind === 'number' ? 'numeric' : 'text'}
                    disabled={isLocked(c)}
                    value={String(draft[c.key] ?? '')}
                    oninput={(ev) => (draft[c.key] = ev.currentTarget.value)}
                  />
                  <span class="hint">{rangeText(c)}</span>
                </label>
              {/if}
              {#if whyLocked(c)}<span class="hint reason" data-reason={c.key}>{whyLocked(c)}</span>{/if}
              {#if c.effects.length > 0}<span class="hint effect-hint" data-effects={c.key}>A change {c.effects.join('; ')}.</span>{/if}
            {/each}
            {#if formError}<p class="error-text" role="alert">{formError}</p>{/if}
            <div class="row">
              <button type="submit" class="primary">Apply</button>
              {#if list.delete}<button type="button" onclick={remove}>Delete this entry</button>{/if}
            </div>
          </form>
        </aside>
      {/if}
    </div>

    {#if list?.create}
      <div class="row addrow">
        <label>
          New entry in slot
          <input type="text" inputmode="numeric" bind:value={newSlot} oninput={() => (newSlotError = '')} aria-invalid={newSlotError ? 'true' : undefined} />
        </label>
        <button type="button" onclick={create}>Create</button>
        <span class="muted">The core fills a new entry with its defaults.</span>
        {#if newSlotError}<p class="error-text" role="alert" aria-label="Slot error">{newSlotError}</p>{/if}
      </div>
    {/if}
  {/if}
</section>
