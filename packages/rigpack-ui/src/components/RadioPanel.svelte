<script lang="ts">
  import type { Progress } from 'rigpack-js';
  import { shortValue } from '../logic/format.js';
  import type { Platform, RigpackApi } from '../logic/platform.js';
  import { entriesOf, linkSummary, modelsOf, progressText, runIdentify, runRead } from '../logic/radio.js';
  import type { Session } from '../logic/session.js';
  import { radioStatus } from '../state/ui.js';
  import type { RadioStatus } from '../state/ui.js';

  interface Props {
    api: RigpackApi;
    platform: Platform;
    session: Session;
    /** Called after an image was read and opened. */
    onopened?: () => void;
    /** Called when a read starts and when it ends (the shell's status line shows it). */
    onstatus?: (status: RadioStatus) => void;
  }
  let { api, platform, session, onopened, onstatus }: Props = $props();

  // the radios come from the descriptors of `radios()` and nothing else
  const radios = $derived.by(() => {
    try {
      return api.radios();
    } catch {
      return [];
    }
  });
  // a radio with a Bluetooth link has a second entry; the chosen entry says which way the radio is reached
  const entries = $derived(entriesOf(radios));
  let entryKey = $state('');
  const entry = $derived(entries.find((e) => e.key === entryKey) ?? entries[0]);
  const radio = $derived(entry?.radio);
  const models = $derived(modelsOf(radio));
  let modelCode = $state('');
  const model = $derived(models.find((m) => m.code === modelCode) ?? models[0]);

  let busy = $state(false);
  let progress: Progress | null = $state(null);
  let message = $state('');
  let failure = $state('');
  let identified = $state('');

  async function read(): Promise<void> {
    if (!radio || !entry || !model) return;
    busy = true;
    failure = '';
    message = '';
    progress = null;
    onstatus?.(radioStatus('reading'));
    const outcome = await runRead(api, platform, radio, model.code, (p) => (progress = p), entry.way);
    busy = false;
    onstatus?.(radioStatus(outcome.status));
    if (outcome.status === 'cancelled') {
      message = 'No transport was chosen; nothing was read.';
    } else if (outcome.status === 'failed') {
      failure = outcome.error;
    } else if (session.open(outcome.name, outcome.result.image)) {
      message = `Read ${outcome.result.image.length} bytes.`;
      onopened?.();
    } else {
      failure = session.state.error ?? 'the image could not be opened';
    }
  }

  async function identify(): Promise<void> {
    if (!radio || !entry) return;
    busy = true;
    failure = '';
    identified = '';
    const outcome = await runIdentify(api, platform, radio, entry.way);
    busy = false;
    if (outcome.status === 'failed') failure = outcome.error;
    else if (outcome.status === 'done') identified = shortValue(outcome.result, 400);
    else message = 'No transport was chosen; nothing was identified.';
  }
</script>

<section>
  <h2>Radio</h2>
  <p class="muted">Reading a radio saves a full backup first and never changes the radio.</p>
  {#if radios.length === 0}
    <p class="muted">This product has no radio to read from.</p>
  {:else}
    <div class="row wrap">
      <label>
        Radio
        <select value={entry?.key ?? ''} onchange={(e) => ((entryKey = e.currentTarget.value), (modelCode = ''))} disabled={busy}>
          {#each entries as e (e.key)}<option value={e.key}>{e.label}</option>{/each}
        </select>
      </label>
      <label>
        Model
        <select value={model?.code ?? ''} onchange={(e) => (modelCode = e.currentTarget.value)} disabled={busy}>
          {#each models as m (m.code)}<option value={m.code}>{m.name}</option>{/each}
        </select>
      </label>
    </div>
    {#if entry}<p class="muted">{linkSummary(entry.radio, entry.way)}</p>{/if}
    <div class="row">
      <button type="button" class="primary" onclick={read} disabled={busy || !model}>Read from the radio…</button>
      <button type="button" onclick={identify} disabled={busy}>Identify</button>
    </div>
    {#if progress}<p role="status">{progressText(progress)}</p>{/if}
    {#if identified}<p><code class="json">{identified}</code></p>{/if}
    {#if message}<p role="status">{message}</p>{/if}
    {#if failure}<p class="error-text" role="alert">{failure}</p>{/if}
  {/if}
</section>
