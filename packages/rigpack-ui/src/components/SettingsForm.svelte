<script lang="ts">
  import { displayValue, shortValue } from '../logic/format.js';
  import { coerceSetting, formOf, isRawChoice, rangeHint } from '../logic/settingsForm.js';
  import type { SettingField } from '../logic/settingsForm.js';
  import type { Session, SessionState } from '../logic/session.js';

  interface Props {
    st: SessionState;
    session: Session;
    /** Called with the key of a setting when it is clicked or takes the focus (the shell's inspector shows that setting). */
    onselect?: (key: string) => void;
  }
  let { st, session, onselect }: Props = $props();

  let errors: Record<string, string> = $state({});
  // the form is built from `settingsGet` at run time: type, choices, range, unit and read-only flag of each setting
  const got = $derived(st.document ? session.settings() : null);
  const fields: SettingField[] = $derived(got && got.ok ? formOf(got.value) : []);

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

<section>
  <h2>Settings</h2>
  {#if got && !got.ok}
    <p class="error-text" role="alert">{got.error}</p>
  {:else if fields.length === 0}
    <p class="muted">This document has no settings.</p>
  {:else}
    {#if st.effects.length > 0}
      <ul class="effects" role="status" aria-label="Side effects">
        {#each st.effects as text (text)}<li>{text}</li>{/each}
      </ul>
    {/if}
    <div class="settings">
      {#each fields as f (f.key)}
        <!-- a locked or read-only setting has no control that takes the focus: its row does, so it can be selected -->
        {@const rowFocus = onselect !== undefined && (!f.editable || f.readOnly || f.kind === 'complex' || f.kind === 'redacted')}
        <!-- svelte-ignore a11y_no_noninteractive_tabindex -->
        <div
          class="setting"
          class:bad={errors[f.key]}
          class:locked={!f.editable && !f.readOnly}
          role={rowFocus ? 'group' : undefined}
          aria-label={rowFocus ? `Details of ${f.key}` : undefined}
          tabindex={rowFocus ? 0 : undefined}
          onfocusin={() => onselect?.(f.key)}
          onclick={() => onselect?.(f.key)}
        >
          <label for={`s-${f.key}`}>{f.key}</label>
          {#if f.kind === 'redacted'}
            <code class="json redacted" id={`s-${f.key}`}>{displayValue(f.value, true)}</code>
          {:else if f.readOnly || f.kind === 'complex'}
            <code class="json" id={`s-${f.key}`}>{shortValue(f.value, 100)}</code>
          {:else if f.kind === 'choice'}
            <select id={`s-${f.key}`} disabled={!f.editable} value={String(f.value)} onchange={(e) => commit(f, e.currentTarget.value)}>
              {#if isRawChoice(f)}<option value={String(f.value)}>{String(f.value)} (no name)</option>{/if}
              {#each f.choices ?? [] as v (v)}<option value={v}>{v}</option>{/each}
            </select>
          {:else if f.kind === 'boolean'}
            <input id={`s-${f.key}`} type="checkbox" disabled={!f.editable} checked={Boolean(f.value)} onchange={(e) => commit(f, e.currentTarget.checked)} />
          {:else}
            <input id={`s-${f.key}`} type="text" disabled={!f.editable} inputmode={f.kind === 'number' ? 'numeric' : 'text'} value={String(f.value)} onchange={(e) => commit(f, e.currentTarget.value)} />
          {/if}
          <span class="hint">{rangeHint(f)}</span>
          {#if f.reason && !f.readOnly}<span class="hint reason" data-reason={f.key}>{f.reason}</span>{/if}
          {#if f.effects.length > 0}<span class="hint effect-hint" data-effects={f.key}>A change {f.effects.join('; ')}.</span>{/if}
          {#if errors[f.key]}<span class="error-text" role="alert">{errors[f.key]}</span>{/if}
        </div>
      {/each}
    </div>
  {/if}
</section>

<style>
  /* a click on a disabled control reaches its row, which selects the setting */
  .setting :disabled {
    pointer-events: none;
  }
</style>
