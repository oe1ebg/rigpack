<script lang="ts">
  import { untrack } from 'svelte';
  import type { Snippet } from 'svelte';
  import { kindCss } from '../logic/bytemap.js';
  import { columnsOf } from '../logic/channels.js';
  import type { Rec } from '../logic/doc.js';
  import { Willow } from '@svar-ui/svelte-grid';
  import { findingTarget, summarize } from '../logic/findings.js';
  import { slotOf } from '../logic/channels.js';
  import type { Platform, RigpackApi } from '../logic/platform.js';
  import { createSession } from '../logic/session.js';
import { createWriteController } from '../logic/write.js';
import type { WriteState } from '../logic/write.js';
  import type { Session, SessionState } from '../logic/session.js';
  import { gridRows } from '../state/gridView.js';
  import { createUiState, writeStatus } from '../state/ui.js';
  import type { UiState, ViewId } from '../state/ui.js';
  import BytesView from '../components/BytesView.svelte';
  import DiffView from '../components/DiffView.svelte';
  import ExportImport from '../components/ExportImport.svelte';
  import FindingsTable from '../components/FindingsTable.svelte';
  import Overview from '../components/Overview.svelte';
  import RadioPanel from '../components/RadioPanel.svelte';
  import SettingsForm from '../components/SettingsForm.svelte';
  import WritePanel from '../components/WritePanel.svelte';
  import EntryTable from './EntryTable.svelte';
  import Inspector from './Inspector.svelte';
  import StatusLine from './StatusLine.svelte';
  import '../app.css';
  import '../design/tokens.css';
  import './svar.css';

  interface Props {
    api: RigpackApi;
    platform: Platform;
    /** A session to use (tests, or a host that opens a file before the UI starts); a new one over `api` by default. */
    session?: Session;
    /** The colour scheme; without it the system setting decides. */
    scheme?: 'light' | 'dark' | undefined;
    /** The density; comfortable by default. */
    density?: 'comfortable' | 'compact' | undefined;
    /** The `header` layout slot: product text in place of the default header. */
    header?: Snippet | undefined;
  }
  let { api, platform, session: given, scheme, density, header }: Props = $props();

  const session: Session = untrack(() => given ?? createSession(api));
  const store = createUiState();
  // the one write controller of the shell: it lives as long as the shell, so a run goes on when the view changes. A host without
  // `write` in its API object has no Write section.
  let readBusy = $state(false);
  const writer = untrack(() => createWriteController(api, platform, session, { blocked: () => readBusy }));
  let wst: WriteState | null = $state.raw(untrack(() => writer?.state ?? null));
  $effect(() => {
    if (!writer) return;
    const stop = writer.subscribe((v) => (wst = v));
    return () => {
      stop();
      writer.dispose();
    };
  });
  let st: SessionState = $state.raw(untrack(() => session.state));
  let ui: UiState = $state.raw(store.state);
  $effect(() => session.subscribe((v) => untrack(() => follow(v))));
  $effect(() => store.subscribe((v) => (ui = v)));

  // after an undo or a redo the selection never names an entry the user did not select: a step that added, duplicated, moved
  // or deleted entries clears it, a step of field values keeps the selected entries by their slots
  function follow(v: SessionState): void {
    if (!v.restored || v.restored === st.restored) {
      st = v;
      return;
    }
    const meta = list;
    if (v.restored.structural || !meta) {
      st = v;
      store.selectEntry(null);
      return;
    }
    const slots = store.state.selection.map((p) => (entries[p] ? slotOf(meta, entries[p], p) : undefined));
    st = v;
    const now = entriesOf(meta).map((e, i) => slotOf(meta, e, i));
    store.selectEntries(slots.map((s) => (s === undefined ? -1 : now.indexOf(s))).filter((p) => p >= 0));
  }

  // a file opened, replaced or closed starts the selection again
  let lastSource: unknown = untrack(() => st.source);
  $effect(() => {
    const source = st.source;
    if (source === lastSource) return;
    lastSource = source;
    store.reset();
  });

  const lists = $derived(st.document ? session.lists() : []);
  const list = $derived(lists.find((l) => l.list === ui.list) ?? lists[0]);
  const got = $derived(st.document && list ? session.channels(list.list) : null);
  const result = $derived(got && got.ok ? got.value : null);
  const columns = $derived(result ? columnsOf(result) : []);
  const entries: Rec[] = $derived(result ? (result.entries as Rec[]) : []);
  const visible = $derived(gridRows(entries, columns, { find: ui.find, sort: ui.sort, filters: ui.filters }).rows);
  // the entries of each list of the current document, read when a finding first asks for them
  const entriesOf = $derived.by(() => {
    void st.document;
    const read: Record<string, Rec[] | undefined> = {};
    return (l: { list: string }): Rec[] => {
      let found = read[l.list];
      if (!found) {
        const r = session.channels(l.list);
        found = r.ok ? (r.value.entries as Rec[]) : [];
        read[l.list] = found;
      }
      return found;
    };
  });
  const linkTarget = (path: string) => (st.document ? findingTarget(lists, path, entriesOf) : null);
  const summary = $derived(summarize(st.report));

  interface NavItem {
    id: string;
    view: ViewId;
    list?: string;
    label: string;
    needsFile: boolean;
  }
  const items: NavItem[] = $derived([
    { id: 'overview', view: 'overview', label: 'Overview', needsFile: true },
    ...lists.map((l): NavItem => ({ id: `list:${l.list}`, view: 'list', list: l.list, label: l.list, needsFile: true })),
    { id: 'settings', view: 'settings', label: 'Settings', needsFile: true },
    { id: 'bytes', view: 'bytes', label: 'Bytes', needsFile: true },
    { id: 'diff', view: 'diff', label: 'Diff', needsFile: true },
    { id: 'export', view: 'export', label: 'Export / import', needsFile: true },
    { id: 'radio', view: 'radio', label: 'Read', needsFile: false },
    ...(writer ? [{ id: 'write', view: 'write', label: 'Write', needsFile: true } satisfies NavItem] : []),
  ]);
  const currentId = $derived(ui.view === 'list' ? `list:${list?.list ?? ''}` : ui.view);

  function go(item: NavItem): void {
    if (item.view === 'list' && item.list !== undefined) store.selectList(item.list);
    else store.selectView(item.view);
  }

  function showList(): void {
    if (ui.view !== 'list' && list) store.selectList(list.list);
  }

  function findKey(ev: { key: string; preventDefault: () => void }): void {
    if (ev.key !== 'Enter') return;
    ev.preventDefault();
    const first = visible[0];
    if (!first || !list) return;
    if (ui.view !== 'list') store.selectList(list.list);
    store.selectEntry(first.index);
  }

  // a finding that names a field of an entry: open its list, show every entry again, select the entry and focus the field
  function openFinding(path: string): void {
    const target = linkTarget(path);
    if (!target) return;
    store.selectList(target.list);
    store.clearView();
    const found = session.channels(target.list);
    const meta = lists.find((l) => l.list === target.list);
    if (found.ok && meta) {
      const at = (found.value.entries as Rec[]).findIndex((e, i) => slotOf(meta, e, i) === target.slot);
      if (at >= 0) store.selectEntries([at]);
    }
    store.focusField(target.field);
  }

  async function openFile(): Promise<void> {
    await session.openWith(platform);
  }
</script>

<svelte:head>
  <!-- eslint-disable-next-line svelte/no-at-html-tags -- a <style> element built by kindCss() from constants in bytemap.ts, no user input; Svelte has no other way to emit an unscoped style in the head -->
  {@html `<style>${kindCss()}</style>`}
</svelte:head>

<div class="rp-shell" data-rp-scheme={scheme} data-rp-density={density}>
  <header class="top">
    {#if header}
      {@render header()}
    {:else}
      <h1>rigpack</h1>
      <span class="tagline">codeplug files and radio documents</span>
    {/if}
  </header>

  <div class="toolbar" role="toolbar" aria-label="Actions">
    <button type="button" class="primary" onclick={openFile}>Open</button>
    <button type="button" onclick={() => session.undo()} disabled={!st.canUndo}>Undo</button>
    <button type="button" onclick={() => session.redo()} disabled={!st.canRedo}>Redo</button>
    <button type="button" onclick={() => session.saveEdited(platform)} disabled={!st.source}>Save edited file</button>
    {#if st.forceSave}<button type="button" onclick={() => session.saveWithErrors(platform)}>Save with errors</button>{/if}
    <button type="button" onclick={() => session.saveDocument(platform, 'json')} disabled={!st.source}>Save as JSON</button>
    <label class="find">
      <span>Find</span>
      <input
        type="search"
        value={ui.find}
        disabled={!st.source || lists.length === 0}
        oninput={(ev) => (store.setFind(ev.currentTarget.value), showList())}
        onkeydown={findKey}
      />
    </label>
  </div>

  {#if summary.items.length > 0}
    <section class="findings" aria-label="Findings">
      <p class={`verdict ${summary.level}`}>{summary.headline}.</p>
      <FindingsTable {summary} canLink={(path) => linkTarget(path) !== null} onlink={openFinding} />
    </section>
  {/if}

  <Willow fonts={false}>
  <div class="body">
    <nav class="sections" aria-label="Sections">
      {#each items as item (item.id)}
        <button
          type="button"
          class:active={currentId === item.id}
          aria-current={currentId === item.id ? 'page' : undefined}
          disabled={item.needsFile && !st.source}
          onclick={() => go(item)}>{item.label}</button
        >
      {/each}
    </nav>

    <main class="workspace">
      {#if st.error}
        <div class="banner error" role="alert">
          <span>{st.error}</span>
          <button type="button" onclick={() => session.clearError()}>Dismiss</button>
        </div>
      {/if}
      {#if ui.view === 'radio'}
        <RadioPanel
          {api}
          {platform}
          {session}
          locked={wst?.phase === 'planning' || wst?.phase === 'running' || wst?.locked === true || readBusy}
          onbusy={(b) => (readBusy = b)}
          onopened={() => store.selectView('overview')}
          onstatus={(s) => store.setRadio(s)}
        />
      {:else if !st.source || !st.document}
        <section class="welcome">
          <h2>Open a codeplug file</h2>
          <p>A radio image or file of a format the product knows, or a radio document (JSON or YAML). Edits change the document, never a radio.</p>
          <button type="button" class="primary" onclick={openFile}>Open a file…</button>
        </section>
      {:else if ui.view === 'write' && writer}<WritePanel {st} {platform} controller={writer} blocked={readBusy} />
      {:else if ui.view === 'overview'}<Overview {st} />
      {:else if ui.view === 'list'}
        {#if got && !got.ok}
          <p class="error-text" role="alert">{got.error}</p>
        {:else if list}
          <EntryTable {session} {store} {list} {columns} {entries} {ui} />
        {:else}
          <p class="muted">This document has no editable lists.</p>
        {/if}
      {:else if ui.view === 'settings'}<SettingsForm {st} {session} onselect={(key) => store.selectSetting(key)} />
      {:else if ui.view === 'bytes'}<BytesView {st} {session} />
      {:else if ui.view === 'diff'}<DiffView {st} {session} {platform} />
      {:else if ui.view === 'export'}<ExportImport {st} {session} {platform} onopened={() => store.selectView('overview')} />
      {/if}
    </main>

    <Inspector {st} {session} {ui} {list} {result} {columns} {entries} />
  </div>
  </Willow>

  <StatusLine {st} radio={ui.radio} write={wst ? writeStatus(wst.phase) : undefined} />
</div>

<style>
  .rp-shell {
    --bg: var(--rp-color-bg);
    --panel: var(--rp-color-surface);
    --text: var(--rp-color-text);
    --muted: var(--rp-color-muted);
    --line: var(--rp-color-line);
    --accent: var(--rp-color-accent);
    --accent-text: var(--rp-color-accent-text);
    --err: var(--rp-color-error);
    --warn: var(--rp-color-warn);
    --ok: var(--rp-color-ok);
    --sel: var(--rp-color-selected);
    --stroke: var(--rp-color-bg);
    display: grid;
    grid-template-rows: auto auto auto 1fr auto;
    min-height: 100vh;
    background: var(--rp-color-bg);
    color: var(--rp-color-text);
    font-family: var(--rp-font-family);
    font-size: var(--rp-text-md);
  }
  /* a forced scheme also applies to the native controls */
  .rp-shell[data-rp-scheme='light'] {
    color-scheme: light;
  }
  .rp-shell[data-rp-scheme='dark'] {
    color-scheme: dark;
  }
  /* the findings area (row 3) is absent without findings: the body and the status line keep their rows */
  .rp-shell > :global(:last-child) {
    grid-row: 5;
  }
  .rp-shell :global(:focus-visible) {
    outline: var(--rp-focus-width) solid var(--rp-focus-color);
    outline-offset: var(--rp-focus-offset);
  }
  .rp-shell :global(button),
  .rp-shell :global(input),
  .rp-shell :global(select) {
    font-family: inherit;
    border-radius: var(--rp-radius);
  }
  /* the plain controls follow the density, as the SVAR controls do through their input height variable: the compact density is smaller */
  .rp-shell :global(:is(button, select, input:not([type='checkbox'], [type='radio'])):not(.wx-willow-theme *)) {
    box-sizing: border-box;
    min-height: var(--rp-control-height);
    padding-block: 0;
  }
  .top {
    display: flex;
    align-items: baseline;
    flex-wrap: wrap;
    gap: var(--rp-space-3);
    padding: var(--rp-space-3) var(--rp-space-4) var(--rp-space-2);
  }
  .top h1 {
    margin: 0;
    font-size: var(--rp-text-lg);
  }
  .toolbar {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--rp-space-2);
    padding: var(--rp-space-2) var(--rp-space-4);
    border-top: 1px solid var(--rp-color-line);
    border-bottom: 1px solid var(--rp-color-line);
    background: var(--rp-color-surface);
  }
  .find {
    display: flex;
    align-items: center;
    gap: var(--rp-space-2);
    margin-left: auto;
  }
  .findings {
    padding: var(--rp-space-2) var(--rp-space-4);
    border-bottom: 1px solid var(--rp-color-line);
    max-height: 30vh;
    overflow: auto;
  }
  .body {
    grid-row: 4;
    display: grid;
    grid-template-columns: minmax(9rem, 13rem) minmax(0, 1fr) minmax(14rem, 22rem);
    min-height: 0;
  }
  .sections {
    display: flex;
    flex-direction: column;
    align-items: stretch;
    gap: var(--rp-space-1);
    padding: var(--rp-space-3);
    background: var(--rp-color-surface);
    border-right: 1px solid var(--rp-color-line);
  }
  .sections button {
    text-align: left;
    min-height: var(--rp-control-height);
    overflow-wrap: anywhere;
  }
  .sections button.active {
    background: var(--rp-color-selected);
    font-weight: var(--rp-weight-strong);
  }
  .workspace {
    padding: var(--rp-space-3) var(--rp-space-4);
    min-width: 0;
  }
</style>
