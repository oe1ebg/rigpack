<script lang="ts">
  import { cellText, changedValues, lockedKeys, parseCell, rangeText, slotOf } from '../logic/channels.js';
  import type { Column } from '../logic/channels.js';
  import type { Rec } from '../logic/doc.js';
  import { isRedacted, REDACTED_TEXT } from '../logic/format.js';
  import type { Session, SessionState } from '../logic/session.js';
  import { formOf, rangeHint } from '../logic/settingsForm.js';
  import type { ChannelList, ChannelsGetResult } from 'rigpack-js';
  import type { UiState } from '../state/ui.js';

  interface Props {
    st: SessionState;
    session: Session;
    ui: UiState;
    list: ChannelList | undefined;
    result: ChannelsGetResult | null;
    columns: Column[];
    entries: Rec[];
  }
  let { st, session, ui, list, result, columns, entries }: Props = $props();

  let refusal = $state('');

  const position = $derived(ui.view === 'list' ? ui.entry : null);
  const entry = $derived(position !== null ? entries[position] : undefined);
  const slot = $derived(list && entry && position !== null ? slotOf(list, entry, position) : undefined);
  const locks = $derived(slot !== undefined ? lockedKeys(result, slot) : new Map<string, string>());
  const isLocked = (c: Column): boolean => c.readOnly || !c.editable || locks.has(c.key);
  const whyLocked = (c: Column): string | null => (c.readOnly ? null : (locks.get(c.key) ?? c.reason));
  const isSecret = (c: Column, e: Rec): boolean => c.kind === 'redacted' || isRedacted(e[c.key]);

  const got = $derived(ui.view === 'settings' && st.document ? session.settings() : null);
  const field = $derived(got && got.ok ? formOf(got.value).find((f) => f.key === ui.setting) : undefined);

  // the refusal text belongs to the selection it came from
  $effect(() => {
    void position;
    void ui.list;
    refusal = '';
  });

  function commit(c: Column, input: string | boolean, el: { value: string; checked?: boolean }): void {
    if (!list || !entry || slot === undefined) return;
    const parsed = parseCell(c, input, locks.get(c.key));
    let failure = '';
    if (!parsed.ok) failure = `${c.key}: ${parsed.error}`;
    else {
      const changes = changedValues(entry, { [c.key]: parsed.value });
      if (Object.keys(changes).length > 0 && !session.setChannel(list.list, slot, changes)) {
        failure = session.state.error ?? 'refused';
        // the text is shown here, not in the banner
        session.clearError();
      }
    }
    refusal = failure;
    if (failure) {
      // show what the document holds again
      if (c.kind === 'boolean') el.checked = Boolean(entry[c.key]);
      else el.value = String(entry[c.key] ?? '');
    }
  }
</script>

<aside class="inspector" aria-label="Inspector">
  <h2>Inspector</h2>
  {#if entry && list}
    <h3>{list.list}, entry {position}</h3>
    {#if st.effects.length > 0}
      <ul class="effects" role="status" aria-label="Side effects">
        {#each st.effects as text (text)}<li>{text}</li>{/each}
      </ul>
    {/if}
    {#each columns as c (c.key)}
      <div class="field">
        {#if c.kind === 'complex' || isSecret(c, entry)}
          <span class="label">{c.key}</span>
          <code class="json">{isSecret(c, entry) ? REDACTED_TEXT : cellText(entry, c)}</code>
        {:else if c.kind === 'boolean'}
          <label>
            <input type="checkbox" disabled={isLocked(c)} checked={Boolean(entry[c.key])} onchange={(ev) => commit(c, ev.currentTarget.checked, ev.currentTarget)} />
            {c.key}
          </label>
        {:else if c.kind === 'choice'}
          <label>
            <span class="label">{c.key}</span>
            <select disabled={isLocked(c)} value={String(entry[c.key] ?? '')} onchange={(ev) => commit(c, ev.currentTarget.value, ev.currentTarget)}>
              <!-- a raw code without a name is still shown -->
              {#if entry[c.key] !== undefined && !(c.choices ?? []).includes(String(entry[c.key]))}<option value={String(entry[c.key])}>{String(entry[c.key])} (no name)</option>{/if}
              {#each c.choices ?? [] as choice (choice)}<option value={choice}>{choice}</option>{/each}
            </select>
          </label>
        {:else}
          <label>
            <span class="label">{c.key}</span>
            <input
              type="text"
              inputmode={c.kind === 'number' ? 'numeric' : 'text'}
              disabled={isLocked(c)}
              value={String(entry[c.key] ?? '')}
              onchange={(ev) => commit(c, ev.currentTarget.value, ev.currentTarget)}
            />
          </label>
          <span class="hint">{rangeText(c)}</span>
        {/if}
        {#if whyLocked(c)}<span class="hint reason" data-reason={c.key}>{whyLocked(c)}</span>{/if}
        {#if c.effects.length > 0}<span class="hint">A change {c.effects.join('; ')}.</span>{/if}
      </div>
    {/each}
    {#if refusal}<p class="error-text" role="alert">{refusal}</p>{/if}
  {:else if field}
    <h3>{field.key}</h3>
    <p class="hint">Type: {field.type}{rangeHint(field) ? `, ${rangeHint(field)}` : ''}</p>
    {#if field.reason && !field.readOnly}<p class="hint reason" data-reason={field.key}>{field.reason}</p>{/if}
    {#if field.readOnly}<p class="hint">This setting is read only.</p>{/if}
    {#if field.effects.length > 0}<p class="hint">A change {field.effects.join('; ')}.</p>{/if}
  {:else}
    <p class="muted">Nothing is selected. Select an entry of a list or a setting.</p>
  {/if}
</aside>

<style>
  .inspector {
    padding: var(--rp-space-3) var(--rp-space-4);
    background: var(--rp-color-surface);
    border-left: 1px solid var(--rp-color-line);
    overflow: auto;
  }
  h2 {
    margin: 0 0 var(--rp-space-2);
    font-size: var(--rp-text-lg);
  }
  h3 {
    margin: 0 0 var(--rp-space-2);
    font-size: var(--rp-text-md);
  }
  .field {
    display: flex;
    flex-direction: column;
    gap: var(--rp-space-1);
    margin-bottom: var(--rp-space-3);
  }
  .field label {
    display: flex;
    flex-direction: column;
    gap: var(--rp-space-1);
  }
  .field input[type='checkbox'] {
    align-self: flex-start;
  }
  .label {
    font-weight: var(--rp-weight-strong);
  }
  select,
  input[type='text'] {
    min-height: var(--rp-control-height);
    border: 1px solid var(--rp-color-line);
    border-radius: var(--rp-radius);
    background: var(--rp-color-bg);
    color: var(--rp-color-text);
    font: inherit;
    padding: 0 var(--rp-space-2);
  }
  .error-text {
    color: var(--rp-color-error);
  }
</style>
