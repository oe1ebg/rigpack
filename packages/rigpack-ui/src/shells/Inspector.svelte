<script lang="ts">
  import { Checkbox, Text } from '@svar-ui/svelte-core';
  import CollectionEditor from '../components/CollectionEditor.svelte';
  import ReferencePicker from '../components/ReferencePicker.svelte';
  import { sessionRefs, shapeOf } from '../logic/refs.js';
  import { tick } from 'svelte';
  import { cellText, changedValues, lockedKeys, parseCell, shownRange, slotOf } from '../logic/channels.js';
  import type { Column } from '../logic/channels.js';
  import { groupFields, headerText, labelOf, toDisplay } from '../logic/display.js';
  import type { Rec } from '../logic/doc.js';
  import { isRedacted, REDACTED_TEXT } from '../logic/format.js';
  import type { Session, SessionState } from '../logic/session.js';
  import { formOf, helpOf } from '../logic/settingsForm.js';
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
  // a counter that makes a checkbox show what the document holds again after a refused edit
  let reset = $state(0);
  let root: HTMLElement | undefined = $state();

  const position = $derived(ui.view === 'list' && !ui.product ? ui.entry : null);
  const many = $derived(ui.view === 'list' && !ui.product && ui.selection.length > 1);
  const entry = $derived(position !== null ? entries[position] : undefined);
  const slot = $derived(list && entry && position !== null ? slotOf(list, entry, position) : undefined);
  const locks = $derived(slot !== undefined ? lockedKeys(result, slot) : new Map<string, string>());
  const isLocked = (c: Column): boolean => c.readOnly || !c.editable || locks.has(c.key);
  const whyLocked = (c: Column): string | null => (c.readOnly ? null : (locks.get(c.key) ?? c.reason));
  const isSecret = (c: Column, e: Rec): boolean => c.kind === 'redacted' || isRedacted(e[c.key]);
  const groups = $derived(groupFields(columns));
  const inputText = (e: Rec, c: Column): string => {
    const v = e[c.key];
    return typeof v === 'number' && c.display_format ? toDisplay(v, c.display_format) : String(v ?? '');
  };
  // by key: a change of the session rebuilds the columns, and the id of a field stays the same
  const fieldId = (c: Column): string => `rp-field-${columns.findIndex((x) => x.key === c.key)}`;

  // the selected entries, for a bulk set
  const picked = $derived(many && list ? ui.selection.map((p) => ({ position: p, entry: entries[p] })).filter((e): e is { position: number; entry: Rec } => e.entry !== undefined) : []);
  const bulkColumns = $derived(
    columns.filter((c) => !c.readOnly && c.editable && c.kind !== 'redacted' && c.kind !== 'complex' && shapeOf(c, picked[0]?.entry[c.key]) !== 'collection' && !picked.some((p) => isRedacted(p.entry[c.key]))),
  );
  const differs = (c: Column): boolean => new Set(picked.map((p) => JSON.stringify(p.entry[c.key]))).size > 1;
  // the tags of the entries name different target lists: then no entry's tag or value stands for the others
  const tagsDiffer = (c: Column): boolean =>
    (c.references ?? []).some((r) => {
      const key = r.tag?.key;
      return key !== undefined && new Set(picked.map((p) => JSON.stringify(p.entry[key]))).size > 1;
    });
  const sharedText = (c: Column): string => (differs(c) || !picked[0] ? '' : inputText(picked[0].entry, c));

  const got = $derived(ui.view === 'settings' && !ui.product && st.document ? session.settings() : null);
  const field = $derived(got && got.ok ? formOf(got.value).find((f) => f.key === ui.setting) : undefined);

  // the refusal text belongs to the selection it came from
  $effect(() => {
    void position;
    void ui.list;
    void ui.selection;
    refusal = '';
  });

  // a finding link asks for the focus on a field of the entry; each request is used once
  let used: UiState['focus'] = null;
  $effect(() => {
    const request = ui.focus;
    if (!request || request === used || !root) return;
    used = request;
    void tick().then(() => {
      const holder = root?.querySelector<HTMLElement>(`[data-field="${CSS.escape(request.field)}"]`);
      (holder?.querySelector<HTMLElement>('[data-primary]:not(:disabled), [data-remove]') ?? holder?.querySelector<HTMLElement>('input, select') ?? holder)?.focus();
    });
  });

  // after a commit the input or select shows the value of the document in its display format; the element stays, so it keeps
  // the focus. The input event lets the SVAR input take over the value.
  async function show(c: Column, text: () => string): Promise<void> {
    await tick();
    const el = root?.querySelector<HTMLInputElement | HTMLSelectElement>(`[id="${fieldId(c)}"]`);
    if (!el || el.value === text()) return;
    el.value = text();
    if (el.tagName === 'INPUT') el.dispatchEvent(new Event('input', { bubbles: true }));
  }

  function failed(c: Column, message: string): void {
    refusal = `${c.key}: ${message}`;
    reset += 1;
  }

  function takeRefusal(): string {
    const text = session.state.error ?? 'refused';
    // the text is shown here, not in the banner
    session.clearError();
    return text;
  }

  function commit(c: Column, input: string | boolean): void {
    apply(c, input);
    if (c.kind !== 'boolean') void show(c, () => (entry ? inputText(entry, c) : ''));
  }

  function apply(c: Column, input: string | boolean): void {
    if (!list || !entry || slot === undefined) return;
    const parsed = parseCell(c, input, locks.get(c.key), true);
    if (!parsed.ok) return failed(c, parsed.error);
    const changes = changedValues(entry, { [c.key]: parsed.value });
    refusal = '';
    if (Object.keys(changes).length > 0 && !session.setChannel(list.list, slot, changes)) {
      refusal = takeRefusal();
      reset += 1;
    }
  }

  const refShape = (c: Column, e: Rec | undefined): 'collection' | 'single' | null => shapeOf(c, e?.[c.key]);
  // read again after every change of the document
  const refsOf = (c: Column): ReturnType<typeof sessionRefs> => (st.document ? sessionRefs(session, c.references) : []);

  /** Store a reference or a collection of the selected entry; the text of a refusal, or null. */
  function writeRef(values: Record<string, unknown>): string | null {
    if (!list || slot === undefined) return 'no entry is selected';
    refusal = '';
    return session.setChannel(list.list, slot, values) ? null : takeRefusal();
  }

  function writeRefs(c: Column, value: unknown, tag: Record<string, unknown>): string | null {
    if (!list) return 'no list is shown';
    const items = picked
      .map((p) => ({ slot: slotOf(list, p.entry, p.position), values: { [c.key]: value, ...tag } }))
      .filter((i): i is { slot: number; values: Record<string, unknown> } => i.slot !== undefined);
    refusal = '';
    return session.setChannels(list.list, items) ? null : takeRefusal();
  }

  function commitMany(c: Column, input: string | boolean): void {
    // the empty choice is "no change"; an emptied text field sets an empty text, an emptied number field is refused
    if (c.kind === 'choice' && input === '') return;
    applyMany(c, input);
    if (c.kind !== 'boolean') void show(c, () => sharedText(c));
  }

  function applyMany(c: Column, input: string | boolean): void {
    if (!list) return;
    const parsed = parseCell(c, input, null, true);
    if (!parsed.ok) return failed(c, parsed.error);
    const items = picked
      .map((p) => ({ slot: slotOf(list, p.entry, p.position), entry: p.entry }))
      .filter((i): i is { slot: number; entry: Rec } => i.slot !== undefined)
      .filter((i) => changedValues(i.entry, { [c.key]: parsed.value })[c.key] !== undefined)
      .map((i) => ({ slot: i.slot, values: { [c.key]: parsed.value } }));
    refusal = '';
    if (items.length > 0 && !session.setChannels(list.list, items)) {
      refusal = takeRefusal();
      reset += 1;
    }
  }
</script>

{#snippet sideEffects()}
  {#if st.effects.length > 0}
    <ul class="effects" role="status" aria-label="Side effects">
      {#each st.effects as text, i (i)}<li>{text}</li>{/each}
    </ul>
  {/if}
{/snippet}

<aside class="inspector" aria-label="Inspector" bind:this={root}>
  <h2>Inspector</h2>
  {#if many && list}
    <h3>{ui.selection.length} entries selected</h3>
    {@render sideEffects()}
    {#each bulkColumns as c (c.key)}
      <div class="field" data-field={c.key} tabindex="-1">
        {#if c.references}
          <span class="label">{labelOf(c.key, c)}</span>
          {#key `${list.list}:${ui.selection.join()}`}
            <ReferencePicker
              resolved={refsOf(c)}
              name={labelOf(c.key, c)}
              id={fieldId(c)}
              value={differs(c) || tagsDiffer(c) ? undefined : picked[0]?.entry[c.key]}
              holder={tagsDiffer(c) ? undefined : picked[0]?.entry}
              blank={differs(c) || tagsDiffer(c) ? '(values differ)' : '(no change)'}
              commit={(v, tag) => writeRefs(c, v, tag)}
            />
          {/key}
        {:else if c.kind === 'boolean'}
          {#key reset}
            <Checkbox id={fieldId(c)} label={labelOf(c.key, c)} value={sharedText(c) === 'true'} onchange={(ev) => commitMany(c, ev.value)} />
          {/key}
        {:else if c.kind === 'choice'}
          <label>
            <span class="label">{labelOf(c.key, c)}</span>
            {#key `${list.list}:${ui.selection.join()}`}
              <select id={fieldId(c)} value={sharedText(c)} onchange={(ev) => commitMany(c, ev.currentTarget.value)}>
                <option value="">{differs(c) ? '(values differ)' : '(no change)'}</option>
                {#each c.choices ?? [] as choice (choice)}<option value={choice}>{choice}</option>{/each}
              </select>
            {/key}
          </label>
        {:else}
          <label for={fieldId(c)}>{labelOf(c.key, c)}</label>
          {#key `${list.list}:${ui.selection.join()}`}
            <Text id={fieldId(c)} value={sharedText(c)} placeholder={differs(c) ? 'values differ' : ''} onchange={(ev) => !ev.input && commitMany(c, String(ev.value))} />
          {/key}
          <span class="hint">{shownRange(c)}</span>
        {/if}
        {#if differs(c) || (c.references && tagsDiffer(c))}<span class="hint">The values of these entries differ.</span>{/if}
      </div>
    {/each}
    {#if refusal}<p class="error-text" role="alert">{refusal}</p>{/if}
  {:else if entry && list}
    <h3>{list.list}, entry {position}</h3>
    {@render sideEffects()}
    {#each groups as g (g.group)}
      <fieldset class="group">
        <legend>{g.group}</legend>
        {#each g.items as c (c.key)}
          <div class="field" data-field={c.key} tabindex="-1">
            {#if refShape(c, entry) && !isSecret(c, entry)}
              <span class="label">{labelOf(c.key, c)}</span>
              {#key `${list.list}:${position}`}
                {#if refShape(c, entry) === 'collection'}
                  <CollectionEditor
                    field={c}
                    resolved={refsOf(c)}
                    value={entry[c.key]}
                    name={labelOf(c.key, c)}
                    id={fieldId(c)}
                    editable={!isLocked(c)}
                    holder={entry}
                    commit={(next, tag) => writeRef({ [c.key]: next, ...tag })}
                  />
                {:else}
                  <ReferencePicker
                    resolved={refsOf(c)}
                    name={labelOf(c.key, c)}
                    id={fieldId(c)}
                    value={entry[c.key]}
                    holder={entry}
                    disabled={isLocked(c)}
                    commit={(v, tag) => writeRef({ [c.key]: v, ...tag })}
                  />
                {/if}
              {/key}
            {:else if c.kind === 'complex' || isSecret(c, entry)}
              <span class="label">{labelOf(c.key, c)}</span>
              <code class="json">{isSecret(c, entry) ? REDACTED_TEXT : cellText(entry, c)}</code>
            {:else if c.kind === 'boolean'}
              {#key `${position}:${reset}`}
                <Checkbox id={fieldId(c)} label={labelOf(c.key, c)} value={Boolean(entry[c.key])} disabled={isLocked(c)} onchange={(ev) => commit(c, ev.value)} />
              {/key}
            {:else if c.kind === 'choice'}
              <label>
                <span class="label">{labelOf(c.key, c)}</span>
                {#key `${list.list}:${position}`}
                  <select id={fieldId(c)} disabled={isLocked(c)} value={String(entry[c.key] ?? '')} onchange={(ev) => commit(c, ev.currentTarget.value)}>
                    <!-- a raw code without a name is still shown -->
                    {#if entry[c.key] !== undefined && !(c.choices ?? []).includes(String(entry[c.key]))}<option value={String(entry[c.key])}>{String(entry[c.key])} (no name)</option>{/if}
                    {#each c.choices ?? [] as choice (choice)}<option value={choice}>{choice}</option>{/each}
                  </select>
                {/key}
              </label>
            {:else}
              <label for={fieldId(c)} class="label">{headerText(c.key, c)}</label>
              {#key `${list.list}:${position}`}
                <Text id={fieldId(c)} value={inputText(entry, c)} disabled={isLocked(c)} onchange={(ev) => !ev.input && commit(c, String(ev.value))} />
              {/key}
              <span class="hint">{shownRange(c)}</span>
            {/if}
            {#if c.readOnly}<span class="hint">{labelOf(c.key, c)} is read only.</span>{/if}
            {#if whyLocked(c)}<span class="hint reason" data-reason={c.key}>{whyLocked(c)}</span>{/if}
            {#if c.effects.length > 0}<span class="hint">A change {c.effects.join('; ')}.</span>{/if}
          </div>
        {/each}
      </fieldset>
    {/each}
    {#if refusal}<p class="error-text" role="alert">{refusal}</p>{/if}
  {:else if field}
    {const help = $derived(helpOf(field))}
    <h3>{help.heading}</h3>
    {#if help.key}<p class="hint">Key: {help.key}</p>{/if}
    <p class="hint">Group: {help.group}</p>
    <p class="hint">Type: {help.type}</p>
    {#each help.lines as line, n (n)}<p class="hint">{line}</p>{/each}
  {:else if ui.view === 'settings' && !ui.product}
    <p class="muted">Nothing is selected. Click a setting or move the focus to it with the Tab key.</p>
  {:else}
    <p class="muted">Nothing is selected. Select an entry of a list or a setting.</p>
  {/if}
</aside>

<style>
  .inspector {
    overflow-wrap: anywhere;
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
  .group {
    border: 0;
    margin: 0 0 var(--rp-space-3);
    padding: 0;
  }
  .group legend {
    font-weight: var(--rp-weight-strong);
    padding: 0;
    margin-bottom: var(--rp-space-2);
  }
  .label {
    font-weight: var(--rp-weight-strong);
  }
  select {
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
