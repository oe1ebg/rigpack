<script lang="ts">
  import StatePanel from '../components/StatePanel.svelte';
  // The entry grid of the advanced shell (SPEC R15, ADR 0045): the SVAR grid shows what the kit's own view state says (which
  // entries, in which order); the grid keeps no second copy of the document. Search, sort and filter change the view only.
  import { Grid } from '@svar-ui/svelte-grid';
  import { Button, Modal } from '@svar-ui/svelte-core';
  import { tick, untrack } from 'svelte';
  import type { ChannelList } from 'rigpack-js';
  import { parseCell, shownRange, shownText, slotOf } from '../logic/channels.js';
  import type { Column } from '../logic/channels.js';
  import { headerText } from '../logic/display.js';
  import CollectionEditor from '../components/CollectionEditor.svelte';
  import ReferencePicker from '../components/ReferencePicker.svelte';
  import { columnRefs, namedCell, sessionRefs, shapeOf } from '../logic/refs.js';
  import type { Rec } from '../logic/doc.js';
  import { plural } from '../logic/format.js';
  import { refusal } from '../logic/session.js';
  import type { Referrer, Session } from '../logic/session.js';
  import { fromAction } from 'svelte/attachments';
  import { gridAria } from '../state/gridAria.js';
  import { ROW_KEYS, rowKey } from '../state/gridKeys.js';
  import type { RowKey, RowRange } from '../state/gridKeys.js';
  import { ariaSort, gridRows, moveRule, nextSort } from '../state/gridView.js';
  import type { ViewOptions } from '../state/gridView.js';
  import type { UiState, UiStore } from '../state/ui.js';

  interface Props {
    session: Session;
    store: UiStore;
    list: ChannelList;
    columns: Column[];
    entries: Rec[];
    ui: UiState;
    /** Open the place of a document path (a referrer of a refused delete); without it no button is offered. */
    onresolve?: (path: string) => void;
  }
  let { session, store, list, columns, entries, ui, onresolve }: Props = $props();

  const options: ViewOptions = $derived({ find: ui.find, sort: ui.sort, filters: ui.filters });
  const view = $derived(gridRows(entries, columns, options));
  const can = $derived(session.can());
  const rule = $derived(moveRule(list, options));
  const selection = $derived(ui.selection);
  const slotAt = (position: number): number | undefined => {
    const e = entries[position];
    return e ? slotOf(list, e, position) : undefined;
  };
  const selectedSlots = $derived(selection.map(slotAt).filter((s): s is number => s !== undefined));
  const one = $derived(selection.length === 1 && ui.entry !== null ? slotAt(ui.entry) : undefined);

  // the grid treats a row id of 0 as no row: the id of the entry at position n is n + 1
  const rowId = (position: number): number => position + 1;

  // the grid's own names for the columns: a document key may be any text, even "id"
  const fieldOf = (i: number): string => `f${i}`;
  const gridColumns = $derived(
    columns.map((c, i) => ({ id: fieldOf(i), header: headerText(c.key, c), sort: true, flexgrow: 1, width: 110 })),
  );
  // the targets that reference cells name: read again after every change of the document, which gives new entries
  const targets = $derived.by(() => {
    void entries;
    return columnRefs(session, columns);
  });
  // the text of a cell; search, sort and filter stay on the stored value
  function gridText(entry: Rec, c: Column): string {
    const resolved = c.kind === 'redacted' ? undefined : targets.get(c.key);
    return (resolved && namedCell(c, resolved, entry)) ?? shownText(entry, c);
  }
  const data = $derived(
    view.rows.map((m) => {
      const row: Record<string, string | number> = { id: rowId(m.index) };
      columns.forEach((c, i) => (row[fieldOf(i)] = gridText(m.entry, c)));
      return row;
    }),
  );
  const sortMarks = $derived.by(() => {
    const out: Record<string, { order: 'asc' | 'desc' }> = {};
    const i = columns.findIndex((c) => c.key === ui.sort?.key);
    if (ui.sort && i >= 0) out[fieldOf(i)] = { order: ui.sort.direction };
    return out;
  });
  const sortLabel = $derived(
    ui.sort ? `Sorted by ${columns.find((c) => c.key === ui.sort?.key)?.key ?? ''}, ${ariaSort(ui.sort, ui.sort.key)}` : 'Stored order',
  );

  // the row height follows the design tokens (the density), measured from a probe that is as high as a control
  let probe: HTMLElement | undefined = $state();
  let rowPx = $state(36);
  $effect(() => {
    if (!probe) return;
    const el = probe;
    const measure = (): void => {
      const h = Math.round(el.getBoundingClientRect().height);
      if (h > 0) rowPx = h;
    };
    measure();
    const watch = new ResizeObserver(measure);
    watch.observe(el);
    return () => watch.disconnect();
  });

  // the grid is one Tab stop: the header cells leave the Tab order (the sort stays on the mouse and on the sort state of the toolbar)
  function oneTabStop(node: HTMLElement): { destroy: () => void } {
    const fix = (): void => {
      node.querySelectorAll<HTMLElement>('[role="columnheader"][tabindex], .wx-header [tabindex]').forEach((el) => {
        if (el.getAttribute('tabindex') !== '-1') el.setAttribute('tabindex', '-1');
      });
    };
    fix();
    const watch = new MutationObserver(fix);
    watch.observe(node, { subtree: true, childList: true, attributes: true, attributeFilter: ['tabindex'] });
    return { destroy: () => watch.disconnect() };
  }

  // the grid's api: sort and selection are decided here, so the grid never reorders the rows itself
  interface GridApi {
    intercept: (name: string, handler: (ev: { key?: string }) => boolean | void) => void;
    on: (name: string, handler: (ev: { id: number }) => void) => void;
    exec: (name: string, data: Record<string, unknown>) => void;
    getState: () => { selectedRows: number[]; focusCell?: { column: string } | null };
  }
  let api: GridApi | undefined;
  function hookGrid(g: unknown): void {
    const a = g as GridApi;
    api = a;
    a.intercept('sort-rows', (ev) => {
      const i = columns.findIndex((_, n) => fieldOf(n) === ev.key);
      const c = columns[i];
      if (c) store.setSort(nextSort(untrack(() => ui.sort), c.key));
      return false;
    });
    a.on('select-row', (ev) => {
      const rows = a.getState().selectedRows.map((r) => r - 1);
      const id = ev.id - 1;
      store.selectEntries(rows.includes(id) ? [...rows.filter((r) => r !== id), id] : rows);
    });
  }
  // an entry selected from outside (a new entry, a finding link) is scrolled into view
  $effect(() => {
    const entry = ui.entry;
    if (entry !== null && api && data.some((r) => r.id === rowId(entry))) api.exec('scroll', { row: rowId(entry) });
  });

  // --- the row keys ---------------------------------------------------------------------------------------------------
  // the keys act on the order of the view; they reach the grid through its public `hotkeys` property
  let gridbox: HTMLElement | undefined = $state();
  let range: RowRange | null = null;
  let turn = 0;
  function onRowKey(key: RowKey, ev: Event): void {
    ev.preventDefault();
    const order = view.rows.map((m) => m.index);
    const next = rowKey(order, ui.selection, ui.entry, range, key);
    if (!next) return;
    range = next.range;
    store.selectEntries(next.selection);
    void showRow(rowId(next.cursor));
  }
  const hotkeys = Object.fromEntries(ROW_KEYS.map((key) => [key, (ev: Event) => onRowKey(key, ev)]));

  // scroll the row into view and put the focus on its cell, once the grid has rendered it
  async function showRow(id: number): Promise<void> {
    const mine = ++turn;
    const a = api;
    if (!a) return;
    const column = a.getState().focusCell?.column ?? fieldOf(0);
    a.exec('scroll', { row: id });
    for (let frame = 0; frame < 20 && mine === turn; frame += 1) {
      await tick();
      const cell = gridbox?.querySelector<HTMLElement>(`[data-row-id="${id}"][data-col-id=":${column}"]`);
      if (cell) {
        a.exec('focus-cell', { row: id, column, eventSource: 'key' });
        cell.focus({ preventScroll: true });
        return;
      }
      await new Promise((done) => requestAnimationFrame(done));
    }
  }

  // --- the actions ----------------------------------------------------------------------------------------------------
  let place = $state('');
  let notice = $state('');
  let toolbar: HTMLElement | undefined = $state();
  let filterKey = $state('');
  const activeFilterKey = $derived(columns.some((c) => c.key === filterKey) ? filterKey : (columns[0]?.key ?? ''));

  $effect(() => {
    void list.list;
    notice = '';
    place = '';
  });

  function at(): number | undefined | 'bad' {
    const t = place.trim();
    if (t === '') return undefined;
    const n = Number(t);
    return Number.isInteger(n) && n >= 0 ? n : 'bad';
  }

  function positionOf(slot: number): number {
    const got = session.channels(list.list);
    if (!got.ok) return -1;
    return (got.value.entries as Rec[]).findIndex((e, i) => slotOf(list, e, i) === slot);
  }

  function reveal(slot: number): void {
    notice = '';
    store.clearView();
    const p = positionOf(slot);
    if (p >= 0) store.selectEntries([p]);
  }

  function add(): void {
    const where = at();
    if (where === 'bad') return void (notice = 'The place must be a whole number.');
    const slot = session.addChannel(list.list, {}, where);
    if (slot !== null) return reveal(slot);
    // the core needs values: it answers with a request error; the shell never reads the wording
    if (session.lastAddKind === 'request') {
      draft = {};
      refDraft = {};
      tagDraft = {};
      formPlace = place;
      formReason = session.state.error ?? '';
      session.clearError();
      form = true;
    }
  }

  // --- the new-entry form ---------------------------------------------------------------------------------------------
  let form = $state(false);
  let draft: Record<string, string> = $state({});
  let formPlace = $state('');
  let formReason = $state('');
  const formColumns = $derived(columns.filter((c) => c.editable && !c.readOnly && c.kind !== 'redacted' && (c.kind !== 'complex' || c.references !== undefined)));
  // the references and collections the user touched in the form; the others are not sent
  let refDraft: Record<string, unknown> = $state({});
  let tagDraft: Record<string, Record<string, unknown>> = $state({});
  const formShape = (c: Column): 'collection' | 'single' | null => shapeOf(c, entries[0]?.[c.key]);
  const formRefs = (c: Column): ReturnType<typeof sessionRefs> => sessionRefs(session, c.references);

  function submitForm(): void {
    const values: Record<string, string | number | boolean> = {};
    const references: Record<string, unknown> = {};
    for (const c of formColumns) {
      if (c.references) {
        if (refDraft[c.key] !== undefined) Object.assign(references, { [c.key]: $state.snapshot(refDraft[c.key]) }, $state.snapshot(tagDraft[c.key] ?? {}));
        continue;
      }
      const text = (draft[c.key] ?? '').trim();
      if (text === '') continue;
      const got = c.kind === 'boolean' ? ({ ok: true, value: text === 'yes' } as const) : parseCell(c, c.kind === 'text' ? draft[c.key] ?? '' : text, null, true);
      if (!got.ok) return void (formReason = `${headerText(c.key, c)}: ${got.error}`);
      values[c.key] = got.value;
    }
    const t = formPlace.trim();
    const n = Number(t);
    if (t !== '' && !(Number.isInteger(n) && n >= 0)) return void (formReason = 'The place must be a whole number.');
    const slot = session.addChannel(list.list, { ...values, ...references }, t === '' ? undefined : n);
    if (slot === null) {
      // the form stays open with the typed values and shows the reason
      formReason = session.state.error ?? 'The core refused the entry.';
      session.clearError();
      return;
    }
    form = false;
    reveal(slot);
    focusToolbar();
  }

  function cancelForm(): void {
    form = false;
    focusToolbar();
  }

  // a dialog of the kit: named for assistive technology, the focus starts on the first control and Tab stays inside
  function dialogFocus(node: HTMLElement, titleId: string): { destroy: () => void } {
    const root = node.closest<HTMLElement>('.wx-modal');
    root?.setAttribute('role', 'dialog');
    root?.setAttribute('aria-modal', 'true');
    root?.setAttribute('aria-labelledby', titleId);
    node.querySelector<HTMLElement>('input, select, button')?.focus();
    const trap = (ev: KeyboardEvent): void => {
      if (ev.key !== 'Tab' || !root) return;
      const stops = [...root.querySelectorAll<HTMLElement>('input:not([disabled]), select:not([disabled]), button:not([disabled])')];
      const first = stops[0];
      const last = stops[stops.length - 1];
      if (!first || !last) return;
      const inside = root.contains(document.activeElement);
      if (ev.shiftKey && (document.activeElement === first || !inside)) {
        ev.preventDefault();
        last.focus();
      } else if (!ev.shiftKey && (document.activeElement === last || !inside)) {
        ev.preventDefault();
        first.focus();
      }
    };
    document.addEventListener('keydown', trap);
    return { destroy: () => document.removeEventListener('keydown', trap) };
  }

  function duplicate(): void {
    const where = at();
    if (where === 'bad') return void (notice = 'The place must be a whole number.');
    if (one === undefined) return void (notice = 'Select one entry to duplicate.');
    const slot = session.duplicateChannel(list.list, one, where);
    if (slot !== null) reveal(slot);
  }

  function move(to: number | undefined): void {
    if (to === undefined || to < 0) return void (notice = 'Give the place to move the entry to.');
    if (one === undefined) return void (notice = 'Select one entry to move.');
    if (session.moveChannel(list.list, one, to)) reveal(to);
  }

  function moveTo(): void {
    const where = at();
    if (where === 'bad') return void (notice = 'The place must be a whole number.');
    move(where);
  }

  // --- delete with its confirmation -----------------------------------------------------------------------------------
  interface Confirm {
    slots: number[];
    changes: string[];
    references: string[];
    renumbered: number;
    /** The companion fields that a cleared reference changes: place, old and new value. */
    effects: string[];
    /** The referrers of a refused delete; empty for a delete that the core takes. */
    referrers: Referrer[];
    /** The findings of a delete that a lock on a companion field refuses (no referrer names an entry then). */
    locked: string[];
  }
  let confirm: Confirm | null = $state(null);

  function askDelete(): void {
    notice = '';
    const slots = selectedSlots;
    if (slots.length === 0) return void (notice = 'Select the entries to delete.');
    const trial = session.previewDelete(list.list, slots);
    if (!trial.ok) return void (notice = trial.error);
    const { document, findings, referrers, references, renumbered, changes, effects } = trial.value;
    const locked = findings.filter((f) => f.code === 'field-not-editable').map((f) => f.message);
    if (document === null) {
      if (referrers.length === 0 && locked.length === 0) return void (notice = refusal(findings));
      notice = '';
    }
    confirm = { slots, changes, references, renumbered, effects, referrers, locked };
  }

  function focusToolbar(): void {
    queueMicrotask(() => toolbar?.querySelector<HTMLElement>('button:not([disabled])')?.focus());
  }

  function doDelete(): void {
    if (!confirm) return;
    const ok = session.deleteChannels(list.list, confirm.slots);
    confirm = null;
    if (ok) store.selectEntry(null);
    focusToolbar();
  }

  function resolve(path: string): void {
    confirm = null;
    onresolve?.(path);
  }

  function cancelDelete(): void {
    confirm = null;
    focusToolbar();
  }

  // the dialog: the kit names it for assistive technology, starts the focus on Cancel and keeps Tab inside
  let dialogBody: HTMLElement | undefined = $state();
  $effect(() => {
    if (!confirm || !dialogBody) return;
    const root = dialogBody.closest<HTMLElement>('.wx-modal');
    root?.setAttribute('role', 'dialog');
    root?.setAttribute('aria-modal', 'true');
    root?.setAttribute('aria-labelledby', 'rp-delete-title');
    dialogBody.querySelector<HTMLElement>('button')?.focus();
    const trap = (ev: KeyboardEvent): void => {
      if (ev.key !== 'Tab' || !root) return;
      const stops = [...root.querySelectorAll<HTMLElement>('button:not([disabled])')];
      const first = stops[0];
      const last = stops[stops.length - 1];
      if (!first || !last) return;
      const inside = root.contains(document.activeElement);
      if (ev.shiftKey && (document.activeElement === first || !inside)) {
        ev.preventDefault();
        last.focus();
      } else if (!ev.shiftKey && (document.activeElement === last || !inside)) {
        ev.preventDefault();
        first.focus();
      }
    };
    document.addEventListener('keydown', trap);
    return () => document.removeEventListener('keydown', trap);
  });

  const filterText = $derived(ui.filters[activeFilterKey] ?? '');
</script>

<section aria-label={`Entries of ${list.list}`}>
  <h2>{list.list}</h2>
  <span class="probe" bind:this={probe} aria-hidden="true"></span>

  <div class="actions" role="toolbar" aria-label={`Entry commands of ${list.list}`} bind:this={toolbar}>
    {#if list.create && can.add}<Button text="Add" onclick={add} />{/if}
    {#if list.create && can.duplicate}<Button text="Duplicate" disabled={one === undefined} onclick={duplicate} />{/if}
    {#if can.move && rule.to}
      {#if rule.step}
        <Button text="Move up" disabled={one === undefined || one <= 0} onclick={() => move((one ?? 0) - 1)} />
        <Button text="Move down" disabled={one === undefined || (one ?? 0) >= entries.length - 1} onclick={() => move((one ?? 0) + 1)} />
      {/if}
      <Button text="Move to place" disabled={one === undefined} onclick={moveTo} />
    {/if}
    {#if list.delete}<Button text={selection.length > 1 ? `Delete ${selection.length} entries` : 'Delete'} disabled={selection.length === 0} onclick={askDelete} />{/if}
    {#if (list.create && (can.add || can.duplicate)) || can.move}
      <label class="place"><span>Place (optional)</span><input type="text" inputmode="numeric" bind:value={place} /></label>
    {/if}
  </div>
  {#if can.move && rule.reason}<p class="hint" data-testid="move-reason">{rule.reason}</p>{/if}
  {#if notice}<p class="error-text" role="alert">{notice}</p>{/if}

  <div class="filters">
    <label>
      <span>Filter column</span>
      <select value={activeFilterKey} onchange={(ev) => (filterKey = ev.currentTarget.value)}>
        {#each columns as c (c.key)}<option value={c.key}>{headerText(c.key, c)}</option>{/each}
      </select>
    </label>
    <label>
      <span>Filter text</span>
      <input
        type="text"
        value={filterText}
        oninput={(ev) => store.setFilters({ ...ui.filters, [activeFilterKey]: ev.currentTarget.value })}
      />
    </label>
    <button type="button" onclick={() => store.clearView()} disabled={view.rows.length === entries.length && !ui.sort && ui.find === '' && Object.values(ui.filters).every((t) => t === '')}
      >Clear search, filter and sort</button
    >
    <label>
      <span>Sort by</span>
      <select
        value={ui.sort?.key ?? ''}
        onchange={(ev) => {
          const key = ev.currentTarget.value;
          store.setSort(key === '' ? null : { key, direction: ui.sort?.direction ?? 'asc' });
        }}
      >
        <option value="">Stored order</option>
        {#each columns as c (c.key)}<option value={c.key}>{headerText(c.key, c)}</option>{/each}
      </select>
    </label>
    <label>
      <span>Sort direction</span>
      <select
        value={ui.sort?.direction ?? 'asc'}
        disabled={!ui.sort}
        onchange={(ev) => {
          if (ui.sort) store.setSort({ key: ui.sort.key, direction: ev.currentTarget.value === 'desc' ? 'desc' : 'asc' });
        }}
      >
        <option value="asc">Ascending</option>
        <option value="desc">Descending</option>
      </select>
    </label>
    <span class="muted" data-testid="sort-state">{sortLabel}</span>
  </div>

  <p class="count" role="status">{view.count}</p>
  {#if entries.length === 0}
    <StatePanel kind="empty" text="This list is empty." />
  {:else if view.rows.length === 0}
    <StatePanel kind="empty" text="No matching entries." actions={[{ label: 'Show every entry', run: () => store.clearView() }]} />
  {:else}
    <div class="gridbox" role="region" aria-label={`Grid of ${list.list}`} bind:this={gridbox} {@attach fromAction(oneTabStop)} {@attach fromAction(gridAria, () => ({ rows: data.map((r) => r.id as number), selected: selection.map(rowId) }))}>
      <Grid {data} columns={gridColumns} selectedRows={selection.map(rowId)} multiselect select {hotkeys} {sortMarks} init={hookGrid} sizes={{ rowHeight: rowPx, headerHeight: rowPx }} />
    </div>
  {/if}

  {#if form}
    <Modal title="" buttons={false} oncancel={cancelForm}>
      <div
        class="dialog"
        role="presentation"
        {@attach fromAction(dialogFocus, () => 'rp-add-title')}
        onkeydown={(ev) => {
          if (ev.key === 'Enter' && (ev.target as HTMLInputElement).type === 'text') {
            ev.preventDefault();
            submitForm();
          }
        }}
      >
        <h3 id="rp-add-title">New entry in {list.list}</h3>
        {#if formReason}<p class="error-text" role="alert">{formReason}</p>{/if}
        <div class="fields">
          {#each formColumns as c (c.key)}
            {#if c.references}
              <div class="reference">
                <span>{headerText(c.key, c)}</span>
                {#if formShape(c) === 'collection'}
                  <CollectionEditor
                    field={c}
                    resolved={formRefs(c)}
                    value={refDraft[c.key] ?? []}
                    name={headerText(c.key, c)}
                    id={`rp-new-${c.key}`}
                    holder={tagDraft[c.key]}
                    commit={(next, tag) => {
                      if (tag) tagDraft[c.key] = tag;
                      refDraft[c.key] = next;
                      return null;
                    }}
                  />
                {:else}
                  <ReferencePicker
                    resolved={formRefs(c)}
                    name={headerText(c.key, c)}
                    id={`rp-new-${c.key}`}
                    value={refDraft[c.key]}
                    holder={tagDraft[c.key]}
                    blank="Default"
                    unset={() => {
                      delete refDraft[c.key];
                      delete tagDraft[c.key];
                    }}
                    commit={(v, tag) => {
                      refDraft[c.key] = v;
                      tagDraft[c.key] = tag;
                      return null;
                    }}
                  />
                {/if}
              </div>
            {:else}
            <label>
              <span>{headerText(c.key, c)}{shownRange(c) ? ` (${shownRange(c)})` : ''}</span>
              {#if c.kind === 'choice'}
                <select bind:value={draft[c.key]}>
                  <option value="">Default</option>
                  {#each c.choices ?? [] as o (o)}<option value={o}>{o}</option>{/each}
                </select>
              {:else if c.kind === 'boolean'}
                <select bind:value={draft[c.key]}>
                  <option value="">Default</option>
                  <option value="yes">yes</option>
                  <option value="no">no</option>
                </select>
              {:else}
                <input type="text" bind:value={draft[c.key]} />
              {/if}
            </label>
            {/if}
          {/each}
          <label><span>Place (optional)</span><input type="text" inputmode="numeric" bind:value={formPlace} /></label>
        </div>
        <div class="buttons">
          <Button text="Cancel" onclick={cancelForm} />
          <Button type="primary" text="Add entry" onclick={submitForm} />
        </div>
      </div>
    </Modal>
  {/if}

  {#if confirm}
    <Modal title="" buttons={false} oncancel={cancelDelete}>
      <div class="dialog" bind:this={dialogBody}>
        {#if confirm.referrers.length === 0 && confirm.locked.length > 0}
          <h3 id="rp-delete-title">The delete is refused</h3>
          <p>A field that the delete would change is locked:</p>
          <ul class="changes">
            {#each confirm.locked as m, i (i)}<li>{m}</li>{/each}
          </ul>
          <div class="buttons"><Button text="Cancel" onclick={cancelDelete} /></div>
        {:else if confirm.referrers.length > 0}
          <h3 id="rp-delete-title">The delete is refused</h3>
          <p>These references name an entry that would be deleted:</p>
          <ul class="changes">
            {#each confirm.referrers as r, i (i)}
              <li>
                {r.text}
                {#if r.editable && onresolve}
                  <button type="button" aria-label={`Edit ${r.text}`} onclick={() => resolve(r.path)}>Edit</button>
                {:else}
                  <span class="muted">(not editable here)</span>
                {/if}
              </li>
            {/each}
          </ul>
          <div class="buttons"><Button text="Cancel" onclick={cancelDelete} /></div>
        {:else}
          <h3 id="rp-delete-title">Delete {confirm.slots.length === 1 ? 'one entry' : `${confirm.slots.length} entries`}?</h3>
          <ul class="names">
            {#each confirm.slots as s (s)}<li>{list.list} slot {s}</li>{/each}
          </ul>
          {#if confirm.references.length > 0}
            <p>These references to a deleted entry change:</p>
            <ul class="changes">
              {#each confirm.references as c, i (i)}<li>{c}</li>{/each}
            </ul>
          {/if}
          {#if confirm.renumbered > 0}
            <p>{plural(confirm.renumbered, 'reference')} {confirm.renumbered === 1 ? 'gets another number and keeps its target' : 'get another number and keep their target'}.</p>
          {/if}
          {#if confirm.effects.length > 0}
            <p>A cleared reference also changes these fields of its record:</p>
            <ul class="changes">
              {#each confirm.effects as c, i (i)}<li>{c}</li>{/each}
            </ul>
          {/if}
          {#if confirm.changes.length > 0}
            <p>These values in other lists and in the settings change:</p>
            <ul class="changes">
              {#each confirm.changes as c (c)}<li>{c}</li>{/each}
            </ul>
          {:else if confirm.references.length === 0 && confirm.renumbered === 0 && confirm.effects.length === 0}
            <p>No other value changes.</p>
          {/if}
          <div class="buttons">
            <Button text="Cancel" onclick={cancelDelete} />
            <Button type="danger" text="Delete" onclick={doDelete} />
          </div>
        {/if}
      </div>
    </Modal>
  {/if}
</section>

<style>
  .probe {
    display: block;
    height: var(--rp-control-height);
    width: 0;
    visibility: hidden;
    position: absolute;
  }
  .actions,
  .filters {
    display: flex;
    flex-wrap: wrap;
    align-items: end;
    gap: var(--rp-space-2);
    margin-bottom: var(--rp-space-2);
  }
  .place,
  .filters label {
    display: flex;
    flex-direction: column;
    gap: var(--rp-space-1);
  }
  .count {
    margin: var(--rp-space-1) 0;
    color: var(--rp-color-muted);
  }
  .gridbox {
    height: clamp(12rem, 55vh, 40rem);
    border: 1px solid var(--rp-color-line);
  }
  .hint {
    color: var(--rp-color-muted);
    margin: 0 0 var(--rp-space-2);
  }
  .error-text {
    color: var(--rp-color-error);
  }
  .dialog h3 {
    margin: 0 0 var(--rp-space-2);
  }
  .dialog ul {
    margin: 0 0 var(--rp-space-2);
    padding-left: var(--rp-space-4);
    overflow-wrap: anywhere;
  }
  .fields {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(12rem, 1fr));
    gap: var(--rp-space-2);
    margin-bottom: var(--rp-space-2);
    max-height: 50vh;
    overflow: auto;
  }
  .reference {
    display: flex;
    flex-direction: column;
    gap: var(--rp-space-1);
    min-width: 0;
  }
  .fields label {
    display: flex;
    flex-direction: column;
    gap: var(--rp-space-1);
  }
  .buttons {
    display: flex;
    gap: var(--rp-space-2);
    justify-content: flex-end;
  }
</style>
