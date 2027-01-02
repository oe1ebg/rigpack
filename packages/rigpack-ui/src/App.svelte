<script lang="ts">
  import { untrack } from 'svelte';
  import { kindCss } from './logic/bytemap.js';
  import { summarize } from './logic/findings.js';
  import type { Platform, RigpackApi } from './logic/platform.js';
  import { createSession } from './logic/session.js';
  import type { PendingKind, Session, SessionState } from './logic/session.js';
  import StatePanel from './components/StatePanel.svelte';
  import FileBar from './components/FileBar.svelte';
  import FindingsTable from './components/FindingsTable.svelte';
  import Overview from './components/Overview.svelte';
  import ChannelGrid from './components/ChannelGrid.svelte';
  import SettingsForm from './components/SettingsForm.svelte';
  import BytesView from './components/BytesView.svelte';
  import DiffView from './components/DiffView.svelte';
  import ExportImport from './components/ExportImport.svelte';
  import RadioPanel from './components/RadioPanel.svelte';
  import './app.css';

  interface Props {
    api: RigpackApi;
    platform: Platform;
    /** A session to use (tests, or a host that opens a file before the UI starts); a new one over `api` by default. */
    session?: Session;
  }
  let { api, platform, session: given }: Props = $props();

  const session: Session = untrack(() => given ?? createSession(api));
  let st: SessionState = $state.raw(untrack(() => session.state));
  $effect(() => session.subscribe((v) => (st = v)));

  type Tab = 'findings' | 'overview' | 'channels' | 'settings' | 'bytes' | 'diff' | 'export' | 'radio';
  interface TabDef {
    id: Tab;
    label: string;
    needsFile: boolean;
  }
  let tab: Tab = $state('findings');

  const tabs: TabDef[] = [
    { id: 'findings', label: 'Findings', needsFile: true },
    { id: 'overview', label: 'Overview', needsFile: true },
    { id: 'channels', label: 'Channels', needsFile: true },
    { id: 'settings', label: 'Settings', needsFile: true },
    { id: 'bytes', label: 'Bytes', needsFile: true },
    { id: 'diff', label: 'Compare', needsFile: true },
    { id: 'export', label: 'Export / import', needsFile: true },
    { id: 'radio', label: 'Radio', needsFile: false },
  ];

  const input = $derived(summarize(st.inputReport));
  const current = $derived(summarize(st.report));

  const WAITING: Record<PendingKind, string> = {
    open: 'Waiting for a file to open…',
    import: 'Waiting for a document to import…',
    compare: 'Waiting for a file to compare…',
  };
  const opening = $derived(st.pending.includes('open'));

  async function openFile(): Promise<void> {
    if (await session.openWith(platform)) tab = 'findings';
  }
</script>

<svelte:head>
  <!-- eslint-disable-next-line svelte/no-at-html-tags -- a <style> element built by kindCss() from constants in bytemap.ts, no user input; Svelte has no other way to emit an unscoped style in the head -->
  {@html `<style>${kindCss()}</style>`}
</svelte:head>

<div class="app">
  <header>
    <h1>rigpack</h1>
    <span class="tagline">codeplug files and radio documents</span>
  </header>

  <FileBar {st} {session} {platform} onopen={openFile} />

  {#if st.error}
    <div class="banner error" role="alert">
      <span>{st.error}</span>
      <button type="button" onclick={() => session.clearError()}>Dismiss</button>
    </div>
  {/if}

  {#each st.pending as kind (kind)}
    <StatePanel kind="loading" text={WAITING[kind]} actions={[{ label: 'Cancel', run: () => session.cancel(kind) }]} />
  {/each}

  {#if !st.source && tab !== 'radio'}
    <section class="welcome">
      <h2>Open a codeplug file</h2>
      <p>
        A radio image or file of a format the product knows, or a radio document (JSON or YAML). The format is found by
        content, whatever the file is called. Edits change the document, never a radio.
      </p>
      <button type="button" class="primary" onclick={openFile} disabled={opening}>Open a file…</button>
      <button type="button" onclick={() => (tab = 'radio')}>Read from a radio…</button>
    </section>
  {:else}
    <nav class="tabs" aria-label="Views">
      {#each tabs as t (t.id)}
        <button type="button" class={{ active: tab === t.id }} aria-current={tab === t.id ? 'page' : undefined} disabled={t.needsFile && !st.source} onclick={() => (tab = t.id)}>
          {t.label}
        </button>
      {/each}
    </nav>
    <main>
      {#if tab === 'radio'}
        <RadioPanel {api} {platform} {session} onopened={() => (tab = 'findings')} />
      {:else if st.source && st.document}
        {#if tab === 'findings'}
          <section>
            <h2>Findings</h2>
            <p class={`verdict ${input.level}`}>
              {st.source.kind === 'file' ? 'The file' : 'The document'} <strong>{st.source.name}</strong>: {input.headline}.
            </p>
            <FindingsTable summary={input} />
            {#if st.changed}
              <h3>Check of the edited document</h3>
              <p class={`verdict ${current.level}`}>{current.headline}.</p>
              <FindingsTable summary={current} />
            {/if}
          </section>
        {:else if tab === 'overview'}<Overview {st} />
        {:else if tab === 'channels'}<ChannelGrid {st} {session} />
        {:else if tab === 'settings'}<SettingsForm {st} {session} />
        {:else if tab === 'bytes'}<BytesView {st} {session} />
        {:else if tab === 'diff'}<DiffView {st} {session} {platform} />
        {:else if tab === 'export'}<ExportImport {st} {session} {platform} onopened={() => (tab = 'findings')} />
        {/if}
      {/if}
    </main>
  {/if}

  <footer>All edits change the radio document, never a radio.</footer>
</div>
