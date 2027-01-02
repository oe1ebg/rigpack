<script lang="ts">
  import { tick } from 'svelte';
  import { labelOf } from '../logic/display.js';
  import { displayValue, shortValue } from '../logic/format.js';
  import { coerceSetting, formOf, inputText, isRawChoice, rangeHint, searchSettings, settingGroups } from '../logic/settingsForm.js';
  import StatePanel from './StatePanel.svelte';
  import CollectionEditor from './CollectionEditor.svelte';
  import ReferencePicker from './ReferencePicker.svelte';
  import { choosable, sessionRefs, shapeOf } from '../logic/refs.js';
  import type { SettingField } from '../logic/settingsForm.js';
  import type { Session, SessionState } from '../logic/session.js';

  interface Props {
    st: SessionState;
    session: Session;
    /** Called with the key of a setting when it is clicked or takes the focus (the shell's inspector shows that setting). */
    onselect?: (key: string) => void;
    /** Offers "Open another file" for a document without settings. */
    onopen?: () => void;
    /** The search text, when the host keeps it; else the form keeps its own. */
    query?: string;
    onquery?: (query: string) => void;
    /** A request to focus a setting; `onfocused` is called when it was served. */
    focus?: { key: string } | null;
    onfocused?: () => void;
  }
  let { st, session, onselect, onopen, query, onquery, focus = null, onfocused }: Props = $props();

  let own = $state('');
  const search = $derived(query ?? own);
  function setSearch(text: string): void {
    own = text;
    onquery?.(text);
  }
  // counts the "Try again" requests: each asks the core again
  let tries = $state(0);
  let root: HTMLElement | undefined = $state();

  let errors: Record<string, string> = $state({});
  // the form is built from `settingsGet` at run time: type, choices, range, unit and read-only flag of each setting
  const got = $derived.by(() => {
    void tries;
    return st.document ? session.settings() : null;
  });
  const fields: SettingField[] = $derived(got && got.ok ? formOf(got.value) : []);
  const shown = $derived(searchSettings(fields, search));
  const groups = $derived(settingGroups(shown));

  // the control of the requested setting takes the focus; the row of a setting that is locked or has no usable control
  $effect(() => {
    const request = focus;
    if (!request || !root) return;
    void tick().then(() => {
      // by the row: a locked collection has no control with the id of the setting
      const row = root?.querySelector<HTMLElement>(`[data-setting="${CSS.escape(request.key)}"]`);
      if (!row) return;
      const control = row.hasAttribute('tabindex')
        ? null
        : (row.querySelector<HTMLElement>(`input[id="s-${CSS.escape(request.key)}"]:not(:disabled), select[id="s-${CSS.escape(request.key)}"]:not(:disabled)`) ??
          row.querySelector<HTMLElement>('[data-remove]'));
      if (control) control.focus();
      else {
        // a row that is no Tab stop still takes the focus of a link
        if (!row.hasAttribute('tabindex')) row.tabIndex = -1;
        row.focus();
      }
      onfocused?.();
    });
  });

  const refsOf = (f: SettingField): ReturnType<typeof sessionRefs> => (st.document ? sessionRefs(session, f.references) : []);
  const holder = $derived(Object.fromEntries(fields.map((f) => [f.key, f.value])));

  /** Store a reference or a collection; the text of a refusal, or null. */
  function writeRef(f: SettingField, value: unknown): string | null {
    if (session.setSetting(f.key, value)) return null;
    const text = session.state.error ?? 'refused';
    session.clearError();
    return text;
  }

  function commitText(f: SettingField, el: HTMLInputElement): void {
    commit(f, el.value);
    // a taken value shows in its display format, also when the document holds it already
    if (!errors[f.key]) void tick().then(() => {
      const now = fields.find((x) => x.key === f.key);
      if (now) el.value = inputText(now);
    });
  }

  function commit(f: SettingField, input: string | boolean): void {
    if (f.kind === 'redacted') return;
    const c = coerceSetting(f, input);
    if (!c.ok) {
      errors[f.key] = c.error;
      return;
    }
    if (c.value === f.value) {
      delete errors[f.key];
      return;
    }
    if (session.setSetting(f.key, c.value)) delete errors[f.key];
    else errors[f.key] = session.state.error ?? 'refused';
  }
</script>

<section bind:this={root}>
  <h2>Settings</h2>
  {#if got && !got.ok}
    <StatePanel kind="error" text={got.error} actions={[{ label: 'Try again', run: () => (tries += 1) }]} />
  {:else if fields.length === 0}
    <StatePanel kind="empty" text="This document has no settings." actions={onopen ? [{ label: 'Open another file…', run: onopen }] : []} />
  {:else}
    <div class="row wrap">
      <label class="settings-search">
        <span>Search settings</span>
        <input type="search" value={search} oninput={(e) => setSearch(e.currentTarget.value)} />
      </label>
      <span class="muted" role="status" aria-label="Settings shown">{shown.length} of {fields.length} settings shown</span>
    </div>
    {#if st.effects.length > 0}
      <ul class="effects" role="status" aria-label="Side effects">
        {#each st.effects as text (text)}<li>{text}</li>{/each}
      </ul>
    {/if}
    {#if shown.length === 0}
      <StatePanel kind="empty" text="No setting matches the search." actions={[{ label: 'Show every setting', run: () => setSearch('') }]} />
    {/if}
    {#each groups as g (g.group)}
      <fieldset class="settings-group">
        <legend>{g.group}</legend>
        <div class="settings">
      {#each g.items as f (f.key)}
        <!-- a locked or read-only setting has no control that takes the focus: its row does, so it can be selected -->
        {const shape = $derived(f.kind === 'redacted' ? null : shapeOf(f, f.value))}
        {const rowFocus = $derived(onselect !== undefined && (!f.editable || f.readOnly || (f.kind === 'complex' && shape === null) || f.kind === 'redacted'))}
        <!-- svelte-ignore a11y_no_noninteractive_tabindex -->
        <div
          class={['setting', { bad: errors[f.key], locked: !f.editable && !f.readOnly }]}
          data-setting={f.key}
          role={rowFocus ? 'group' : undefined}
          aria-label={rowFocus ? `Details of ${labelOf(f.key, f)}` : undefined}
          tabindex={rowFocus ? 0 : undefined}
          onfocusin={() => onselect?.(f.key)}
          onclick={() => onselect?.(f.key)}
        >
          {#if shape === null}<label for={`s-${f.key}`}>{labelOf(f.key, f)}</label>{:else}<span class="label">{labelOf(f.key, f)}</span>{/if}
          {#if f.kind === 'redacted'}
            <code class="json redacted" id={`s-${f.key}`}>{displayValue(f.value, true)}</code>
          {:else if shape === 'collection'}
            <CollectionEditor
              field={f}
              resolved={refsOf(f)}
              value={f.value}
              name={labelOf(f.key, f)}
              id={`s-${f.key}`}
              editable={f.editable && !f.readOnly}
              {holder}
              fixedTag
              commit={(next) => writeRef(f, next)}
            />
          {:else if shape === 'single' && !f.readOnly}
            <!-- one setting per call: the tag stays, so only its list is offered -->
            {const choices = $derived(choosable(refsOf(f), holder, true))}
            <ReferencePicker
              resolved={choices}
              name={labelOf(f.key, f)}
              id={`s-${f.key}`}
              value={f.value}
              {holder}
              disabled={!f.editable || choices.length === 0}
              reason={choices.length === 0 ? 'The stored tag names no target list.' : null}
              commit={(v) => writeRef(f, v)}
            />
          {:else if f.readOnly || f.kind === 'complex'}
            <code class="json" id={`s-${f.key}`}>{typeof f.value === 'number' ? inputText(f) : shortValue(f.value, 100)}</code>
          {:else if f.kind === 'choice'}
            <select id={`s-${f.key}`} disabled={!f.editable} value={String(f.value)} onchange={(e) => commit(f, e.currentTarget.value)}>
              {#if isRawChoice(f)}<option value={String(f.value)}>{String(f.value)} (no name)</option>{/if}
              {#each f.choices ?? [] as v (v)}<option value={v}>{v}</option>{/each}
            </select>
          {:else if f.kind === 'boolean'}
            <input id={`s-${f.key}`} type="checkbox" disabled={!f.editable} checked={Boolean(f.value)} onchange={(e) => commit(f, e.currentTarget.checked)} />
          {:else}
            <input id={`s-${f.key}`} type="text" disabled={!f.editable} inputmode={f.kind === 'number' ? (f.display_format ? 'decimal' : 'numeric') : 'text'} value={inputText(f)} onchange={(e) => commitText(f, e.currentTarget)} />
          {/if}
          <span class="hint">{rangeHint(f)}</span>
          {#if f.reason && !f.readOnly}<span class="hint reason" data-reason={f.key}>{f.reason}</span>{/if}
          {#if f.effects.length > 0}<span class="hint effect-hint" data-effects={f.key}>A change {f.effects.join('; ')}.</span>{/if}
          {#if errors[f.key]}<span class="error-text" role="alert">{errors[f.key]}</span>{/if}
        </div>
      {/each}
        </div>
      </fieldset>
    {/each}
  {/if}
</section>

<style>
  .settings-group {
    min-width: 0;
    margin: 0 0 12px;
    border: 1px solid var(--line);
    border-radius: 6px;
  }
  .settings-group legend {
    font-weight: 600;
  }
  .settings {
    grid-template-columns: repeat(auto-fill, minmax(min(100%, 17rem), 1fr));
  }
  .setting {
    min-width: 0;
    overflow-wrap: anywhere;
  }
  .setting :is(input:not([type='checkbox']), select) {
    max-width: 100%;
  }
  /* a click on a disabled control reaches its row, which selects the setting */
  .setting :disabled {
    pointer-events: none;
  }
</style>
